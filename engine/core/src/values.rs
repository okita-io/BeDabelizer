//! Value producers other than the text constant.
//!
//! Colors sampled from a box are averaged in linear light and converted back
//! to sRGB. Alpha is the plain mean. A missing metadata field yields an empty
//! string and a warning, not an alert.

use std::collections::BTreeMap;

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Mask, Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(ColorAt(false)));
    ops.push(Box::new(ColorAt(true)));
    ops.push(Box::new(ColorPreset));
    ops.push(Box::new(ColorBox(false)));
    ops.push(Box::new(ColorBox(true)));
    ops.push(Box::new(PaletteColor(PalettePick::Dominant)));
    ops.push(Box::new(PaletteColor(PalettePick::Nth)));
    ops.push(Box::new(PaletteColor(PalettePick::Darkest)));
    ops.push(Box::new(PaletteColor(PalettePick::Lightest)));
    ops.push(Box::new(PaletteExtract));
    ops.push(Box::new(RectContent));
    ops.push(Box::new(RectMask));
    ops.push(Box::new(Number));
    ops.push(Box::new(ImageNumber(ImageMeasure::Width)));
    ops.push(Box::new(ImageNumber(ImageMeasure::Height)));
    ops.push(Box::new(ImageNumber(ImageMeasure::Aspect)));
    ops.push(Box::new(ImageNumber(ImageMeasure::Megapixels)));
    ops.push(Box::new(Brightness));
    ops.push(Box::new(FileName(true)));
    ops.push(Box::new(FileName(false)));
    ops.push(Box::new(MetaField));
    ops.push(Box::new(DateTaken));
}

struct ColorAt(bool);
struct ColorPreset;
struct ColorBox(bool);
struct PaletteColor(PalettePick);
struct PaletteExtract;
struct RectContent;
struct RectMask;
struct Number;
struct ImageNumber(ImageMeasure);
struct Brightness;
struct FileName(bool);
struct MetaField;
struct DateTaken;

#[derive(Clone, Copy)]
enum PalettePick {
    Dominant,
    Nth,
    Darkest,
    Lightest,
}

#[derive(Clone, Copy)]
enum ImageMeasure {
    Width,
    Height,
    Aspect,
    Megapixels,
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Values, Backend::Native).family(family)
}

fn color_out(spec: OpSpec) -> OpSpec {
    spec.output(Slot::required("color", ValueKind::Color))
}

impl Operation for ColorAt {
    fn spec(&self) -> OpSpec {
        if self.0 {
            color_out(spec(
                "color_at_input",
                "Color from coordinate (point)",
                "color_at",
            ))
            .input(Slot::required("point", ValueKind::Point))
        } else {
            color_out(spec("color_at_point", "Color from coordinate", "color_at")).param(
                Param::point("point", [0.0, 0.0])
                    .pixels()
                    .label("Point")
                    .help("Sampled pixel. Coordinates outside the image are clamped."),
            )
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (x, y) = if self.0 {
            match ctx.inputs.get("point") {
                Some(Value::Point { x, y }) => (*x, *y),
                Some(_) => {
                    return Err(EngineError::new(
                        ErrorCode::BindingBroken,
                        "color sample needs a point",
                    ));
                }
                None => {
                    return Err(EngineError::new(
                        ErrorCode::NoProducer,
                        "color sample needs a point from a line above",
                    ));
                }
            }
        } else {
            let pair = ctx.numbers("point", 2)?;
            (pair[0], pair[1])
        };
        let px = x
            .round()
            .clamp(0.0, f64::from(ctx.image.width().saturating_sub(1))) as u32;
        let py = y
            .round()
            .clamp(0.0, f64::from(ctx.image.height().saturating_sub(1))) as u32;
        ctx.produce("color", Value::Color(rgba(ctx.image.pixel(px, py))));
        Ok(())
    }
}

impl Operation for ColorPreset {
    fn spec(&self) -> OpSpec {
        color_out(spec("color_preset", "Color preset", "color_preset"))
            .param(Param::text("color", "white").label("Color").help(
            "A named swatch (white, black, red, green, blue, gray, transparent) or a hex color.",
        ))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.produce("color", Value::Color(preset(&ctx.string("color")?)?));
        Ok(())
    }
}

fn preset(text: &str) -> Result<Rgba> {
    match text.trim().to_ascii_lowercase().as_str() {
        "white" => Ok(Rgba::new(255, 255, 255, 255)),
        "black" => Ok(Rgba::new(0, 0, 0, 255)),
        "red" => Ok(Rgba::new(255, 0, 0, 255)),
        "green" => Ok(Rgba::new(0, 128, 0, 255)),
        "blue" => Ok(Rgba::new(0, 0, 255, 255)),
        "gray" | "grey" => Ok(Rgba::new(128, 128, 128, 255)),
        "transparent" => Ok(Rgba::new(0, 0, 0, 0)),
        _ => Rgba::parse_hex(text).map_err(|_| {
            EngineError::new(ErrorCode::ParamInvalid, format!("'{text}' is not a color"))
        }),
    }
}

impl Operation for ColorBox {
    fn spec(&self) -> OpSpec {
        if self.0 {
            color_out(spec(
                "color_box_avg_input",
                "Color from box average (rect)",
                "color_box",
            ))
            .input(Slot::required("rect", ValueKind::Rect))
        } else {
            color_out(spec("color_box_avg_rect", "Color from box average", "color_box")).param(
                Param::rect("rect", [0.0, 0.0, 1.0, 1.0]).pixels()
                    .label("Box")
                    .help("Averaged in linear light, then converted back to sRGB. The box is clamped to the image."),
            )
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (x, y, width, height) = if self.0 {
            match ctx.inputs.get("rect") {
                Some(Value::Rect {
                    x,
                    y,
                    width,
                    height,
                }) => (*x, *y, *width, *height),
                Some(_) => {
                    return Err(EngineError::new(
                        ErrorCode::BindingBroken,
                        "box average needs a rect",
                    ));
                }
                None => {
                    return Err(EngineError::new(
                        ErrorCode::NoProducer,
                        "box average needs a rect from a line above",
                    ));
                }
            }
        } else {
            let rect = ctx.numbers("rect", 4)?;
            (rect[0], rect[1], rect[2], rect[3])
        };
        ctx.produce(
            "color",
            Value::Color(box_average(ctx.image, x, y, width, height)),
        );
        Ok(())
    }
}

fn box_average(image: &Image, x: f64, y: f64, width: f64, height: f64) -> Rgba {
    let (x, y, width, height) = clamp_box(image, x, y, width, height);
    let pixels = image.to_rgba8_vec();
    let mut sum = [0.0; 3];
    let mut alpha = 0.0;
    let stride = image.width();
    for row in y..y + height {
        for col in x..x + width {
            let index = ((row * stride + col) * 4) as usize;
            for channel in 0..3 {
                sum[channel] += to_linear(f64::from(pixels[index + channel]) / 255.0);
            }
            alpha += f64::from(pixels[index + 3]);
        }
    }
    let count = f64::from(width) * f64::from(height);
    Rgba::new(
        from_linear(sum[0] / count),
        from_linear(sum[1] / count),
        from_linear(sum[2] / count),
        (alpha / count).round().clamp(0.0, 255.0) as u8,
    )
}

fn clamp_box(image: &Image, x: f64, y: f64, width: f64, height: f64) -> (u32, u32, u32, u32) {
    let max_x = i64::from(image.width());
    let max_y = i64::from(image.height());
    let x0 = (x.round() as i64).clamp(0, max_x - 1);
    let y0 = (y.round() as i64).clamp(0, max_y - 1);
    let x1 = ((x + width).round() as i64).clamp(x0 + 1, max_x);
    let y1 = ((y + height).round() as i64).clamp(y0 + 1, max_y);
    (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
}

fn to_linear(channel: f64) -> f64 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(channel: f64) -> u8 {
    let encoded = if channel <= 0.0031308 {
        12.92 * channel
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn luma(color: Rgba) -> f64 {
    0.2126 * to_linear(f64::from(color.r) / 255.0)
        + 0.7152 * to_linear(f64::from(color.g) / 255.0)
        + 0.0722 * to_linear(f64::from(color.b) / 255.0)
}

impl Operation for PaletteColor {
    fn spec(&self) -> OpSpec {
        let (id, name) = match self.0 {
            PalettePick::Dominant => ("color_palette_dominant", "Color from palette (dominant)"),
            PalettePick::Nth => ("color_palette_nth", "Color from palette (nth)"),
            PalettePick::Darkest => ("color_palette_darkest", "Color from palette (darkest)"),
            PalettePick::Lightest => ("color_palette_lightest", "Color from palette (lightest)"),
        };
        let mut spec = color_out(spec(id, name, "color_palette"));
        if matches!(self.0, PalettePick::Nth) {
            spec = spec.param(
                Param::int("index")
                    .default_int(1)
                    .limit(1.0, 10_000.0)
                    .label("Index")
                    .help("1 is the most common color."),
            );
        }
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let colors = histogram(ctx.image);
        let picked = match self.0 {
            PalettePick::Dominant => colors[0].0,
            PalettePick::Nth => {
                let index = usize::try_from(ctx.i64("index")?.max(1) - 1).unwrap_or(0);
                colors[index.min(colors.len() - 1)].0
            }
            PalettePick::Darkest => colors
                .iter()
                .min_by(|a, b| {
                    luma(a.0)
                        .total_cmp(&luma(b.0))
                        .then(a.0.key().cmp(&b.0.key()))
                })
                .map(|(color, _)| *color)
                .unwrap_or(colors[0].0),
            PalettePick::Lightest => colors
                .iter()
                .max_by(|a, b| {
                    luma(a.0)
                        .total_cmp(&luma(b.0))
                        .then(b.0.key().cmp(&a.0.key()))
                })
                .map(|(color, _)| *color)
                .unwrap_or(colors[0].0),
        };
        ctx.produce("color", Value::Color(picked));
        Ok(())
    }
}

impl Operation for PaletteExtract {
    fn spec(&self) -> OpSpec {
        spec("palette_extract", "Colors from palette", "palette")
            .output(Slot::required("colors", ValueKind::ColorList))
            .param(
                Param::int("count")
                    .default_int(5)
                    .limit(1.0, 256.0)
                    .label("Colors")
                    .help("Most common colors, or fewer when the image has fewer."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let count = usize::try_from(ctx.i64("count")?.max(1)).unwrap_or(1);
        let colors = histogram(ctx.image)
            .into_iter()
            .take(count)
            .map(|(color, _)| color)
            .collect();
        ctx.produce("colors", Value::ColorList(colors));
        Ok(())
    }
}

fn histogram(image: &Image) -> Vec<(Rgba, usize)> {
    let mut counts = BTreeMap::<[u8; 4], usize>::new();
    for pixel in image.to_rgba8_vec().chunks_exact(4) {
        *counts
            .entry([pixel[0], pixel[1], pixel[2], pixel[3]])
            .or_default() += 1;
    }
    let mut colors: Vec<(Rgba, usize)> = counts
        .into_iter()
        .map(|(pixel, count)| (Rgba::new(pixel[0], pixel[1], pixel[2], pixel[3]), count))
        .collect();
    colors.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.key().cmp(&b.0.key())));
    colors
}

trait ColorKey {
    fn key(self) -> [u8; 4];
}

impl ColorKey for Rgba {
    fn key(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

impl Operation for RectContent {
    fn spec(&self) -> OpSpec {
        spec("rect_content", "Rect from content bounds", "rect")
            .output(Slot::required("rect", ValueKind::Rect))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (x, y, width, height) = content_bounds(ctx.image);
        ctx.produce(
            "rect",
            Value::Rect {
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
            },
        );
        Ok(())
    }
}

fn content_bounds(image: &Image) -> (u32, u32, u32, u32) {
    let pixels = image.to_rgba8_vec();
    let width = image.width();
    let height = image.height();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let index = ((y * width + x) * 4) as usize;
        [
            pixels[index],
            pixels[index + 1],
            pixels[index + 2],
            pixels[index + 3],
        ]
    };
    let margin = at(0, 0);
    let content = |pixel: [u8; 4]| pixel[3] > 0 && pixel != margin;
    let mut top = 0;
    let mut bottom = height;
    let mut left = 0;
    let mut right = width;
    while top + 1 < bottom && (left..right).all(|x| !content(at(x, top))) {
        top += 1;
    }
    while bottom > top + 1 && (left..right).all(|x| !content(at(x, bottom - 1))) {
        bottom -= 1;
    }
    while left + 1 < right && (top..bottom).all(|y| !content(at(left, y))) {
        left += 1;
    }
    while right > left + 1 && (top..bottom).all(|y| !content(at(right - 1, y))) {
        right -= 1;
    }
    (left, top, right - left, bottom - top)
}

impl Operation for RectMask {
    fn spec(&self) -> OpSpec {
        spec("rect_mask", "Rect from mask bounds", "rect")
            .input(Slot::required("mask", ValueKind::Mask))
            .output(Slot::required("rect", ValueKind::Rect))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = match ctx.inputs.get("mask") {
            Some(Value::Mask(mask)) => mask,
            Some(_) => {
                return Err(EngineError::new(
                    ErrorCode::BindingBroken,
                    "mask bounds need a mask",
                ));
            }
            None => {
                return Err(EngineError::new(
                    ErrorCode::NoProducer,
                    "mask bounds need a mask from a line above",
                ));
            }
        };
        if mask.is_stale(ctx.image.width(), ctx.image.height()) {
            return Err(EngineError::new(
                ErrorCode::MaskStale,
                "the mask was built for a different image size",
            ));
        }
        let rect = mask_bounds(mask);
        if rect.2 == 0.0 {
            ctx.warn("the mask is empty");
        }
        ctx.produce(
            "rect",
            Value::Rect {
                x: rect.0,
                y: rect.1,
                width: rect.2,
                height: rect.3,
            },
        );
        Ok(())
    }
}

fn mask_bounds(mask: &Mask) -> (f64, f64, f64, f64) {
    let mut left = mask.width;
    let mut top = mask.height;
    let mut right = 0;
    let mut bottom = 0;
    for (index, value) in mask.data.iter().enumerate() {
        if *value == 0 {
            continue;
        }
        let x = index as u32 % mask.width;
        let y = index as u32 / mask.width;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    if right <= left || bottom <= top {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (
        f64::from(left),
        f64::from(top),
        f64::from(right - left),
        f64::from(bottom - top),
    )
}

impl Operation for Number {
    fn spec(&self) -> OpSpec {
        spec("number", "Number", "number")
            .output(Slot::required("number", ValueKind::Number))
            .param(Param::float("value").default_num(0.0).label("Value"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.produce("number", Value::Number(ctx.f64("value")?));
        Ok(())
    }
}

impl Operation for ImageNumber {
    fn spec(&self) -> OpSpec {
        let (id, name) = match self.0 {
            ImageMeasure::Width => ("image_width", "Image width"),
            ImageMeasure::Height => ("image_height", "Image height"),
            ImageMeasure::Aspect => ("image_aspect", "Image aspect ratio"),
            ImageMeasure::Megapixels => ("image_mp", "Image megapixels"),
        };
        spec(id, name, "image_size").output(Slot::required("number", ValueKind::Number))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = f64::from(ctx.image.width());
        let height = f64::from(ctx.image.height());
        let number = match self.0 {
            ImageMeasure::Width => width,
            ImageMeasure::Height => height,
            ImageMeasure::Aspect => width / height,
            ImageMeasure::Megapixels => width * height / 1_000_000.0,
        };
        ctx.produce("number", Value::Number(number));
        Ok(())
    }
}

impl Operation for Brightness {
    fn spec(&self) -> OpSpec {
        spec("avg_brightness", "Average brightness", "image_size")
            .output(Slot::required("number", ValueKind::Number))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let pixels = ctx.image.to_rgba8_vec();
        let mut sum = 0.0;
        let mut count = 0.0;
        for pixel in pixels.chunks_exact(4) {
            sum += luma(Rgba::new(pixel[0], pixel[1], pixel[2], pixel[3]));
            count += 1.0;
        }
        ctx.produce("number", Value::Number(sum / count));
        Ok(())
    }
}

impl Operation for FileName {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("name_with_ext", "Original filename")
        } else {
            ("name_no_ext", "Original filename (no extension)")
        };
        spec(id, name, "filename").output(Slot::required("text", ValueKind::String))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let text = if self.0 {
            ctx.source.file_name.clone()
        } else {
            ctx.source.stem.clone()
        };
        ctx.produce("text", Value::String(text));
        Ok(())
    }
}

impl Operation for MetaField {
    fn spec(&self) -> OpSpec {
        spec("meta_field", "Read metadata", "metadata")
            .output(Slot::required("text", ValueKind::String))
            .param(
                Param::text("field", "ImageDescription")
                    .label("Field")
                    .help("An EXIF tag name. A missing field is an empty string and a warning."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let field = ctx.string("field")?;
        let text = ctx
            .image
            .metadata
            .exif
            .as_deref()
            .and_then(|exif| crate::exif::text(exif, &field))
            .unwrap_or_default();
        if text.is_empty() {
            ctx.warn(format!("metadata field '{field}' is missing"));
        }
        ctx.produce("text", Value::String(text));
        Ok(())
    }
}

impl Operation for DateTaken {
    fn spec(&self) -> OpSpec {
        spec("date_taken", "Date taken", "metadata")
            .output(Slot::required("text", ValueKind::String))
            .param(
                Param::text("pattern", "%Y-%m-%d")
                    .label("Pattern")
                    .help("A strftime pattern. A missing date is an empty string and a warning."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let pattern = ctx.string("pattern")?;
        let Some(raw) = ctx.image.metadata.exif.as_deref().and_then(|exif| {
            crate::exif::text(exif, "DateTimeOriginal")
                .or_else(|| crate::exif::text(exif, "DateTime"))
        }) else {
            ctx.warn("the image has no date taken");
            ctx.produce("text", Value::String(String::new()));
            return Ok(());
        };
        ctx.produce("text", Value::String(format_date(&raw, &pattern)));
        Ok(())
    }
}

fn rgba(pixel: [u8; 4]) -> Rgba {
    Rgba::new(pixel[0], pixel[1], pixel[2], pixel[3])
}

/// Apply a small strftime subset to an EXIF `YYYY:MM:DD HH:MM:SS` stamp.
pub(crate) fn format_date(raw: &str, pattern: &str) -> String {
    let bytes = raw.as_bytes();
    if bytes.len() < 19 {
        return raw.to_owned();
    }
    let field = |start: usize, end: usize| raw.get(start..end).unwrap_or("");
    let parts = [
        ("%Y", field(0, 4)),
        ("%m", field(5, 7)),
        ("%d", field(8, 10)),
        ("%H", field(11, 13)),
        ("%M", field(14, 16)),
        ("%S", field(17, 19)),
        ("%y", field(2, 4)),
        ("%%", "%"),
    ];
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '%' && index + 1 < chars.len() {
            let token = format!("%{}", chars[index + 1]);
            if let Some((_, value)) = parts.iter().find(|(key, _)| *key == token) {
                out.push_str(value);
                index += 2;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::CancelToken;
    use crate::ops::builtin_registry;
    use crate::output::OutputState;
    use crate::params::Params;
    use crate::pipeline::{Produced, RunState, SourceInfo, run_lines};
    use crate::registry::Backends;
    use crate::settings::Settings;
    use crate::stack::Stack;
    use serde_json::json;
    use std::path::PathBuf;

    fn source() -> SourceInfo {
        SourceInfo {
            path: PathBuf::from("photo.png"),
            file_name: "photo.png".to_owned(),
            stem: "photo".to_owned(),
            format_name: "png".to_owned(),
            relative_dir: PathBuf::new(),
            index: 0,
        }
    }

    fn capture(image: Image, build: impl FnOnce(&mut Stack)) -> (Produced, OutputState) {
        let mut stack = Stack::new();
        build(&mut stack);
        let registry = builtin_registry();
        let mut image = image;
        let mut produced = Produced::new();
        let mut output = OutputState::default();
        let mut saves = Vec::new();
        run_lines(
            &stack,
            &registry,
            &stack
                .alerts(&registry, &Backends::native_only())
                .into_iter()
                .map(|alert| alert.line_id)
                .collect(),
            &mut RunState {
                image: &mut image,
                produced: &mut produced,
                output: &mut output,
                saves: &mut saves,
                layers: crate::layers::LayerState::default(),
            },
            &source(),
            &Settings::default(),
            &mut Vec::new().into_iter(),
            false,
            0..stack.lines().len(),
            1.0,
            &CancelToken::new(),
            &mut |_, _, _, _| {},
        )
        .unwrap();
        (produced, output)
    }

    fn first_color(produced: &Produced) -> Rgba {
        produced
            .values()
            .find_map(|slots| match slots.get("color") {
                Some(Value::Color(color)) => Some(*color),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_half_black_half_white_box_averages_to_srgb_188() {
        assert_eq!(from_linear(0.5), 188);
        let image = Image::from_rgba8(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        let (produced, _) = capture(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("rect", json!([0, 0, 2, 1]));
            stack.insert_below("color_box_avg_rect", params);
        });
        assert_eq!(first_color(&produced), Rgba::new(188, 188, 188, 255));

        let (uniform, _) = capture(image, |stack| {
            let mut params = Params::new();
            params.insert("rect", json!([0, 0, 1, 1]));
            stack.insert_below("color_box_avg_rect", params);
        });
        assert_eq!(first_color(&uniform), Rgba::new(0, 0, 0, 255));
    }

    #[test]
    fn dominant_color_is_the_70_percent_color_and_extract_stops_at_the_image() {
        let mut pixels = [255, 0, 0, 255].repeat(7);
        pixels.extend([0, 0, 255, 255].repeat(3));
        let image = Image::from_rgba8(10, 1, pixels).unwrap();
        let (produced, _) = capture(image.clone(), |stack| {
            stack.insert_below("color_palette_dominant", Params::new());
            let mut params = Params::new();
            params.insert("count", json!(5));
            stack.insert_below("palette_extract", params);
        });
        assert_eq!(first_color(&produced), Rgba::new(255, 0, 0, 255));
        let list = produced
            .values()
            .find_map(|slots| match slots.get("colors") {
                Some(Value::ColorList(colors)) => Some(colors.clone()),
                _ => None,
            });
        assert_eq!(list.unwrap().len(), 2);
    }

    #[test]
    fn a_point_outside_the_image_is_clamped_and_a_missing_point_alerts() {
        let image = Image::from_rgba8(2, 1, vec![1, 0, 0, 255, 2, 0, 0, 255]).unwrap();
        let (produced, _) = capture(image, |stack| {
            let mut params = Params::new();
            params.insert("point", json!([9, 9]));
            stack.insert_below("color_at_point", params);
        });
        assert_eq!(first_color(&produced), Rgba::new(2, 0, 0, 255));

        let registry = builtin_registry();
        let mut stack = Stack::new();
        stack.insert_below("color_at_input", Params::new());
        assert!(
            stack
                .alerts(&registry, &Backends::native_only())
                .iter()
                .any(|alert| alert.code == ErrorCode::NoProducer)
        );
    }

    #[test]
    fn presets_sizes_and_missing_metadata() {
        let image = Image::from_rgba8(2, 1, vec![255, 255, 255, 255, 0, 0, 0, 255]).unwrap();
        let err = preset("nope").unwrap_err();
        assert_eq!(err.code, ErrorCode::ParamInvalid);
        assert_eq!(preset("#00ff00").unwrap(), Rgba::new(0, 255, 0, 255));

        let (produced, output) = capture(image, |stack| {
            let mut params = Params::new();
            params.insert("value", json!(3.5));
            stack.insert_below("number", params);
            stack.insert_below("image_width", Params::new());
            stack.insert_below("name_no_ext", Params::new());
            stack.insert_below("meta_field", Params::new());
            stack.insert_below("date_taken", Params::new());
        });
        let numbers: Vec<f64> = produced
            .values()
            .filter_map(|slots| match slots.get("number") {
                Some(Value::Number(number)) => Some(*number),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, vec![3.5, 2.0]);
        let texts: Vec<&str> = produced
            .values()
            .filter_map(|slots| match slots.get("text") {
                Some(Value::String(text)) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["photo", "", ""]);
        assert!(output.warnings.len() >= 2);
        assert_eq!(
            format_date("2020:01:02 03:04:05", "%Y-%m-%d %H:%M"),
            "2020-01-02 03:04"
        );
    }
}
