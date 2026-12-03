//! Skip rules and notes.
//!
//! A skip is decided at its own line and ends the run for that file. Later lines
//! do not run. A note changes neither pixels nor the preview hash.

use crate::error::Result;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    for kind in SkipKind::ALL {
        ops.push(Box::new(Skip(kind)));
    }
    ops.push(Box::new(Note));
}

#[derive(Clone, Copy)]
enum SkipKind {
    Wider,
    Narrower,
    Taller,
    Shorter,
    Landscape,
    Portrait,
    Square,
    Format,
    SizeOver,
    HasAlpha,
    Name,
}

impl SkipKind {
    const ALL: [Self; 11] = [
        Self::Wider,
        Self::Narrower,
        Self::Taller,
        Self::Shorter,
        Self::Landscape,
        Self::Portrait,
        Self::Square,
        Self::Format,
        Self::SizeOver,
        Self::HasAlpha,
        Self::Name,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Wider => "skip_wider",
            Self::Narrower => "skip_narrower",
            Self::Taller => "skip_taller",
            Self::Shorter => "skip_shorter",
            Self::Landscape => "skip_landscape",
            Self::Portrait => "skip_portrait",
            Self::Square => "skip_square",
            Self::Format => "skip_format",
            Self::SizeOver => "skip_size_over",
            Self::HasAlpha => "skip_has_alpha",
            Self::Name => "skip_name_matches",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Wider => "Skip if wider",
            Self::Narrower => "Skip if narrower",
            Self::Taller => "Skip if taller",
            Self::Shorter => "Skip if shorter",
            Self::Landscape => "Skip if landscape",
            Self::Portrait => "Skip if portrait",
            Self::Square => "Skip if square",
            Self::Format => "Skip if format",
            Self::SizeOver => "Skip if size over",
            Self::HasAlpha => "Skip if has alpha",
            Self::Name => "Skip if name matches",
        }
    }

    fn takes_number(self) -> bool {
        matches!(
            self,
            Self::Wider | Self::Narrower | Self::Taller | Self::Shorter | Self::SizeOver
        )
    }
}

struct Skip(SkipKind);
struct Note;

fn flow(id: &'static str, name: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Flow, Backend::Native).family("skip")
}

impl Operation for Skip {
    fn spec(&self) -> OpSpec {
        let mut spec = flow(self.0.id(), self.0.name());
        spec = match self.0 {
            SkipKind::Wider | SkipKind::Taller => spec.param(
                Param::int("pixels")
                    .default_int(i64::MAX / 2)
                    .label("Pixels")
                    .pixels(),
            ),
            SkipKind::Narrower | SkipKind::Shorter => {
                spec.param(Param::int("pixels").label("Pixels").pixels())
            }
            SkipKind::SizeOver => {
                spec.param(Param::int("bytes").default_int(i64::MAX / 2).label("Bytes"))
            }
            SkipKind::Format => spec.param(Param::text("format", "").label("Format")),
            SkipKind::Name => spec.param(Param::text("pattern", "").label("Pattern").help(
                "A glob. * and ? are wildcards. Matching ignores case on macOS and Windows.",
            )),
            SkipKind::Landscape | SkipKind::Portrait | SkipKind::Square | SkipKind::HasAlpha => {
                spec
            }
        };
        if self.0.takes_number() {
            spec = spec.input(Slot::optional("value", ValueKind::Number));
        }
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = ctx.image.width();
        let height = ctx.image.height();
        let skip = match self.0 {
            SkipKind::Wider => width as f64 > threshold(ctx, "pixels")?,
            SkipKind::Narrower => (width as f64) < threshold(ctx, "pixels")?,
            SkipKind::Taller => height as f64 > threshold(ctx, "pixels")?,
            SkipKind::Shorter => (height as f64) < threshold(ctx, "pixels")?,
            SkipKind::Landscape => width > height,
            SkipKind::Portrait => height > width,
            SkipKind::Square => width == height,
            SkipKind::Format => {
                let format = ctx.string("format")?;
                !format.is_empty() && format.eq_ignore_ascii_case(&ctx.source.format_name)
            }
            SkipKind::SizeOver => file_len(ctx) > threshold(ctx, "bytes")?,
            SkipKind::HasAlpha => has_alpha(ctx),
            SkipKind::Name => {
                let pattern = ctx.string("pattern")?;
                !pattern.is_empty() && name_matches(&pattern, &ctx.source.file_name)
            }
        };
        if skip {
            ctx.output.skip_rule = Some(self.0.id().to_owned());
        }
        Ok(())
    }
}

impl Operation for Note {
    fn spec(&self) -> OpSpec {
        OpSpec::new("note", "Note", Category::Flow, Backend::Native)
    }

    fn run(&self, _ctx: &mut Ctx<'_>) -> Result<()> {
        Ok(())
    }
}

fn threshold(ctx: &Ctx<'_>, key: &str) -> Result<f64> {
    if let Some(Value::Number(number)) = ctx.inputs.get("value") {
        return Ok(*number);
    }
    Ok(ctx.i64(key)? as f64)
}

fn file_len(ctx: &Ctx<'_>) -> f64 {
    std::fs::metadata(&ctx.source.path)
        .map(|meta| meta.len() as f64)
        .unwrap_or(0.0)
}

fn has_alpha(ctx: &Ctx<'_>) -> bool {
    ctx.image
        .to_rgba8_vec()
        .chunks_exact(4)
        .any(|pixel| pixel[3] != 255)
}

/// Whether `name` matches the glob `pattern`. The case is ignored on macOS and Windows,
/// whose file systems ignore it, and counts on every other system.
pub(crate) fn name_matches(pattern: &str, name: &str) -> bool {
    let fold = cfg!(any(target_os = "macos", target_os = "windows"));
    let pattern = if fold {
        pattern.to_ascii_lowercase()
    } else {
        pattern.to_owned()
    };
    let name = if fold {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    };
    glob(pattern.as_bytes(), name.as_bytes())
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let mut pattern_at = 0;
    let mut text_at = 0;
    let mut star = None;
    let mut star_text = 0;
    while text_at < text.len() {
        if pattern_at < pattern.len()
            && (pattern[pattern_at] == b'?' || pattern[pattern_at] == text[text_at])
        {
            pattern_at += 1;
            text_at += 1;
        } else if pattern_at < pattern.len() && pattern[pattern_at] == b'*' {
            star = Some(pattern_at);
            star_text = text_at;
            pattern_at += 1;
        } else if let Some(saved) = star {
            pattern_at = saved + 1;
            star_text += 1;
            text_at = star_text;
        } else {
            return false;
        }
    }
    while pattern_at < pattern.len() && pattern[pattern_at] == b'*' {
        pattern_at += 1;
    }
    pattern_at == pattern.len()
}

#[cfg(test)]
mod tests {
    use crate::batch::{BatchRequest, FileStatus, run_batch};
    use crate::image::Image;
    use crate::ops::builtin_registry;
    use crate::output::{FormatState, OutputFormat};
    use crate::params::Params;
    use crate::pipeline::{SourceInfo, execute};
    use crate::registry::Backends;
    use crate::settings::Settings;
    use crate::stack::Stack;
    use crate::value::Rgba;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    fn source(name: &str) -> SourceInfo {
        SourceInfo {
            path: PathBuf::from(name),
            file_name: name.to_owned(),
            stem: "a".to_owned(),
            format_name: "png".to_owned(),
            relative_dir: PathBuf::new(),
            index: 0,
        }
    }

    fn paint(width: u32) -> Image {
        let mut pixels = [0, 0, 255, 255].repeat(width as usize);
        pixels[0] = 255;
        pixels[1] = 0;
        pixels[2] = 0;
        Image::from_rgba8(width, 1, pixels).unwrap()
    }

    fn finish(
        image: Image,
        source: SourceInfo,
        build: impl FnOnce(&mut Stack),
    ) -> (Image, Option<String>) {
        let mut stack = Stack::new();
        build(&mut stack);
        let result = execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            image,
            &source,
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap();
        (result.image, result.skipped)
    }

    #[test]
    fn wider_than_100_skips_101_and_leaves_100_and_later_lines_do_not_run() {
        let (kept, skipped) = finish(paint(100), source("a.png"), |stack| {
            let mut params = Params::new();
            params.insert("pixels", json!(100));
            stack.insert_below("skip_wider", params);
            stack.insert_below("flip_h", Params::new());
        });
        assert!(skipped.is_none());
        assert_eq!(kept.pixel(0, 0)[2], 255, "the flip ran");

        let original = paint(101);
        let (skipped_image, rule) = finish(original.clone(), source("a.png"), |stack| {
            let mut params = Params::new();
            params.insert("pixels", json!(100));
            stack.insert_below("skip_wider", params);
            stack.insert_below("flip_h", Params::new());
        });
        assert_eq!(rule.as_deref(), Some("skip_wider"));
        assert_eq!(skipped_image.to_rgba8_vec(), original.to_rgba8_vec());
    }

    #[test]
    fn a_number_input_name_and_note_follow_their_rules() {
        let (image, rule) = finish(paint(40), source("Photo.PNG"), |stack| {
            let mut number = Params::new();
            number.insert("value", json!(30));
            let number_id = stack.insert_below("number", number);
            let id = stack.insert_below("skip_wider", Params::new());
            stack.set_binding(&id, "value", Some(number_id));
            stack.insert_below("flip_h", Params::new());
        });
        assert_eq!(rule.as_deref(), Some("skip_wider"));
        assert_eq!(
            image.pixel(0, 0)[0],
            255,
            "the flip after the skip did not run"
        );

        let (named, rule) = finish(paint(4), source("Photo.PNG"), |stack| {
            let mut params = Params::new();
            // The same case as the file name, so it matches on every platform. The case rule
            // has its own test.
            params.insert("pattern", json!("Photo.*"));
            stack.insert_below("skip_name_matches", params);
        });
        assert_eq!(rule.as_deref(), Some("skip_name_matches"));
        assert_eq!(named.pixel(0, 0)[0], 255);

        let original = paint(4);
        let (noted, rule) = finish(original.clone(), source("Photo.PNG"), |stack| {
            stack.insert_below("note", Params::new());
            stack.insert_below("flip_h", Params::new());
        });
        assert!(rule.is_none());
        assert_ne!(noted.to_rgba8_vec(), original.to_rgba8_vec());
    }

    #[test]
    fn the_batch_report_says_skipped_by_rule() {
        let root = std::env::temp_dir().join(format!("bedabelizer-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("in")).unwrap();
        write_width(&root.join("in/w100.png"), 100);
        write_width(&root.join("in/w101.png"), 101);
        let stack = Stack::from_json(
            r#"{"version":1,"lines":[
                {"id":"k","fn":"skip_wider","params":{"pixels":100}},
                {"id":"f","fn":"set_format","params":{"format":"png"}},
                {"id":"s","fn":"save","params":{"if_exists":"overwrite"}}
            ]}"#,
        )
        .unwrap();
        let report = run_batch(&BatchRequest {
            stack,
            input: root.join("in"),
            output: root.join("out"),
            settings: Settings::default(),
            recursive: false,
            dry_run: false,
            allow_no_save: false,
            files: Vec::new(),
            beside_sources: false,
        })
        .unwrap();
        let narrow = report
            .files
            .iter()
            .find(|file| file.source.ends_with("w100.png"))
            .unwrap();
        let wide = report
            .files
            .iter()
            .find(|file| file.source.ends_with("w101.png"))
            .unwrap();
        assert_eq!(narrow.status, FileStatus::Written);
        assert_eq!(wide.status, FileStatus::SkippedByRule);
        assert_eq!(wide.message.as_deref(), Some("skip_wider"));
        assert!(!root.join("out/w101.png").exists());
        assert!(root.join("out/w100.png").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn write_width(path: &Path, width: u32) {
        let image = Image::from_rgba8(width, 1, [1, 2, 3, 255].repeat(width as usize)).unwrap();
        let bytes = crate::io::encode(
            &image,
            &FormatState {
                format: OutputFormat::Png,
                quality: 80,
                lossless: true,
                background: Rgba::new(0, 0, 0, 255),
            },
        )
        .unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}
