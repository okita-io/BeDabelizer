//! Metadata lines. Pixels stay put. Stripping and writing are checked by reading
//! the encoded file back.

use std::path::Path;

use crate::error::{EngineError, ErrorCode, Result};
use crate::exif;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(Strip(StripMode::All)));
    ops.push(Box::new(Strip(StripMode::Gps)));
    ops.push(Box::new(Strip(StripMode::Exif)));
    ops.push(Box::new(SetDpi));
    ops.push(Box::new(EmbedProfile));
    ops.push(Box::new(SetField));
}

#[derive(Clone, Copy)]
enum StripMode {
    All,
    Gps,
    Exif,
}

impl StripMode {
    fn id(self) -> &'static str {
        match self {
            Self::All => "strip_all",
            Self::Gps => "strip_gps",
            Self::Exif => "strip_exif",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::All => "Strip metadata (all)",
            Self::Gps => "Strip metadata (GPS)",
            Self::Exif => "Strip metadata (EXIF)",
        }
    }
}

struct Strip(StripMode);
struct SetDpi;
struct EmbedProfile;
struct SetField;

fn meta(id: &'static str, name: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Metadata, Backend::Native)
}

impl Operation for Strip {
    fn spec(&self) -> OpSpec {
        meta(self.0.id(), self.0.name()).family("strip")
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        match self.0 {
            StripMode::All => {
                ctx.image.metadata.exif = None;
                ctx.image.metadata.icc = None;
                ctx.image.metadata.dpi = None;
            }
            StripMode::Gps => {
                if let Some(exif) = ctx.image.metadata.exif.as_deref() {
                    ctx.image.metadata.exif = Some(exif::strip_gps(exif));
                }
            }
            StripMode::Exif => {
                ctx.image.metadata.exif = None;
                ctx.image.metadata.dpi = None;
            }
        }
        Ok(())
    }
}

impl Operation for SetDpi {
    fn spec(&self) -> OpSpec {
        meta("set_dpi", "Set DPI")
            .param(
                Param::int("x")
                    .default_int(72)
                    .label("Horizontal DPI")
                    .pixels(),
            )
            .param(
                Param::int("y")
                    .default_int(72)
                    .label("Vertical DPI")
                    .pixels(),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let x = u32::try_from(ctx.i64("x")?.max(1)).unwrap_or(u32::MAX);
        let y = u32::try_from(ctx.i64("y")?.max(1)).unwrap_or(u32::MAX);
        ctx.image.metadata.dpi = Some((x, y));
        ctx.image.metadata.exif = Some(exif::with_dpi(
            ctx.image.metadata.exif.as_deref().unwrap_or(&[]),
            x,
            y,
        ));
        Ok(())
    }
}

impl Operation for EmbedProfile {
    fn spec(&self) -> OpSpec {
        meta("embed_profile", "Embed color profile").param(
            Param::path("file", "")
                .label("Profile")
                .help("An ICC file. An empty path leaves the current profile alone."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let path = ctx.string("file")?;
        if path.is_empty() {
            return Ok(());
        }
        let file = Path::new(&path);
        if !file.is_file() {
            return Err(EngineError::new(
                ErrorCode::FileMissing,
                format!("color profile \"{path}\" does not exist"),
            ));
        }
        let bytes = std::fs::read(file).map_err(|err| {
            EngineError::new(ErrorCode::Io, format!("could not read \"{path}\": {err}"))
        })?;
        ctx.image.metadata.icc = Some(bytes);
        Ok(())
    }
}

impl Operation for SetField {
    fn spec(&self) -> OpSpec {
        meta("set_meta", "Set metadata field")
            .param(
                Param::text("field", "ImageDescription")
                    .label("Field")
                    .help("An EXIF name, or XMP or IPTC."),
            )
            .param(Param::text("value", "").label("Value"))
            .input(Slot::optional("text", ValueKind::String))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let field = ctx.string("field")?;
        let value = match ctx.inputs.get("text") {
            Some(Value::String(text)) => text.clone(),
            _ => ctx.string("value")?,
        };
        let Some(exif) = exif::with_text(ctx.image.metadata.exif.as_deref(), &field, &value) else {
            ctx.warn(format!("metadata field '{field}' cannot be written"));
            return Ok(());
        };
        ctx.image.metadata.exif = Some(exif);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    use std::path::PathBuf;

    fn source() -> SourceInfo {
        SourceInfo {
            path: PathBuf::from("a.png"),
            file_name: "a.png".to_owned(),
            stem: "a".to_owned(),
            format_name: "png".to_owned(),
            relative_dir: PathBuf::new(),
            index: 0,
        }
    }

    fn run(image: Image, build: impl FnOnce(&mut Stack)) -> Image {
        let mut stack = Stack::new();
        build(&mut stack);
        execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            image,
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap()
        .image
    }

    fn png_round_trip(image: &Image) -> Image {
        let bytes = crate::io::encode(
            image,
            &FormatState {
                format: OutputFormat::Png,
                quality: 80,
                lossless: true,
                background: Rgba::new(0, 0, 0, 255),
            },
        )
        .unwrap();
        let path = std::env::temp_dir().join(format!(
            "bedabelizer-meta-{}-{}.png",
            std::process::id(),
            bytes.len()
        ));
        std::fs::write(&path, bytes).unwrap();
        let (decoded, _) = crate::io::decode(&path, &Settings::default()).unwrap();
        let _ = std::fs::remove_file(path);
        decoded
    }

    fn described_with_gps() -> Vec<u8> {
        let mut exif = exif::with_text(None, "ImageDescription", "Hi").unwrap();
        // A GPS pointer sitting after the IFD. Stripping must drop the pointer only.
        let gps_at = exif.len() as u32;
        exif.extend([0, 0, 0, 0, 0, 0]);
        let count = u16::from_be_bytes([exif[8], exif[9]]);
        let entry = 10 + usize::from(count) * 12;
        exif.splice(entry..entry, [0; 12]);
        let count = count + 1;
        exif[8..10].copy_from_slice(&count.to_be_bytes());
        exif[entry..entry + 2].copy_from_slice(&0x8825u16.to_be_bytes());
        exif[entry + 2..entry + 4].copy_from_slice(&4u16.to_be_bytes());
        exif[entry + 4..entry + 8].copy_from_slice(&1u32.to_be_bytes());
        exif[entry + 8..entry + 12].copy_from_slice(&(gps_at + 12).to_be_bytes());
        exif
    }

    #[test]
    fn stripping_gps_keeps_the_description_and_the_other_strips_read_back() {
        let mut image = Image::from_rgba8(1, 1, vec![1, 2, 3, 255]).unwrap();
        image.metadata.exif = Some(described_with_gps());
        image.metadata.icc = Some(b"profile-bytes".to_vec());
        let pixels = image.to_rgba8_vec();
        let gps = run(image.clone(), |stack| {
            stack.insert_below("strip_gps", Params::new());
        });
        assert_eq!(gps.to_rgba8_vec(), pixels);
        let gps_exif = gps.metadata.exif.as_deref().unwrap();
        assert_eq!(
            exif::text(gps_exif, "ImageDescription").as_deref(),
            Some("Hi")
        );
        assert!(!gps_exif.windows(2).any(|bytes| bytes == [0x88, 0x25]));
        assert!(gps.metadata.icc.is_some());

        let exif_only = run(image.clone(), |stack| {
            stack.insert_below("strip_exif", Params::new());
        });
        let back = png_round_trip(&exif_only);
        assert!(back.metadata.exif.is_none());
        assert_eq!(
            back.metadata.icc.as_deref(),
            Some(b"profile-bytes".as_slice())
        );

        let all = run(image, |stack| {
            stack.insert_below("strip_all", Params::new());
        });
        let back = png_round_trip(&all);
        assert!(back.metadata.exif.is_none());
        assert!(back.metadata.icc.is_none());
    }

    #[test]
    fn dpi_profile_and_a_string_input_round_trip() {
        let image = Image::from_rgba8(2, 2, [9, 8, 7, 255].repeat(4)).unwrap();
        let pixels = image.to_rgba8_vec();
        let dpi = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("x", json!(300));
            params.insert("y", json!(150));
            stack.insert_below("set_dpi", params);
        });
        assert_eq!(dpi.to_rgba8_vec(), pixels);
        let back = png_round_trip(&dpi);
        assert_eq!(back.metadata.dpi, Some((300, 150)));
        assert_eq!(back.to_rgba8_vec(), pixels);

        let path = std::env::temp_dir().join(format!("bedabelizer-icc-{}.icc", std::process::id()));
        std::fs::write(&path, b"not-a-real-profile").unwrap();
        let embedded = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("file", json!(path.to_string_lossy()));
            stack.insert_below("embed_profile", params);
        });
        let back = png_round_trip(&embedded);
        assert_eq!(
            back.metadata.icc.as_deref(),
            Some(b"not-a-real-profile".as_slice())
        );
        let _ = std::fs::remove_file(path);

        let tagged = run(image, |stack| {
            let mut text = Params::new();
            text.insert("text", json!("from-input"));
            let text_id = stack.insert_below("text", text);
            let mut params = Params::new();
            params.insert("field", json!("Artist"));
            let id = stack.insert_below("set_meta", params);
            stack.set_binding(&id, "text", Some(text_id));
        });
        let back = png_round_trip(&tagged);
        assert_eq!(
            exif::text(back.metadata.exif.as_deref().unwrap(), "Artist").as_deref(),
            Some("from-input")
        );
    }
}
