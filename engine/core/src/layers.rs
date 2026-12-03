//! Layers on top of the base image.
//!
//! The source image is the `background` layer. `Open file` keeps another image
//! under a name and does not change the canvas. `Create layer` adds a transparent
//! layer the size of the canvas and selects it, so the following operations edit
//! that layer. A layer is created above the background by default, or behind it, where
//! it shows through the background's transparent areas. `Set layer` chooses another
//! layer. `Place` paints a named opened file onto the current layer, centered on the
//! canvas unless the anchor says otherwise. The picture after each line is the layers
//! flattened: the layers behind the background in the order they were made, then the
//! background, then the layers above it in the order they were made.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::error::{Alert, EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::ops::{Anchor, anchor_param};
use crate::params::{Param, Params};
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec};
use crate::stack::Line;

const BACKGROUND: &str = "background";

#[derive(Clone, Debug)]
struct Layer {
    name: String,
    image: Option<Image>,
    /// A later composite includes this layer. A new layer stays out until something paints it.
    touched: bool,
    /// The layer sits behind the background and shows through where it is transparent.
    behind: bool,
}

/// Opened files and layers for one run. Absent until the first layer operation.
#[derive(Clone, Debug, Default)]
pub struct LayerState {
    engaged: bool,
    background: Option<Image>,
    layers: Vec<Layer>,
    /// `None` is the background layer.
    active: Option<usize>,
    opened: BTreeMap<String, Image>,
}

impl LayerState {
    #[must_use]
    pub(crate) fn is_engaged(&self) -> bool {
        self.engaged
    }

    #[must_use]
    pub(crate) fn byte_len(&self) -> u64 {
        let mut total = self.background.as_ref().map_or(0, Image::byte_len);
        for layer in &self.layers {
            if let Some(image) = &layer.image {
                total += image.byte_len();
            }
        }
        for image in self.opened.values() {
            total += image.byte_len();
        }
        total
    }

    pub(crate) fn ensure(&mut self, current: &Image) {
        if self.engaged {
            return;
        }
        self.background = Some(current.clone());
        self.engaged = true;
        self.active = None;
    }

    pub(crate) fn take_active(&mut self) -> Image {
        let slot = if let Some(index) = self.active {
            &mut self.layers[index].image
        } else {
            &mut self.background
        };
        slot.take()
            .expect("the active layer is present while the layer document is in use")
    }

    pub(crate) fn restore_active(&mut self, image: Image) {
        let slot = if let Some(index) = self.active {
            &mut self.layers[index].image
        } else {
            &mut self.background
        };
        *slot = Some(image);
    }

    /// Mark the active overlay so the next flatten includes it. The background is already the base.
    pub(crate) fn mark_active_touched(&mut self) {
        if let Some(index) = self.active
            && let Some(layer) = self.layers.get_mut(index)
        {
            layer.touched = true;
        }
    }

    /// Keep every overlay the same size as the background, aligned to the top-left.
    pub(crate) fn sync_canvas(&mut self) {
        let Some(background) = &self.background else {
            return;
        };
        let width = background.width();
        let height = background.height();
        for layer in &mut self.layers {
            let Some(image) = layer.image.as_ref() else {
                continue;
            };
            if image.width() == width && image.height() == height {
                continue;
            }
            layer.image = Some(fit_top_left(image, width, height));
        }
    }

    /// The picture the preview and save use.
    #[must_use]
    pub(crate) fn flatten(&self) -> Image {
        let background = self
            .background
            .as_ref()
            .expect("flatten follows a layer operation");
        if !self.layers.iter().any(|layer| layer.touched) {
            return background.clone();
        }
        let width = background.width();
        let height = background.height();
        let paint = |pixels: &mut Vec<u8>, behind: bool| {
            for layer in self.layers.iter().filter(|layer| layer.behind == behind) {
                if !layer.touched {
                    continue;
                }
                let Some(image) = &layer.image else {
                    continue;
                };
                blit(
                    pixels,
                    width,
                    height,
                    &image.to_rgba8_vec(),
                    image.width(),
                    image.height(),
                    0,
                    0,
                );
            }
        };
        let has_behind = self
            .layers
            .iter()
            .any(|layer| layer.touched && layer.behind);
        let mut pixels = if has_behind {
            // Layers behind the background, then the background over them.
            let mut pixels = vec![0; background.to_rgba8_vec().len()];
            paint(&mut pixels, true);
            blit(
                &mut pixels,
                width,
                height,
                &background.to_rgba8_vec(),
                width,
                height,
                0,
                0,
            );
            pixels
        } else {
            background.to_rgba8_vec()
        };
        paint(&mut pixels, false);
        let mut image = Image::from_rgba8(width, height, pixels).expect("the canvas size matches");
        image.metadata = background.metadata.clone();
        image.orientation = background.orientation;
        image
    }

    fn create(&mut self, name: String, behind: bool) -> Result<()> {
        if self.layers.iter().any(|layer| layer.name == name) {
            return Err(duplicate_layer(&name));
        }
        let (width, height) = self.canvas_size()?;
        self.layers.push(Layer {
            name,
            image: Some(transparent(width, height)?),
            touched: false,
            behind,
        });
        self.active = Some(self.layers.len() - 1);
        Ok(())
    }

    fn set_active(&mut self, name: &str) -> Result<()> {
        let names: Vec<&str> = self
            .layers
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        self.active = resolve_name(&names, name)?;
        Ok(())
    }

    fn place(&mut self, file: &Image, anchor: Anchor, dx: i32, dy: i32) -> Result<()> {
        let mut image = self.take_active();
        let width = image.width();
        let height = image.height();
        let metadata = image.metadata.clone();
        let orientation = image.orientation;
        let mut pixels = image.to_rgba8_vec();
        let src = file.to_rgba8_vec();
        let (cx, cy) = anchor.pixel(width, height);
        let (ax, ay) = anchor.pixel(file.width().max(1), file.height().max(1));
        blit(
            &mut pixels,
            width,
            height,
            &src,
            file.width(),
            file.height(),
            narrow(cx - ax) + dx,
            narrow(cy - ay) + dy,
        );
        image = Image::from_rgba8(width, height, pixels)?;
        image.metadata = metadata;
        image.orientation = orientation;
        let overlay = self.active.is_some();
        self.restore_active(image);
        if overlay {
            self.mark_active_touched();
        }
        Ok(())
    }

    fn canvas_size(&self) -> Result<(u32, u32)> {
        let image = self.background.as_ref().ok_or_else(|| {
            EngineError::new(ErrorCode::ParamInvalid, "a layer needs the base image")
        })?;
        Ok((image.width(), image.height()))
    }
}

pub(crate) fn is_layer_op(id: &str) -> bool {
    matches!(id, "open_file" | "create_layer" | "set_layer" | "place")
}

/// Alerts for layer names that the stack can already see, before any image is read.
pub(crate) fn layer_alerts(lines: &[Line], skip: &HashSet<&str>) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut layers = Vec::new();
    let mut opened = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.enabled || skip.contains(line.id.as_str()) {
            continue;
        }
        match line.func.as_str() {
            "create_layer" => {
                push_layer_alert(&mut alerts, &mut layers, line, index);
            }
            "set_layer" => {
                let name = param_str(&line.params, "layer", BACKGROUND);
                if let Err(err) = resolve_name(&names_of(&layers), &name) {
                    alerts.push(Alert::new(&line.id, index, err.code, err.message));
                }
            }
            "open_file" => {
                let path = param_str(&line.params, "file", "");
                if path.is_empty() {
                    continue;
                }
                let name = opened_name(&param_str(&line.params, "name", ""), &path);
                if !opened.iter().any(|have| have == &name) {
                    opened.push(name);
                }
            }
            "place" => {
                let name = param_str(&line.params, "file", "");
                if let Err(err) = check_opened(&opened, &name) {
                    alerts.push(Alert::new(&line.id, index, err.code, err.message));
                }
            }
            _ => {}
        }
    }
    alerts
}

fn push_layer_alert(alerts: &mut Vec<Alert>, layers: &mut Vec<String>, line: &Line, index: usize) {
    match new_layer_name(&param_str(&line.params, "name", "Layer")) {
        Ok(name) if layers.iter().any(|have| have == &name) => {
            let err = duplicate_layer(&name);
            alerts.push(Alert::new(&line.id, index, err.code, err.message));
        }
        Ok(name) => layers.push(name),
        Err(err) => alerts.push(Alert::new(&line.id, index, err.code, err.message)),
    }
}

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(OpenFile));
    ops.push(Box::new(CreateLayer));
    ops.push(Box::new(SetLayer));
    ops.push(Box::new(Place));
}

struct OpenFile;
struct CreateLayer;
struct SetLayer;
struct Place;

fn spec(id: &'static str, name: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Compositing, Backend::Native).family("layer")
}

impl Operation for OpenFile {
    fn spec(&self) -> OpSpec {
        spec("open_file", "Open file")
            .param(
                Param::path("file", "")
                    .label("File")
                    .help("Image to keep for Place. This does not replace the canvas."),
            )
            .param(
                Param::text("name", "")
                    .label("Name")
                    .help("Name Place uses. Blank uses the file's name."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let path = ctx.string("file")?;
        if path.is_empty() || !Path::new(&path).is_file() {
            return Err(EngineError::new(
                ErrorCode::FileMissing,
                format!("file \"{path}\" does not exist"),
            ));
        }
        ctx.layers.ensure(ctx.image);
        let (image, _) = crate::io::decode(Path::new(&path), ctx.settings)?;
        let image = scale_image(&image, ctx.scale, ctx.settings.max_pixels)?;
        let name = opened_name(&ctx.string("name")?, &path);
        if ctx.layers.opened.contains_key(&name) {
            ctx.warn(format!("opened file \"{name}\" was replaced"));
        }
        ctx.layers.opened.insert(name, image);
        Ok(())
    }
}

impl Operation for CreateLayer {
    fn spec(&self) -> OpSpec {
        spec("create_layer", "Create layer")
            .param(
                Param::text("name", "Layer")
                    .label("Name")
                    .help("A transparent layer the size of the canvas. It becomes the layer that following operations edit."),
            )
            .param(
                Param::choices("position", &["above", "behind"], "above")
                    .label("Position")
                    .help("above puts the layer over the background. behind puts it under the background, so it shows through where the background is transparent. Layers in the same position stack in the order they were made."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let name = new_layer_name(&ctx.string("name")?)?;
        let behind = ctx.string("position")? == "behind";
        ctx.layers.ensure(ctx.image);
        ctx.layers.create(name, behind)
    }
}

impl Operation for SetLayer {
    fn spec(&self) -> OpSpec {
        spec("set_layer", "Set layer").param(
            Param::text("layer", BACKGROUND)
                .label("Layer")
                .help("background is the base image. Any other name selects a created layer. Following operations change that layer until the next Set layer."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let name = ctx.string("layer")?;
        ctx.layers.ensure(ctx.image);
        ctx.layers.set_active(&name)
    }
}

impl Operation for Place {
    fn spec(&self) -> OpSpec {
        spec("place", "Place")
            .param(Param::text("file", "").label("File").help(
                "Which opened file to paint. Blank uses the opened file when only one is open.",
            ))
            .param(anchor_param().help("Where the file sits on the canvas. Center is the default."))
            .param(
                Param::int("dx")
                    .pixels()
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .label("Offset X")
                    .help("Extra shift, in pixels, after the anchor."),
            )
            .param(
                Param::int("dy")
                    .pixels()
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .label("Offset Y")
                    .help("Extra shift, in pixels, after the anchor."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.layers.ensure(ctx.image);
        let requested = ctx.string("file")?;
        let names: Vec<String> = ctx.layers.opened.keys().cloned().collect();
        let Some(name) = check_opened(&names, &requested)? else {
            ctx.warn("Place has no opened file");
            return Ok(());
        };
        let file = ctx
            .layers
            .opened
            .get(&name)
            .expect("the opened file was just found")
            .clone();
        let anchor = Anchor::parse(&ctx.string("anchor")?)?;
        let dx = narrow(ctx.i64("dx")?);
        let dy = narrow(ctx.i64("dy")?);
        ctx.layers.place(&file, anchor, dx, dy)
    }
}

fn duplicate_layer(name: &str) -> EngineError {
    EngineError::param("name", format!("a layer named \"{name}\" already exists"))
}

fn new_layer_name(requested: &str) -> Result<String> {
    let trimmed = requested.trim();
    let name = if trimmed.is_empty() { "Layer" } else { trimmed };
    if name.eq_ignore_ascii_case(BACKGROUND) {
        return Err(EngineError::param(
            "name",
            "\"background\" is the base image. Choose another name",
        ));
    }
    Ok(name.to_owned())
}

fn opened_name(explicit: &str, path: &str) -> String {
    let explicit = explicit.trim();
    if !explicit.is_empty() {
        return explicit.to_owned();
    }
    Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "file".to_owned())
}

fn resolve_name(names: &[&str], name: &str) -> Result<Option<usize>> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(BACKGROUND) {
        return Ok(None);
    }
    if let Some(index) = names.iter().position(|candidate| *candidate == name) {
        return Ok(Some(index));
    }
    let matches: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.eq_ignore_ascii_case(name))
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [index] => Ok(Some(*index)),
        [] => Err(EngineError::param(
            "layer",
            format!("there is no layer named \"{name}\""),
        )),
        _ => Err(EngineError::param(
            "layer",
            format!("\"{name}\" matches more than one layer"),
        )),
    }
}

fn check_opened(names: &[String], name: &str) -> Result<Option<String>> {
    let name = name.trim();
    if name.is_empty() {
        return match names {
            [] => Ok(None),
            [only] => Ok(Some(only.clone())),
            _ => Err(EngineError::param("file", "name the opened file to place")),
        };
    }
    if let Some(found) = names.iter().find(|candidate| candidate.as_str() == name) {
        return Ok(Some(found.clone()));
    }
    let matches: Vec<&String> = names
        .iter()
        .filter(|candidate| candidate.eq_ignore_ascii_case(name))
        .collect();
    match matches.as_slice() {
        [only] => Ok(Some((*only).clone())),
        [] => Err(EngineError::param(
            "file",
            format!("no opened file named \"{name}\""),
        )),
        _ => Err(EngineError::param(
            "file",
            format!("\"{name}\" matches more than one opened file"),
        )),
    }
}

fn names_of(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

fn param_str(params: &Params, key: &str, default: &str) -> String {
    params
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or(default)
        .to_owned()
}

fn transparent(width: u32, height: u32) -> Result<Image> {
    let len = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| EngineError::new(ErrorCode::TooLarge, "layer is too large"))?;
    Image::from_rgba8(width, height, vec![0; len])
}

fn fit_top_left(image: &Image, width: u32, height: u32) -> Image {
    let mut pixels = vec![0; width as usize * height as usize * 4];
    blit(
        &mut pixels,
        width,
        height,
        &image.to_rgba8_vec(),
        image.width(),
        image.height(),
        0,
        0,
    );
    let mut fitted = Image::from_rgba8(width, height, pixels).expect("the canvas size matches");
    fitted.metadata = image.metadata.clone();
    fitted.orientation = image.orientation;
    fitted
}

fn scale_image(source: &Image, scale: f64, max_pixels: u64) -> Result<Image> {
    if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() < 1e-6 {
        return Ok(source.clone());
    }
    let width = (f64::from(source.width()) * scale).round().max(1.0) as u32;
    let height = (f64::from(source.height()) * scale).round().max(1.0) as u32;
    if width == source.width() && height == source.height() {
        return Ok(source.clone());
    }
    if u64::from(width) * u64::from(height) > max_pixels {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            format!("{width}x{height} exceeds the {max_pixels} pixel cap"),
        ));
    }
    let raw = source.to_rgba8_vec();
    let buffer = image::RgbaImage::from_raw(source.width(), source.height(), raw)
        .ok_or_else(|| EngineError::new(ErrorCode::Decode, "could not scale the opened file"))?;
    let scaled = image::imageops::resize(
        &buffer,
        width,
        height,
        image::imageops::FilterType::Triangle,
    );
    let mut image = Image::from_rgba8(width, height, scaled.into_raw())?;
    image.metadata = source.metadata.clone();
    image.orientation = source.orientation;
    Ok(image)
}

fn narrow(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

#[allow(clippy::too_many_arguments)]
fn blit(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    origin_x: i32,
    origin_y: i32,
) {
    for y in 0..src_h {
        for x in 0..src_w {
            let dx = origin_x + i32::try_from(x).unwrap_or(i32::MAX);
            let dy = origin_y + i32::try_from(y).unwrap_or(i32::MAX);
            let past_x = dx < 0 || dx >= i32::try_from(dst_w).unwrap_or(i32::MAX);
            let past_y = dy < 0 || dy >= i32::try_from(dst_h).unwrap_or(i32::MAX);
            if past_x || past_y {
                continue;
            }
            let from = ((y * src_w + x) * 4) as usize;
            let to = ((dy as u32 * dst_w + dx as u32) * 4) as usize;
            let over = over(
                [src[from], src[from + 1], src[from + 2], src[from + 3]],
                [dst[to], dst[to + 1], dst[to + 2], dst[to + 3]],
            );
            dst[to..to + 4].copy_from_slice(&over);
        }
    }
}

fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let sa = f64::from(src[3]) / 255.0;
    let da = f64::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let mix = |channel: usize| {
        ((f64::from(src[channel]) * sa + f64::from(dst[channel]) * da * (1.0 - sa)) / out_a).round()
            as u8
    };
    [mix(0), mix(1), mix(2), (out_a * 255.0).round() as u8]
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;
    use crate::cancel::CancelToken;
    use crate::params::Params;
    use crate::pipeline::{SourceInfo, execute};
    use crate::preview::{PreviewCache, Quality, render};
    use crate::registry::Backends;
    use crate::settings::Settings;
    use crate::stack::Stack;

    fn green() -> Image {
        Image::from_rgba8(3, 3, [0, 255, 0, 255].repeat(9)).expect("canvas")
    }

    fn params(pairs: &[(&str, serde_json::Value)]) -> Params {
        let mut values = Params::new();
        for (key, value) in pairs {
            values.insert(*key, value.clone());
        }
        values
    }

    fn source() -> SourceInfo {
        SourceInfo {
            path: PathBuf::from("canvas.png"),
            file_name: "canvas.png".to_owned(),
            stem: "canvas".to_owned(),
            format_name: "png".to_owned(),
            relative_dir: PathBuf::new(),
            index: 0,
        }
    }

    fn run(stack: &Stack, image: Image) -> Result<Image> {
        execute(
            stack,
            &crate::ops::builtin_registry(),
            &Backends::native_only(),
            image,
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .map(|result| result.image)
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("bedabelizer-layers-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) {
        image::save_buffer_with_format(
            path,
            pixels,
            width,
            height,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
    }

    fn place_stack(file: &Path, name: &str, anchor: &str) -> Stack {
        let mut stack = Stack::new();
        stack.insert_below(
            "open_file",
            params(&[
                ("file", json!(file.to_string_lossy())),
                ("name", json!(name)),
            ]),
        );
        stack.insert_below("create_layer", params(&[("name", json!("Mark"))]));
        stack.insert_below("set_layer", params(&[("layer", json!("Mark"))]));
        stack.insert_below(
            "place",
            params(&[("file", json!(name)), ("anchor", json!(anchor))]),
        );
        stack
    }

    #[test]
    fn an_operation_without_layers_still_edits_the_whole_image() {
        let mut stack = Stack::new();
        stack.insert_below("invert_color", Params::new());
        let image = run(&stack, green()).unwrap();
        assert_eq!(image.pixel(0, 0), [255, 0, 255, 255]);
    }

    #[test]
    fn place_defaults_to_the_center_and_later_ops_edit_that_layer() {
        let dir = TempDir::new("center");
        let red = dir.0.join("red.png");
        write_png(&red, 1, 1, &[255, 0, 0, 255]);
        let mut stack = place_stack(&red, "red", "center");
        let registry = crate::ops::builtin_registry();
        assert!(stack.alerts(&registry, &Backends::native_only()).is_empty());
        let placed = run(&stack, green()).unwrap();
        assert_eq!(placed.pixel(1, 1), [255, 0, 0, 255]);
        assert_eq!(placed.pixel(0, 0), [0, 255, 0, 255]);

        stack.insert_below("invert_color", Params::new());
        let inverted = run(&stack, green()).unwrap();
        assert_eq!(
            inverted.pixel(1, 1),
            [0, 255, 255, 255],
            "the placed pixel inverts"
        );
        assert_eq!(
            inverted.pixel(0, 0),
            [0, 255, 0, 255],
            "the background stays"
        );

        stack.insert_below("set_layer", params(&[("layer", json!(BACKGROUND))]));
        stack.insert_below("invert_color", Params::new());
        let base = run(&stack, green()).unwrap();
        assert_eq!(
            base.pixel(0, 0),
            [255, 0, 255, 255],
            "the base image inverts"
        );
        assert_eq!(
            base.pixel(1, 1),
            [0, 255, 255, 255],
            "the layer keeps the color the earlier invert gave it"
        );
    }

    #[test]
    fn flip_on_a_layer_leaves_the_background_where_it_was() {
        let dir = TempDir::new("flip");
        let red = dir.0.join("red.png");
        write_png(&red, 1, 1, &[255, 0, 0, 255]);
        let mut stack = place_stack(&red, "red", "top_left");
        stack.insert_below("flip_h", Params::new());
        let mut canvas = green();
        canvas.rgba8_mut()[0..4].copy_from_slice(&[0, 0, 255, 255]);
        let image = run(&stack, canvas).unwrap();
        assert_eq!(image.pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(image.pixel(2, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn a_missing_file_is_an_alert_and_a_bad_layer_name_is_an_alert() {
        let registry = crate::ops::builtin_registry();
        let mut stack = Stack::new();
        stack.insert_below(
            "open_file",
            params(&[("file", json!("/no/such/bedabelizer-layer.png"))]),
        );
        let alerts = stack.alerts(&registry, &Backends::native_only());
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::FileMissing)
        );
        let image = run(&stack, green()).unwrap();
        assert_eq!(image.pixel(0, 0), [0, 255, 0, 255]);

        let mut named = Stack::new();
        named.insert_below("set_layer", params(&[("layer", json!("Missing"))]));
        let alerts = named.alerts(&registry, &Backends::native_only());
        assert!(
            alerts.iter().any(|alert| alert.message.contains("Missing")),
            "{alerts:?}"
        );

        let mut twice = Stack::new();
        twice.insert_below("create_layer", params(&[("name", json!("Mark"))]));
        twice.insert_below("create_layer", params(&[("name", json!("Mark"))]));
        let alerts = twice.alerts(&registry, &Backends::native_only());
        assert!(
            alerts
                .iter()
                .any(|alert| alert.message.contains("already exists")),
            "{alerts:?}"
        );

        let mut place = Stack::new();
        place.insert_below("place", params(&[("file", json!("logo"))]));
        let alerts = place.alerts(&registry, &Backends::native_only());
        assert!(
            alerts.iter().any(|alert| alert.message.contains("logo")),
            "{alerts:?}"
        );
    }

    #[test]
    fn place_with_nothing_open_leaves_the_image_unchanged() {
        let mut stack = Stack::new();
        stack.insert_below("place", Params::new());
        let image = run(&stack, green()).unwrap();
        assert_eq!(image.to_rgba8_vec(), green().to_rgba8_vec());
    }

    #[test]
    fn place_uses_the_named_opened_file() {
        let dir = TempDir::new("which");
        let red = dir.0.join("red.png");
        let blue = dir.0.join("blue.png");
        write_png(&red, 1, 1, &[255, 0, 0, 255]);
        write_png(&blue, 1, 1, &[0, 0, 255, 255]);
        let mut stack = Stack::new();
        stack.insert_below(
            "open_file",
            params(&[
                ("file", json!(red.to_string_lossy())),
                ("name", json!("red")),
            ]),
        );
        stack.insert_below(
            "open_file",
            params(&[
                ("file", json!(blue.to_string_lossy())),
                ("name", json!("blue")),
            ]),
        );
        stack.insert_below("create_layer", params(&[("name", json!("Mark"))]));
        stack.insert_below("set_layer", params(&[("layer", json!("Mark"))]));
        stack.insert_below(
            "place",
            params(&[("file", json!("blue")), ("anchor", json!("center"))]),
        );
        let image = run(&stack, green()).unwrap();
        assert_eq!(image.pixel(1, 1), [0, 0, 255, 255]);
    }

    #[test]
    fn a_cached_prefix_still_edits_the_layer_and_not_the_flattened_picture() {
        let dir = TempDir::new("cache");
        let canvas = dir.0.join("canvas.png");
        let red = dir.0.join("red.png");
        write_png(&canvas, 3, 3, &[0, 255, 0, 255].repeat(9));
        write_png(&red, 1, 1, &[255, 0, 0, 255]);
        let mut stack = place_stack(&red, "red", "center");
        let registry = crate::ops::builtin_registry();
        let mut cache = PreviewCache::new(64 << 20);
        let first = render(
            &mut cache,
            &stack,
            &registry,
            &Backends::native_only(),
            &Settings::default(),
            &canvas,
            Some(3),
            Quality::Full,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(first.computed, 4);
        stack.insert_below("invert_color", Params::new());
        let second = render(
            &mut cache,
            &stack,
            &registry,
            &Backends::native_only(),
            &Settings::default(),
            &canvas,
            Some(4),
            Quality::Full,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(second.resumed_after, Some(3));
        assert_eq!(second.computed, 1);
        assert_eq!(second.image.pixel(1, 1), [0, 255, 255, 255]);
        assert_eq!(second.image.pixel(0, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn deleting_an_ellipse_from_a_black_layer_reveals_the_background() {
        let mut stack = Stack::new();
        stack.insert_below("create_layer", params(&[("name", json!("Layer"))]));
        stack.insert_below("set_layer", params(&[("layer", json!("Layer"))]));
        stack.insert_below("rect", params(&[("rect", json!([0.0, 0.0, 8.0, 8.0]))]));
        stack.insert_below("select_rect", Params::new());
        stack.insert_below("color_preset", params(&[("color", json!("#000000ff"))]));
        stack.insert_below("fill_selected_color", Params::new());
        stack.insert_below("select_ellipse", Params::new());
        stack.insert_below("delete_selected", Params::new());
        let image = run(
            &stack,
            Image::from_rgba8(8, 8, [0, 255, 0, 255].repeat(64)).unwrap(),
        )
        .unwrap();
        assert_eq!(
            image.pixel(4, 4),
            [0, 255, 0, 255],
            "the hole shows the photo"
        );
        assert_eq!(
            image.pixel(0, 0),
            [0, 0, 0, 255],
            "the layer stays black outside the circle"
        );
    }
}
