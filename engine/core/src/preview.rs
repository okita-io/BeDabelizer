//! Preview rendering with a cache of the image after each line.
//!
//! The cache key for line N is a hash of the source file, the settings that change
//! pixels, and lines 1 to N in canonical form (operation, parameters, enabled flag,
//! whether the line has an alert, and the producer each input resolves to). Line ids
//! and notes are not part of the key, so renaming or reordering around a line never
//! throws away work. Editing line K changes the key of K and every line below it and
//! leaves the keys above it alone.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::{Alert, Result};
use crate::image::Image;
use crate::io::{decode, probe_dimensions};
use crate::layers::LayerState;
use crate::ops::fit_long_edge;
use crate::output::OutputState;
use crate::pipeline::{Produced, RunState, SourceInfo, alerted_ids, run_lines};
use crate::registry::{Backends, Registry};
use crate::settings::Settings;
use crate::stack::{Stack, find_producer};
use crate::value::Value;

/// What a cache has done so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    pub entries: usize,
    pub bytes: u64,
    pub hits: u64,
    pub misses: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    image: Image,
    /// Produced values by line position, so a different stack with the same prefix can
    /// reuse them under its own line ids.
    produced: Vec<(usize, BTreeMap<String, Value>)>,
    source_width: u32,
    source_height: u32,
    format_name: String,
    /// Layer document after this line, so a later line can keep editing the active layer.
    layers: LayerState,
    bytes: u64,
    last_used: u64,
    /// This line ended the run, so lines below it must not be rendered from here.
    halted: bool,
}

/// A decoded source image, kept until a different source is opened. A proxy slot holds
/// the downscaled copy that interactive previews start from.
#[derive(Debug, Clone)]
struct SourceSlot {
    key: u64,
    image: Image,
    format_name: String,
    /// Size of the file's real pixels, which the UI shows even for a proxy.
    source_width: u32,
    source_height: u32,
}

/// Memory-capped, least-recently-used store of the image after each line.
#[derive(Debug)]
pub struct PreviewCache {
    capacity: u64,
    bytes: u64,
    tick: u64,
    entries: HashMap<u64, Entry>,
    source: Option<SourceSlot>,
    proxy: Option<SourceSlot>,
    hits: u64,
    misses: u64,
}

impl PreviewCache {
    #[must_use]
    pub fn new(capacity_bytes: u64) -> Self {
        Self {
            capacity: capacity_bytes,
            bytes: 0,
            tick: 0,
            entries: HashMap::new(),
            source: None,
            proxy: None,
            hits: 0,
            misses: 0,
        }
    }

    #[must_use]
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            bytes: self.bytes + self.source_bytes(),
            hits: self.hits,
            misses: self.misses,
        }
    }

    pub fn set_capacity(&mut self, capacity_bytes: u64) {
        self.capacity = capacity_bytes;
        self.evict();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.source = None;
        self.proxy = None;
        self.bytes = 0;
    }

    fn source_bytes(&self) -> u64 {
        [&self.source, &self.proxy]
            .iter()
            .filter_map(|slot| slot.as_ref())
            .map(|slot| slot.image.byte_len())
            .sum()
    }

    fn lookup(&mut self, key: u64) -> Option<Entry> {
        self.tick += 1;
        let tick = self.tick;
        self.entries.get_mut(&key).map(|entry| {
            entry.last_used = tick;
            entry.clone()
        })
    }

    fn insert(&mut self, key: u64, mut entry: Entry) {
        self.tick += 1;
        entry.last_used = self.tick;
        entry.bytes = entry.image.byte_len() + entry.layers.byte_len();
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes -= old.bytes;
        }
        self.bytes += self.entries[&key].bytes;
        self.evict();
    }

    /// Drop the least recently used entries until the cache fits its capacity. The
    /// decoded source counts against the capacity but is never evicted.
    fn evict(&mut self) {
        while self.bytes + self.source_bytes() > self.capacity {
            let Some((&oldest, _)) = self.entries.iter().min_by_key(|(_, entry)| entry.last_used)
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes -= entry.bytes;
            }
        }
    }
}

/// How much work a preview may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Work on the full-resolution source.
    Full,
    /// Work on a copy no larger than `Settings::proxy_long_edge` on its long side, with
    /// pixel parameters scaled to match. Meant for edits that repeat while a slider moves.
    Proxy,
}

/// A rendered preview plus how it was produced.
#[derive(Debug, Clone)]
pub struct PreviewResult {
    pub image: Image,
    /// Size of the file's real pixels, even when `image` is a proxy.
    pub source_width: u32,
    pub source_height: u32,
    /// Operations that actually ran for this render. Zero means a full cache hit.
    pub computed: usize,
    /// The line the render resumed after, or `None` when it started from the source.
    pub resumed_after: Option<usize>,
    /// Alerts for the whole stack. Lines with alerts were skipped.
    pub alerts: Vec<Alert>,
    /// Factor between the rendered image and the real pixels. `1.0` unless this is a proxy.
    pub scale: f64,
    /// The selection that belongs to the last line rendered: the mask it produced, or else
    /// the mask its input is bound to. The window tints these pixels so a selection can be
    /// seen. `None` when that line has nothing to do with a mask.
    pub mask: Option<crate::value::Mask>,
    /// Point, line and box lists the last line rendered produced, in rendered pixels, so
    /// the window can draw what a find operation found.
    pub marks: Vec<Value>,
}

/// Render the source image with every enabled line up to and including `through`.
/// `through = None` renders the untouched source.
///
/// Lines that finish are cached even when the render is cancelled part way, so the next
/// request resumes after them.
#[allow(clippy::too_many_arguments)]
pub fn render(
    cache: &mut PreviewCache,
    stack: &Stack,
    registry: &Registry,
    backends: &Backends,
    settings: &Settings,
    path: &Path,
    through: Option<usize>,
    quality: Quality,
    cancel: &CancelToken,
) -> Result<PreviewResult> {
    cancel.check()?;
    let alerts = stack.alerts(registry, backends);
    let alerted = alerted_ids(stack, registry, backends);
    let scale = proxy_scale(path, settings, quality);
    let source_key = source_key(path, settings, scale);
    let last = through
        .filter(|_| !stack.lines().is_empty())
        .map(|stop| stop.min(stack.lines().len() - 1));
    let keys = line_keys(stack, registry, &alerted, source_key, last);

    // Resume from the deepest line whose result is cached.
    let mut resume: Option<(usize, Entry)> = None;
    for index in (0..keys.len()).rev() {
        if let Some(entry) = cache.lookup(keys[index]) {
            resume = Some((index, entry));
            break;
        }
    }
    let halted = resume.as_ref().is_some_and(|(_, entry)| entry.halted);
    if !keys.is_empty() {
        if resume.is_some() {
            cache.hits += 1;
        } else {
            cache.misses += 1;
        }
    }

    let (mut image, mut produced, layers, source_width, source_height, format_name, resumed_after) =
        match resume {
            Some((index, entry)) => {
                let produced = rekey(&entry.produced, stack);
                (
                    entry.image,
                    produced,
                    entry.layers,
                    entry.source_width,
                    entry.source_height,
                    entry.format_name,
                    Some(index),
                )
            }
            None => {
                let slot = source_slot(cache, path, settings, source_key, scale, cancel)?;
                (
                    slot.image.clone(),
                    Produced::new(),
                    LayerState::default(),
                    slot.source_width,
                    slot.source_height,
                    slot.format_name.clone(),
                    None,
                )
            }
        };

    let start = resumed_after.map_or(0, |index| index + 1);
    let mut computed = 0;
    let mut stored = Vec::new();
    let mut outcome = Ok(());
    let mut output = OutputState::default();
    if !keys.is_empty() && start < keys.len() && !halted {
        let source = source_info(path, &format_name);
        let mut saves = Vec::new();
        outcome = run_lines(
            stack,
            registry,
            &alerted,
            &mut RunState {
                image: &mut image,
                produced: &mut produced,
                output: &mut output,
                saves: &mut saves,
                layers,
            },
            &source,
            settings,
            &mut Vec::new().into_iter(),
            false,
            start..keys.len(),
            scale,
            cancel,
            &mut |index: usize, image: &Image, produced: &Produced, layers: &LayerState| {
                computed += 1;
                stored.push((
                    index,
                    image.clone(),
                    by_position(produced, stack),
                    layers.clone(),
                ));
            },
        );
    }
    // Keep what finished, whether or not the render ran to the end.
    let halted_at = output
        .skip_rule
        .is_some()
        .then(|| stored.last().map(|(index, _, _, _)| *index))
        .flatten();
    for (index, stored_image, produced, layers) in stored {
        cache.insert(
            keys[index],
            Entry {
                image: stored_image,
                produced,
                source_width,
                source_height,
                format_name: format_name.clone(),
                layers,
                bytes: 0,
                last_used: 0,
                halted: halted_at == Some(index),
            },
        );
    }
    outcome?;
    let mask = keys
        .len()
        .checked_sub(1)
        .and_then(|last| line_mask(stack, registry, &produced, last));
    let marks = keys
        .len()
        .checked_sub(1)
        .map(|last| line_marks(stack, &produced, last))
        .unwrap_or_default();
    Ok(PreviewResult {
        image,
        source_width,
        source_height,
        computed,
        resumed_after,
        alerts,
        scale,
        mask,
        marks,
    })
}

/// The point, line and box lists line `index` produced.
fn line_marks(stack: &Stack, produced: &Produced, index: usize) -> Vec<Value> {
    let Some(line) = stack.lines().get(index).filter(|line| line.enabled) else {
        return Vec::new();
    };
    produced
        .get(&line.id)
        .map(|slots| {
            slots
                .values()
                .filter(|value| {
                    matches!(
                        value,
                        Value::PointList(_) | Value::LineList(_) | Value::RectList(_)
                    )
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// The mask line `index` made, or else the one its mask input reads.
fn line_mask(
    stack: &Stack,
    registry: &Registry,
    produced: &Produced,
    index: usize,
) -> Option<crate::value::Mask> {
    let line = stack.lines().get(index)?;
    if !line.enabled {
        return None;
    }
    let own = produced.get(&line.id).and_then(|slots| {
        slots.values().find_map(|value| match value {
            Value::Mask(mask) => Some(mask.clone()),
            _ => None,
        })
    });
    if own.is_some() {
        return own;
    }
    let spec = registry.spec(&line.func)?;
    spec.inputs
        .iter()
        .filter(|slot| slot.ty == crate::value::ValueKind::Mask)
        .find_map(|slot| {
            match stack.bound_value(registry, produced, index, slot.name, slot.ty, slot.required) {
                Some(Value::Mask(mask)) => Some(mask),
                _ => None,
            }
        })
}

/// Tint the selected pixels of `image` red, in proportion to how selected they are, so a
/// selection can be seen. A mask of another size (made before the picture changed size)
/// is left off.
pub fn tint_selection(image: &Image, mask: &crate::value::Mask) -> Image {
    if mask.width != image.width() || mask.height != image.height() {
        return image.clone();
    }
    let mut pixels = image.to_rgba8_vec();
    for (pixel, &weight) in pixels.chunks_exact_mut(4).zip(&mask.data) {
        if weight == 0 {
            continue;
        }
        // Half-strength red over a selected pixel. Fully transparent pixels get a solid
        // tint so a selection over nothing still shows.
        let amount = f32::from(weight) / 255.0 * 0.5;
        let red = [255.0_f32, 40.0, 40.0];
        for (channel, target) in pixel[..3].iter_mut().zip(red) {
            *channel = (f32::from(*channel) * (1.0 - amount) + target * amount).round() as u8;
        }
        pixel[3] = pixel[3].max((f32::from(weight) * 0.5).round() as u8);
    }
    Image::from_rgba8(image.width(), image.height(), pixels).unwrap_or_else(|_| image.clone())
}

/// The factor a proxy render shrinks the source by, read from the file header. `1.0`
/// for a full render, for a source already within the proxy size, and for a file whose
/// size cannot be read (the decode then reports the real error).
fn proxy_scale(path: &Path, settings: &Settings, quality: Quality) -> f64 {
    if quality == Quality::Full || settings.proxy_long_edge == 0 {
        return 1.0;
    }
    let Some((width, height)) = probe_dimensions(path) else {
        return 1.0;
    };
    let long = width.max(height);
    if long <= settings.proxy_long_edge {
        1.0
    } else {
        f64::from(settings.proxy_long_edge) / f64::from(long)
    }
}

fn source_slot<'a>(
    cache: &'a mut PreviewCache,
    path: &Path,
    settings: &Settings,
    key: u64,
    scale: f64,
    cancel: &CancelToken,
) -> Result<&'a SourceSlot> {
    let is_proxy = scale < 1.0;
    let current = if is_proxy {
        &cache.proxy
    } else {
        &cache.source
    };
    if current.as_ref().is_none_or(|slot| slot.key != key) {
        let (full, format_name) = decode(path, settings)?;
        cancel.check()?;
        let (source_width, source_height) = (full.width(), full.height());
        let image = if is_proxy {
            let long = (f64::from(source_width.max(source_height)) * scale).round() as u32;
            fit_long_edge(&full, long.max(1))?
        } else {
            full
        };
        let slot = SourceSlot {
            key,
            image,
            format_name,
            source_width,
            source_height,
        };
        if is_proxy {
            cache.proxy = Some(slot);
        } else {
            cache.source = Some(slot);
        }
        cache.evict();
    }
    let slot = if is_proxy {
        &cache.proxy
    } else {
        &cache.source
    };
    Ok(slot.as_ref().expect("source was just stored"))
}

fn source_info(path: &Path, format_name: &str) -> SourceInfo {
    SourceInfo {
        path: path.to_path_buf(),
        file_name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".to_owned()),
        stem: path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".to_owned()),
        format_name: format_name.to_owned(),
        relative_dir: PathBuf::new(),
        index: 0,
    }
}

/// Hash of the source file identity and the settings that change pixels.
fn source_key(path: &Path, settings: &Settings, scale: f64) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        meta.modified().ok().hash(&mut hasher);
    }
    settings.auto_orient.hash(&mut hasher);
    format!("{:?}", settings.oob_policy).hash(&mut hasher);
    settings.max_pixels.hash(&mut hasher);
    scale.to_bits().hash(&mut hasher);
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    hasher.finish()
}

/// One key per line from the first line through `last`.
fn line_keys(
    stack: &Stack,
    registry: &Registry,
    alerted: &std::collections::HashSet<String>,
    source_key: u64,
    last: Option<usize>,
) -> Vec<u64> {
    let Some(last) = last else {
        return Vec::new();
    };
    let mut hasher = DefaultHasher::new();
    source_key.hash(&mut hasher);
    let mut keys = Vec::with_capacity(last + 1);
    for (index, line) in stack.lines().iter().enumerate().take(last + 1) {
        if line.func == "note" {
            keys.push(hasher.finish());
            continue;
        }
        line.func.hash(&mut hasher);
        line.enabled.hash(&mut hasher);
        alerted.contains(&line.id).hash(&mut hasher);
        serde_json::to_string(&line.params)
            .unwrap_or_default()
            .hash(&mut hasher);
        if let Some(spec) = registry.spec(&line.func) {
            for slot in &spec.inputs {
                slot.name.hash(&mut hasher);
                match find_producer(stack, registry, index, slot.name, slot.ty, slot.required) {
                    Ok(position) => position.hash(&mut hasher),
                    Err((code, _)) => code.as_str().hash(&mut hasher),
                }
            }
        }
        keys.push(hasher.finish());
    }
    keys
}

fn by_position(produced: &Produced, stack: &Stack) -> Vec<(usize, BTreeMap<String, Value>)> {
    stack
        .lines()
        .iter()
        .enumerate()
        .filter_map(|(index, line)| produced.get(&line.id).map(|slots| (index, slots.clone())))
        .collect()
}

fn rekey(entries: &[(usize, BTreeMap<String, Value>)], stack: &Stack) -> Produced {
    entries
        .iter()
        .filter_map(|(index, slots)| {
            stack
                .lines()
                .get(*index)
                .map(|line| (line.id.clone(), slots.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use crate::io::{atomic_write, encode};
    use crate::ops::builtin_registry;
    use crate::output::{FormatState, OutputFormat};
    use crate::params::Params;
    use crate::pipeline::{Ctx, Operation, execute};
    use crate::registry::{Backend, Category, OpSpec};
    use crate::value::Rgba;
    use serde_json::json;
    use std::sync::Arc;

    struct Fixture {
        dir: PathBuf,
        path: PathBuf,
    }

    impl Fixture {
        fn new(name: &str, side: u32) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("bedabelizer-preview-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("src.png");
            write_gradient(&path, side);
            Self { dir, path }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn write_gradient(path: &Path, side: u32) {
        write_gradient_size(path, side, side);
    }

    fn write_gradient_size(path: &Path, width: u32, height: u32) {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.extend([(x * 255 / width) as u8, (y * 255 / height) as u8, 90, 255]);
            }
        }
        let image = Image::from_rgba8(width, height, pixels).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        atomic_write(path, &encode(&image, &format).unwrap()).unwrap();
    }

    fn five_line_stack() -> (Stack, Vec<String>) {
        let mut stack = Stack::new();
        let mut ids = Vec::new();
        for (func, params) in [
            ("resize_pct", json!({"percent": 50, "filter": "nearest"})),
            ("flip_h", json!({})),
            ("crop_px", json!({"rect": [0, 0, 10, 10]})),
            ("flip_v", json!({})),
            ("resize_pct", json!({"percent": 200, "filter": "nearest"})),
        ] {
            let mut p = Params::new();
            for (key, value) in params.as_object().unwrap() {
                p.insert(key, value.clone());
            }
            ids.push(stack.insert_below(func, p));
        }
        (stack, ids)
    }

    fn render_through(
        cache: &mut PreviewCache,
        stack: &Stack,
        path: &Path,
        through: Option<usize>,
    ) -> PreviewResult {
        render(
            cache,
            stack,
            &builtin_registry(),
            &Backends::native_only(),
            &Settings::default(),
            path,
            through,
            Quality::Full,
            &CancelToken::new(),
        )
        .unwrap()
    }

    fn uncached(stack: &Stack, path: &Path, through: Option<usize>) -> Image {
        let (image, format_name) = decode(path, &Settings::default()).unwrap();
        execute(
            stack,
            &builtin_registry(),
            &Backends::native_only(),
            image,
            &source_info(path, &format_name),
            &Settings::default(),
            Vec::new(),
            false,
            through,
        )
        .unwrap()
        .image
    }

    /// Compare pixels without dumping megabytes of numbers when they differ.
    fn assert_same_pixels(left: &Image, right: &Image, what: &str) {
        assert!(
            left.width() == right.width()
                && left.height() == right.height()
                && left.to_rgba8_vec() == right.to_rgba8_vec(),
            "{what}: pixels differ ({}x{} vs {}x{})",
            left.width(),
            left.height(),
            right.width(),
            right.height()
        );
    }

    fn source_only(path: &Path) -> Image {
        decode(path, &Settings::default()).unwrap().0
    }

    #[test]
    fn the_second_render_of_the_same_stack_runs_nothing() {
        let fixture = Fixture::new("repeat", 32);
        let (stack, _) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        let first = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(first.computed, 5);
        assert_eq!(first.resumed_after, None);
        let second = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(second.computed, 0);
        assert_eq!(second.resumed_after, Some(4));
        assert_same_pixels(&second.image, &first.image, "repeat");
        assert_eq!(cache.stats().hits, 1);
        assert_eq!(cache.stats().misses, 1);
    }

    #[test]
    fn editing_line_k_recomputes_only_k_and_the_lines_below() {
        let fixture = Fixture::new("edit", 32);
        let (mut stack, ids) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        render_through(&mut cache, &stack, &fixture.path, Some(4));
        let mut params = Params::new();
        params.insert("rect", json!([0, 0, 6, 6]));
        stack.set_params(&ids[2], params);
        let after = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(after.resumed_after, Some(1), "lines 0 and 1 are untouched");
        assert_eq!(after.computed, 3, "lines 2, 3 and 4 run again");
        assert_same_pixels(
            &after.image,
            &uncached(&stack, &fixture.path, Some(4)),
            "after edit",
        );
    }

    #[test]
    fn selecting_an_earlier_line_after_a_later_one_is_free() {
        let fixture = Fixture::new("earlier", 32);
        let (stack, _) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        render_through(&mut cache, &stack, &fixture.path, Some(4));
        let earlier = render_through(&mut cache, &stack, &fixture.path, Some(1));
        assert_eq!(earlier.computed, 0);
        assert_eq!(earlier.resumed_after, Some(1));
        assert_same_pixels(
            &earlier.image,
            &uncached(&stack, &fixture.path, Some(1)),
            "earlier line",
        );
    }

    #[test]
    fn every_prefix_matches_an_uncached_run() {
        let fixture = Fixture::new("prefixes", 32);
        let (stack, _) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        let plain = render_through(&mut cache, &stack, &fixture.path, None);
        assert_eq!(plain.computed, 0, "no line selected renders the source");
        assert_same_pixels(&plain.image, &source_only(&fixture.path), "no line");
        for through in [Some(0), Some(3), Some(1), Some(4), Some(2)] {
            let cached = render_through(&mut cache, &stack, &fixture.path, through);
            assert_same_pixels(
                &cached.image,
                &uncached(&stack, &fixture.path, through),
                &format!("through {through:?}"),
            );
        }
    }

    #[test]
    fn disabling_a_line_changes_the_key_and_enabling_it_again_hits_the_old_entry() {
        let fixture = Fixture::new("toggle", 32);
        let (mut stack, ids) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        render_through(&mut cache, &stack, &fixture.path, Some(4));
        stack.set_enabled(&ids[1], false);
        let disabled = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(disabled.resumed_after, Some(0));
        stack.set_enabled(&ids[1], true);
        let again = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(again.computed, 0, "the original result is still cached");
    }

    #[test]
    fn a_changed_source_file_is_not_served_from_the_cache() {
        let fixture = Fixture::new("source", 32);
        let (stack, _) = five_line_stack();
        let mut cache = PreviewCache::new(64 << 20);
        render_through(&mut cache, &stack, &fixture.path, Some(4));
        write_gradient(&fixture.path, 40);
        let after = render_through(&mut cache, &stack, &fixture.path, Some(4));
        assert_eq!(after.computed, 5);
        assert_eq!(after.source_width, 40);
    }

    #[test]
    fn the_cache_stays_under_its_memory_cap_and_still_renders_correctly() {
        let fixture = Fixture::new("cap", 64);
        let (stack, _) = five_line_stack();
        // The 64x64 source is 16 KiB and the five results total about 10 KiB. Leave
        // room for the source and a few of them only.
        let cap = 16 * 1024 + 5_000;
        let mut cache = PreviewCache::new(cap);
        for _ in 0..3 {
            let result = render_through(&mut cache, &stack, &fixture.path, Some(4));
            assert_same_pixels(
                &result.image,
                &uncached(&stack, &fixture.path, Some(4)),
                "under a small cap",
            );
            assert!(cache.stats().bytes <= cap, "{:?}", cache.stats());
        }
        assert!(cache.stats().entries < 5, "{:?}", cache.stats());
    }

    #[test]
    fn lines_with_alerts_are_skipped_and_reported() {
        let fixture = Fixture::new("alerts", 16);
        let mut stack = Stack::new();
        stack.insert_below("flip_h", Params::new());
        stack.insert_below("no_such_op", Params::new());
        stack.insert_below("flip_v", Params::new());
        let mut cache = PreviewCache::new(64 << 20);
        let result = render_through(&mut cache, &stack, &fixture.path, Some(2));
        assert_eq!(result.computed, 2);
        assert_eq!(result.alerts.len(), 1);
        assert_eq!(result.alerts[0].code.as_str(), "E_UNKNOWN_FN");
    }

    fn proxy_settings(long_edge: u32) -> Settings {
        Settings {
            proxy_long_edge: long_edge,
            ..Settings::default()
        }
    }

    fn render_with(
        cache: &mut PreviewCache,
        stack: &Stack,
        path: &Path,
        settings: &Settings,
        through: Option<usize>,
        quality: Quality,
    ) -> PreviewResult {
        render(
            cache,
            stack,
            &builtin_registry(),
            &Backends::native_only(),
            settings,
            path,
            through,
            quality,
            &CancelToken::new(),
        )
        .unwrap()
    }

    /// Mean absolute channel difference between two same-size images.
    fn mean_difference(left: &Image, right: &Image) -> f64 {
        assert_eq!(
            (left.width(), left.height()),
            (right.width(), right.height())
        );
        let (a, b) = (left.to_rgba8_vec(), right.to_rgba8_vec());
        let total: u64 = a
            .iter()
            .zip(&b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        total as f64 / a.len() as f64
    }

    #[test]
    fn a_proxy_render_matches_a_downscaled_full_render_with_pixel_params_scaled() {
        let fixture = Fixture::new("proxy", 8);
        write_gradient_size(&fixture.path, 400, 300);
        let mut stack = Stack::new();
        let mut crop = Params::new();
        crop.insert("rect", json!([40, 40, 240, 160]));
        stack.insert_below("crop_px", crop);
        let mut resize = Params::new();
        resize.insert("width", json!(200));
        resize.insert("height", json!(100));
        resize.insert("filter", json!("bilinear"));
        stack.insert_below("resize_px", resize);
        stack.insert_below("flip_h", Params::new());

        let settings = proxy_settings(100);
        let mut cache = PreviewCache::new(64 << 20);
        let full = render_with(
            &mut cache,
            &stack,
            &fixture.path,
            &settings,
            Some(2),
            Quality::Full,
        );
        let proxy = render_with(
            &mut cache,
            &stack,
            &fixture.path,
            &settings,
            Some(2),
            Quality::Proxy,
        );

        assert_eq!(full.scale, 1.0);
        assert!((proxy.scale - 0.25).abs() < 1e-9, "scale {}", proxy.scale);
        assert_eq!(
            (proxy.source_width, proxy.source_height),
            (400, 300),
            "real size is reported"
        );
        assert_eq!((full.image.width(), full.image.height()), (200, 100));
        assert_eq!((proxy.image.width(), proxy.image.height()), (50, 25));
        assert_eq!(full.computed, 3);
        assert_eq!(
            proxy.computed, 3,
            "a proxy is its own cache entry, not a reuse of the full render"
        );

        let reference = crate::ops::fit_long_edge(&full.image, 50).unwrap();
        assert_eq!((reference.width(), reference.height()), (50, 25));
        let difference = mean_difference(&reference, &proxy.image);
        assert!(
            difference < 6.0,
            "proxy differs from the downscaled full render by {difference}"
        );

        let again = render_with(
            &mut cache,
            &stack,
            &fixture.path,
            &settings,
            Some(2),
            Quality::Proxy,
        );
        assert_eq!(again.computed, 0);
    }

    #[test]
    fn a_source_within_the_proxy_size_is_rendered_once_for_both_qualities() {
        let fixture = Fixture::new("small", 32);
        let (stack, _) = five_line_stack();
        let settings = proxy_settings(100);
        let mut cache = PreviewCache::new(64 << 20);
        let proxy = render_with(
            &mut cache,
            &stack,
            &fixture.path,
            &settings,
            Some(4),
            Quality::Proxy,
        );
        assert_eq!(proxy.scale, 1.0);
        let full = render_with(
            &mut cache,
            &stack,
            &fixture.path,
            &settings,
            Some(4),
            Quality::Full,
        );
        assert_eq!(full.computed, 0, "the proxy render was already full size");
    }

    struct CancelOp(Arc<CancelToken>);

    impl Operation for CancelOp {
        fn spec(&self) -> OpSpec {
            OpSpec::new(
                "cancel_test",
                "Cancel test",
                Category::Flow,
                Backend::Native,
            )
        }

        fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
            self.0.cancel();
            Ok(())
        }
    }

    #[test]
    fn cancelling_stops_at_the_next_line_and_keeps_the_finished_work() {
        let fixture = Fixture::new("cancel", 32);
        let token = Arc::new(CancelToken::new());
        let mut registry = builtin_registry();
        registry
            .push(Box::new(CancelOp(Arc::clone(&token))))
            .unwrap();
        let mut stack = Stack::new();
        for func in ["flip_h", "cancel_test", "flip_v", "flip_h"] {
            stack.insert_below(func, Params::new());
        }
        let mut cache = PreviewCache::new(64 << 20);
        let go = |cache: &mut PreviewCache, token: &CancelToken| {
            render(
                cache,
                &stack,
                &registry,
                &Backends::native_only(),
                &Settings::default(),
                &fixture.path,
                Some(3),
                Quality::Full,
                token,
            )
        };
        let err = go(&mut cache, &token).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert_eq!(
            cache.stats().entries,
            2,
            "lines 0 and 1 finished before the cancel"
        );

        let resumed = go(&mut cache, &CancelToken::new()).unwrap();
        assert_eq!(resumed.resumed_after, Some(1));
        assert_eq!(resumed.computed, 2);
    }

    #[test]
    fn a_token_cancelled_before_the_render_does_no_work() {
        let fixture = Fixture::new("precancel", 32);
        let (stack, _) = five_line_stack();
        let token = CancelToken::new();
        token.cancel();
        let mut cache = PreviewCache::new(64 << 20);
        let err = render(
            &mut cache,
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            &Settings::default(),
            &fixture.path,
            Some(4),
            Quality::Full,
            &token,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(cache.stats().bytes, 0, "the source was never decoded");
    }

    #[test]
    fn a_note_leaves_later_prefix_hashes_unchanged() {
        let registry = builtin_registry();
        let alerted = std::collections::HashSet::new();
        let mut with_note = Stack::new();
        with_note.insert_below("flip_h", Params::new());
        with_note.insert_below("note", Params::new());
        with_note.insert_below("flip_v", Params::new());
        let mut without = Stack::new();
        without.insert_below("flip_h", Params::new());
        without.insert_below("flip_v", Params::new());
        let with_keys = line_keys(&with_note, &registry, &alerted, 7, Some(2));
        let without_keys = line_keys(&without, &registry, &alerted, 7, Some(1));
        assert_eq!(with_keys[2], without_keys[1]);
        assert_eq!(with_keys[1], with_keys[0]);
    }

    #[test]
    fn a_selection_line_hands_back_its_mask_and_a_line_that_reads_one_hands_back_that() {
        let fixture = Fixture::new("mask", 8);
        let mut stack = Stack::new();
        let mut rect = Params::new();
        rect.insert("rect", json!([0, 0, 4, 8]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
        stack.insert_below("invert_color", Params::new());
        stack.insert_below("flip_h", Params::new());
        let mut cache = PreviewCache::new(64 << 20);

        let selected = render_through(&mut cache, &stack, &fixture.path, Some(1));
        let mask = selected.mask.clone().expect("select_rect made a mask");
        assert_eq!((mask.width, mask.height), (8, 8));
        assert_eq!(
            mask.data.iter().filter(|&&v| v == 255).count(),
            32,
            "the left half"
        );

        let reading = render_through(&mut cache, &stack, &fixture.path, Some(2));
        assert!(
            reading.mask.is_some(),
            "invert reads the selection, so it shows it"
        );
        let unrelated = render_through(&mut cache, &stack, &fixture.path, Some(0));
        assert!(unrelated.mask.is_none(), "a rect is not a mask");
        let after_cache = render_through(&mut cache, &stack, &fixture.path, Some(1));
        assert_eq!(after_cache.computed, 0);
        assert!(
            after_cache.mask.is_some(),
            "a cached render still knows the mask"
        );

        let tinted = tint_selection(&selected.image, &mask);
        let (inside, outside) = (tinted.pixel(1, 1), tinted.pixel(6, 1));
        assert!(
            inside[0] > inside[1] + 40,
            "selected pixels turn red: {inside:?}"
        );
        assert_eq!(outside, selected.image.pixel(6, 1), "the rest is untouched");
    }
}
