//! Set name, Set format, and the filename those lines produce.

use crate::error::{EngineError, Result};
use crate::params::{read_bool, read_color, read_i64, read_string};
use crate::registry::OpSpec;
use crate::value::Rgba;

/// Formats this slice can encode without an external tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Tga,
    Ico,
    Qoi,
    Pnm,
    Exr,
    Hdr,
}

impl OutputFormat {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.to_ascii_lowercase().as_str() {
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "webp" => Self::Webp,
            "gif" => Self::Gif,
            "bmp" => Self::Bmp,
            "tif" | "tiff" => Self::Tiff,
            "tga" => Self::Tga,
            "ico" => Self::Ico,
            "qoi" => Self::Qoi,
            "pnm" | "ppm" | "pgm" | "pbm" => Self::Pnm,
            "exr" => Self::Exr,
            "hdr" => Self::Hdr,
            _ => return None,
        })
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Tga => "tga",
            Self::Ico => "ico",
            Self::Qoi => "qoi",
            Self::Pnm => "pnm",
            Self::Exr => "exr",
            Self::Hdr => "hdr",
        }
    }

    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Tiff => "tif",
            other => other.as_str(),
        }
    }

    /// JPEG and BMP have no alpha channel.
    #[must_use]
    pub fn needs_flatten(self) -> bool {
        matches!(self, Self::Jpeg | Self::Bmp)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameState {
    pub set: bool,
    pub rename: String,
    pub prefix: String,
    pub suffix: String,
    pub use_number: bool,
    pub separator: String,
    pub start: i64,
    pub step: i64,
    pub padding: usize,
    pub text_input: Option<String>,
}

impl Default for NameState {
    fn default() -> Self {
        Self {
            set: false,
            rename: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            use_number: false,
            separator: "-".to_owned(),
            start: 1,
            step: 1,
            padding: 0,
            text_input: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatState {
    pub format: OutputFormat,
    pub quality: u8,
    pub lossless: bool,
    pub background: Rgba,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutputState {
    pub name: NameState,
    pub format: Option<FormatState>,
    /// Notes from a line that still produced a value, such as a missing metadata field.
    pub warnings: Vec<String>,
    /// The skip rule that ended this run, when one matched.
    pub skip_rule: Option<String>,
    /// The stack's alpha backdrop. A format with no alpha channel flattens onto it unless a
    /// Set format line or a color above says otherwise.
    pub backdrop: Option<Rgba>,
}

impl OutputState {
    pub fn apply_name(
        &mut self,
        spec: &OpSpec,
        params: &crate::params::Params,
        text_input: Option<String>,
    ) -> Result<()> {
        let rename = read_string(spec.param_named("rename").unwrap(), params)?;
        let prefix = read_string(spec.param_named("prefix").unwrap(), params)?;
        let suffix = read_string(spec.param_named("suffix").unwrap(), params)?;
        let use_number = read_bool(spec.param_named("number").unwrap(), params)?;
        let separator = read_string(spec.param_named("separator").unwrap(), params)?;
        let start = read_i64(spec.param_named("start").unwrap(), params)?;
        let step = read_i64(spec.param_named("step").unwrap(), params)?;
        let padding =
            usize::try_from(read_i64(spec.param_named("padding").unwrap(), params)?.max(0))
                .unwrap_or(0);
        self.name = NameState {
            set: true,
            rename,
            prefix,
            suffix,
            use_number,
            separator,
            start,
            step,
            padding,
            text_input,
        };
        Ok(())
    }

    pub fn apply_format(&mut self, spec: &OpSpec, params: &crate::params::Params) -> Result<()> {
        let name = read_string(spec.param_named("format").unwrap(), params)?;
        let Some(format) = OutputFormat::parse(&name) else {
            return Err(EngineError::param(
                "format",
                format!("\"{name}\" is not a writable format"),
            ));
        };
        let quality = read_i64(spec.param_named("quality").unwrap(), params)?.clamp(1, 100);
        let quality = u8::try_from(quality).unwrap_or(82);
        let lossless = read_bool(spec.param_named("lossless").unwrap(), params)?;
        let background = read_color(spec.param_named("background").unwrap(), params)?;
        self.format = Some(FormatState {
            format,
            quality,
            lossless,
            background,
        });
        Ok(())
    }
}

/// The number a `Set name` line assigns to discovery index `index` (zero-based).
#[must_use]
pub fn counter_value(name: &NameState, index: usize) -> i64 {
    name.start.saturating_add(
        name.step
            .saturating_mul(i64::try_from(index).unwrap_or(i64::MAX)),
    )
}

/// Filename for one save, including the extension.
#[must_use]
pub fn output_file_name(
    state: &OutputState,
    original_file: &str,
    stem: &str,
    source_format: &str,
    index: usize,
) -> String {
    let format = state
        .format
        .as_ref()
        .map(|fmt| fmt.format)
        .or_else(|| OutputFormat::parse(source_format))
        .unwrap_or(OutputFormat::Png);
    if !state.name.set && state.format.is_none() {
        return limit_bytes(sanitize_file_name(original_file), 255);
    }
    let ext = format.extension();
    let stem = if state.name.set {
        assemble_stem(&state.name, stem, index)
    } else {
        sanitize_component(stem)
    };
    limit_bytes(format!("{stem}.{ext}"), 255)
}

fn assemble_stem(name: &NameState, original_stem: &str, index: usize) -> String {
    let base = if !name.rename.is_empty() {
        name.rename.clone()
    } else if let Some(text) = name.text_input.as_ref().filter(|text| !text.is_empty()) {
        text.clone()
    } else {
        original_stem.to_owned()
    };
    let mut stem = format!("{}{base}{}", name.prefix, name.suffix);
    if name.use_number {
        let number = counter_value(name, index);
        let rendered = if name.padding == 0 {
            number.to_string()
        } else {
            format!("{number:0width$}", width = name.padding)
        };
        stem.push_str(&name.separator);
        stem.push_str(&rendered);
    }
    sanitize_component(&stem)
}

/// Replace characters that are illegal in a file name on macOS, Windows, or Linux.
#[must_use]
pub fn sanitize_component(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() || out.chars().all(|ch| ch == '.') {
        out = "_".to_owned();
    }
    let stem = out.split('.').next().unwrap_or(&out);
    if is_reserved_windows_name(stem) {
        out.push('_');
    }
    out
}

fn sanitize_file_name(file_name: &str) -> String {
    let Some((stem, ext)) = file_name.rsplit_once('.') else {
        return sanitize_component(file_name);
    };
    if ext.is_empty() {
        return sanitize_component(file_name);
    }
    format!("{}.{}", sanitize_component(stem), sanitize_component(ext))
}

fn is_reserved_windows_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0')
}

fn limit_bytes(name: String, max: usize) -> String {
    if name.len() <= max {
        return name;
    }
    let (stem, ext) = name
        .rsplit_once('.')
        .map(|(s, e)| (s.to_owned(), format!(".{e}")))
        .unwrap_or((name, String::new()));
    let keep = max.saturating_sub(ext.len()).max(1);
    let mut stem = stem;
    while stem.len() > keep {
        stem.pop();
    }
    while stem.ends_with(' ') || stem.ends_with('.') {
        stem.pop();
    }
    if stem.is_empty() {
        stem = "_".to_owned();
    }
    format!("{stem}{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_name() -> NameState {
        NameState {
            set: true,
            rename: String::new(),
            prefix: "web-".to_owned(),
            suffix: "-final".to_owned(),
            use_number: true,
            separator: "-".to_owned(),
            start: 1,
            step: 1,
            padding: 0,
            text_input: None,
        }
    }

    #[test]
    fn readme_example_names_two_files() {
        let state = OutputState {
            name: sample_name(),
            format: Some(FormatState {
                format: OutputFormat::Webp,
                quality: 82,
                lossless: false,
                background: Rgba::new(255, 255, 255, 255),
            }),
            ..OutputState::default()
        };
        assert_eq!(
            output_file_name(&state, "photo.png", "photo", "png", 0),
            "web-photo-final-1.webp"
        );
        assert_eq!(
            output_file_name(&state, "photo.png", "photo", "png", 1),
            "web-photo-final-2.webp"
        );
    }

    #[test]
    fn padding_start_and_step() {
        let mut name = sample_name();
        name.padding = 3;
        name.prefix.clear();
        name.suffix.clear();
        let state = OutputState {
            name: name.clone(),
            format: None,
            ..OutputState::default()
        };
        assert_eq!(
            output_file_name(&state, "a.png", "a", "png", 0),
            "a-001.png"
        );
        name.padding = 0;
        name.start = 10;
        name.step = 5;
        assert_eq!(counter_value(&name, 0), 10);
        assert_eq!(counter_value(&name, 1), 15);
        assert_eq!(counter_value(&name, 2), 20);
        name.padding = 2;
        name.start = 100;
        name.step = 1;
        let rendered = assemble_stem(&name, "a", 0);
        assert_eq!(rendered, "a-100");
    }

    #[test]
    fn illegal_characters_reserved_names_and_length() {
        assert_eq!(sanitize_component("../evil"), ".._evil");
        assert_eq!(sanitize_component("a/b"), "a_b");
        assert_eq!(sanitize_component("CON"), "CON_");
        assert_eq!(sanitize_component("photo."), "photo");
        assert_eq!(sanitize_component("..."), "_");
        let long = format!("{}.png", "p".repeat(300));
        let limited = limit_bytes(long, 255);
        assert!(limited.len() <= 255);
        assert!(limited.ends_with(".png"));
    }

    #[test]
    fn string_input_replaces_the_base_when_rename_is_empty() {
        let mut name = sample_name();
        name.prefix.clear();
        name.suffix.clear();
        name.use_number = false;
        name.text_input = Some("from-meta".to_owned());
        let state = OutputState {
            name,
            format: Some(FormatState {
                format: OutputFormat::Png,
                quality: 80,
                lossless: false,
                background: Rgba::new(255, 255, 255, 255),
            }),
            ..OutputState::default()
        };
        assert_eq!(
            output_file_name(&state, "photo.png", "photo", "png", 0),
            "from-meta.png"
        );
    }
}
