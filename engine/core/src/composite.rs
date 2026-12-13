//! Compositing and annotation.
//!
//! Blend modes are the standard channel formulas, then applied by source alpha.
//! A missing watermark or blend file is `E_FILE_MISSING`. Opacity 0 leaves the
//! image unchanged. Text uses a bundled bitmap font with no network access, and
//! a system font file when one is installed. Missing glyphs are skipped and warned.

use std::path::{Path, PathBuf};

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::ops::{Anchor, anchor_param};
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(AddText));
    ops.push(Box::new(Watermark(false)));
    ops.push(Box::new(Watermark(true)));
    ops.push(Box::new(Border(false)));
    ops.push(Box::new(Border(true)));
    ops.push(Box::new(Background(false)));
    ops.push(Box::new(Background(true)));
    ops.push(Box::new(Frame));
    ops.push(Box::new(Gradient(false)));
    ops.push(Box::new(Gradient(true)));
    for mode in Blend::ALL {
        ops.push(Box::new(BlendOp(mode)));
    }
}

struct AddText;
struct Watermark(bool);
struct Border(bool);
struct Background(bool);
struct Frame;
struct Gradient(bool);
struct BlendOp(Blend);

#[derive(Clone, Copy)]
enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Add,
    Difference,
}

impl Blend {
    const ALL: [Self; 8] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::Add,
        Self::Difference,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Normal => "blend_normal",
            Self::Multiply => "blend_multiply",
            Self::Screen => "blend_screen",
            Self::Overlay => "blend_overlay",
            Self::Darken => "blend_darken",
            Self::Lighten => "blend_lighten",
            Self::Add => "blend_add",
            Self::Difference => "blend_difference",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Normal => "Blend (normal)",
            Self::Multiply => "Blend (multiply)",
            Self::Screen => "Blend (screen)",
            Self::Overlay => "Blend (overlay)",
            Self::Darken => "Blend (darken)",
            Self::Lighten => "Blend (lighten)",
            Self::Add => "Blend (add)",
            Self::Difference => "Blend (difference)",
        }
    }
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Compositing, Backend::Native).family(family)
}

impl Operation for AddText {
    fn spec(&self) -> OpSpec {
        spec("add_text", "Add text", "text")
            .input(Slot::optional("text", ValueKind::String))
            .param(Param::text("text", "").label("Text"))
            .param(Param::font("font").pixels().label("Font"))
            .param(Param::color("color", [255, 255, 255, 255]).label("Color"))
            .param(anchor_param())
            .param(
                Param::int("dx")
                    .pixels()
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .label("Offset X"),
            )
            .param(
                Param::int("dy")
                    .pixels()
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .label("Offset Y"),
            )
            .param(
                Param::int("outline")
                    .pixels()
                    .default_int(0)
                    .limit(0.0, 64.0)
                    .label("Outline"),
            )
            .param(Param::color("outline_color", [0, 0, 0, 255]).label("Outline color"))
            .param(
                Param::int("shadow_dx")
                    .pixels()
                    .default_int(0)
                    .label("Shadow X"),
            )
            .param(
                Param::int("shadow_dy")
                    .pixels()
                    .default_int(0)
                    .label("Shadow Y"),
            )
            .param(Param::color("shadow_color", [0, 0, 0, 128]).label("Shadow color"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let text = match ctx.inputs.get("text") {
            Some(Value::String(text)) => text.clone(),
            _ => ctx.string("text")?,
        };
        if text.is_empty() {
            return Ok(());
        }
        let (family, size) = font_choice(ctx);
        let color = ctx.color("color")?;
        let anchor = Anchor::parse(&ctx.string("anchor")?)?;
        let dx = ctx.i64("dx")? as i32;
        let dy = ctx.i64("dy")? as i32;
        let outline = ctx.i64("outline")?.max(0) as i32;
        let outline_color = ctx.color("outline_color")?;
        let shadow = (ctx.i64("shadow_dx")? as i32, ctx.i64("shadow_dy")? as i32);
        let shadow_color = ctx.color("shadow_color")?;
        let mut pixels = ctx.image.to_rgba8_vec();
        let width = ctx.image.width();
        let height = ctx.image.height();
        let rtl = text.chars().any(is_rtl);
        let chars: Vec<char> = if rtl {
            text.chars().rev().collect()
        } else {
            text.chars().collect()
        };
        if let Some(path) = find_font(&family) {
            draw_font_file(
                &path,
                &chars,
                size as f32,
                &mut pixels,
                width,
                height,
                anchor,
                dx,
                dy,
                color,
                outline,
                outline_color,
                shadow,
                shadow_color,
                ctx,
            )?;
        } else {
            if family != "bundled" && family != "sans-serif" {
                ctx.warn(format!(
                    "font '{family}' was not found; using the bundled font"
                ));
            }
            draw_bundled(
                &chars,
                size,
                &mut pixels,
                width,
                height,
                anchor,
                dx,
                dy,
                color,
                outline,
                outline_color,
                shadow,
                shadow_color,
                ctx,
            );
        }
        *ctx.image = Image::from_rgba8(width, height, pixels)?;
        Ok(())
    }
}

fn font_choice(ctx: &Ctx<'_>) -> (String, f64) {
    match ctx.params.get("font") {
        Some(serde_json::Value::Object(map)) => {
            let family = map
                .get("family")
                .and_then(|value| value.as_str())
                .unwrap_or("sans-serif")
                .to_owned();
            let size = map
                .get("size")
                .and_then(|value| value.as_f64())
                .unwrap_or(32.0);
            (family, size)
        }
        _ => ("bundled".to_owned(), 32.0),
    }
}

fn find_font(family: &str) -> Option<PathBuf> {
    if family.eq_ignore_ascii_case("bundled") {
        return None;
    }
    let file = if family.eq_ignore_ascii_case("sans-serif")
        || family.eq_ignore_ascii_case("arial")
        || family.eq_ignore_ascii_case("helvetica")
    {
        "Arial.ttf"
    } else {
        return None;
    };
    let windows_fonts = std::env::var_os("WINDIR")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("Fonts");
    [
        "/System/Library/Fonts/Supplemental",
        "/Library/Fonts",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/truetype/liberation",
    ]
    .into_iter()
    .map(PathBuf::from)
    .chain(std::iter::once(windows_fonts))
    .map(|dir| dir.join(file))
    .find(|path| path.is_file())
    .or_else(|| {
        [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_font_file(
    path: &Path,
    chars: &[char],
    size: f32,
    pixels: &mut [u8],
    width: u32,
    height: u32,
    anchor: Anchor,
    dx: i32,
    dy: i32,
    color: Rgba,
    outline: i32,
    outline_color: Rgba,
    shadow: (i32, i32),
    shadow_color: Rgba,
    ctx: &mut Ctx<'_>,
) -> Result<()> {
    let bytes = std::fs::read(path).map_err(|_| {
        EngineError::new(
            ErrorCode::FileMissing,
            format!("font file \"{}\" does not exist", path.display()),
        )
    })?;
    let font =
        fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).map_err(|err| {
            EngineError::new(ErrorCode::Decode, format!("could not read the font: {err}"))
        })?;
    let mut glyphs = Vec::new();
    let mut pen = 0i32;
    let mut warned = false;
    for ch in chars {
        if *ch == '\n' {
            continue;
        }
        let (metrics, bitmap) = font.rasterize(*ch, size.max(1.0));
        if metrics.width == 0 && !ch.is_whitespace() {
            if !warned {
                ctx.warn(format!("the font has no glyph for '{ch}'"));
                warned = true;
            }
            pen += metrics.advance_width.round() as i32;
            continue;
        }
        glyphs.push((
            pen + metrics.xmin,
            metrics.ymin,
            metrics.width,
            metrics.height,
            bitmap,
        ));
        pen += metrics.advance_width.round() as i32;
    }
    let (origin_x, origin_y) = anchor_box(
        anchor,
        width,
        height,
        pen.max(1) as u32,
        size.max(1.0) as u32,
        dx,
        dy,
    );
    for (gx, gy, gw, gh, bitmap) in &glyphs {
        let base_x = origin_x + *gx;
        let base_y = origin_y + size as i32 - *gy - *gh as i32;
        stamp_mask(
            pixels,
            width,
            height,
            bitmap,
            *gw,
            base_x + shadow.0,
            base_y + shadow.1,
            shadow_color,
        );
        if outline > 0 {
            for oy in -outline..=outline {
                for ox in -outline..=outline {
                    if ox == 0 && oy == 0 {
                        continue;
                    }
                    stamp_mask(
                        pixels,
                        width,
                        height,
                        bitmap,
                        *gw,
                        base_x + ox,
                        base_y + oy,
                        outline_color,
                    );
                }
            }
        }
        stamp_mask(pixels, width, height, bitmap, *gw, base_x, base_y, color);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_bundled(
    chars: &[char],
    size: f64,
    pixels: &mut [u8],
    width: u32,
    height: u32,
    anchor: Anchor,
    dx: i32,
    dy: i32,
    color: Rgba,
    outline: i32,
    outline_color: Rgba,
    shadow: (i32, i32),
    shadow_color: Rgba,
    ctx: &mut Ctx<'_>,
) {
    let scale = (size / 7.0).max(1.0).round() as i32;
    let advance = 6 * scale;
    let mut warned = false;
    let mut masks = Vec::new();
    for (index, ch) in chars.iter().enumerate() {
        let Some(rows) = bundled_glyph(*ch) else {
            if !ch.is_whitespace() && !warned {
                ctx.warn(format!("the bundled font has no glyph for '{ch}'"));
                warned = true;
            }
            continue;
        };
        masks.push((index as i32 * advance, rows));
    }
    let text_w = (chars.len() as i32 * advance).max(1) as u32;
    let text_h = (7 * scale).max(1) as u32;
    let (origin_x, origin_y) = anchor_box(anchor, width, height, text_w, text_h, dx, dy);
    for (gx, rows) in masks {
        let mut bitmap = Vec::new();
        for row in rows {
            for _sy in 0..scale {
                for bit in (0..5).rev() {
                    let on = (row >> bit) & 1 == 1;
                    for _sx in 0..scale {
                        bitmap.push(if on { 255 } else { 0 });
                    }
                }
            }
        }
        let glyph_w = 5 * scale as usize;
        let mut stamp = |ox: i32, oy: i32, ink: Rgba| {
            stamp_mask(
                pixels,
                width,
                height,
                &bitmap,
                glyph_w,
                origin_x + gx + ox,
                origin_y + oy,
                ink,
            );
        };
        stamp(shadow.0, shadow.1, shadow_color);
        if outline > 0 {
            for oy in -outline..=outline {
                for ox in -outline..=outline {
                    if ox != 0 || oy != 0 {
                        stamp(ox, oy, outline_color);
                    }
                }
            }
        }
        stamp(0, 0, color);
    }
}

fn bundled_glyph(ch: char) -> Option<[u8; 7]> {
    let ch = if ch.is_ascii_lowercase() {
        ch.to_ascii_uppercase()
    } else {
        ch
    };
    Some(match ch {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
fn stamp_mask(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    bitmap: &[u8],
    glyph_w: usize,
    origin_x: i32,
    origin_y: i32,
    color: Rgba,
) {
    if glyph_w == 0 {
        return;
    }
    for (index, coverage) in bitmap.iter().enumerate() {
        if *coverage == 0 {
            continue;
        }
        let x = origin_x + (index % glyph_w) as i32;
        let y = origin_y + (index / glyph_w) as i32;
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
            continue;
        }
        let at = ((y as u32 * width + x as u32) * 4) as usize;
        let ink = [
            color.r,
            color.g,
            color.b,
            ((*coverage as u16 * u16::from(color.a)) / 255) as u8,
        ];
        let over = over(
            [ink[0], ink[1], ink[2], ink[3]],
            [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]],
        );
        pixels[at..at + 4].copy_from_slice(&over);
    }
}

fn anchor_box(
    anchor: Anchor,
    width: u32,
    height: u32,
    box_w: u32,
    box_h: u32,
    dx: i32,
    dy: i32,
) -> (i32, i32) {
    let (cx, cy) = anchor.pixel(width, height);
    let (ax, ay) = anchor.pixel(box_w.max(1), box_h.max(1));
    ((cx - ax) as i32 + dx, (cy - ay) as i32 + dy)
}

fn is_rtl(ch: char) -> bool {
    ('\u{0590}'..='\u{08FF}').contains(&ch)
}

impl Operation for Watermark {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("watermark_tiled", "Watermark (tiled)")
        } else {
            ("watermark_image", "Watermark (image)")
        };
        spec(id, name, "watermark")
            .param(Param::path("file", "").label("File"))
            .param(
                Param::percent("opacity")
                    .default_num(100.0)
                    .label("Opacity")
                    .help("0 is unchanged. 100 is a plain overlay."),
            )
            .param(Param::percent("scale").default_num(100.0).label("Scale"))
            .param(anchor_param())
            .param(
                Param::int("margin")
                    .pixels()
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .label("Margin"),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let opacity = ctx.f64("opacity")? / 100.0;
        if opacity <= 0.0 {
            return Ok(());
        }
        let layer = load_layer(&ctx.string("file")?, ctx)?;
        let scale = (ctx.f64("scale")? / 100.0).max(0.01);
        let layer_w = (f64::from(layer.width()) * scale).round().max(1.0) as u32;
        let layer_h = (f64::from(layer.height()) * scale).round().max(1.0) as u32;
        let scaled = scale_nearest(
            &layer.to_rgba8_vec(),
            layer.width(),
            layer.height(),
            layer_w,
            layer_h,
        );
        let margin = ctx.i64("margin")?.max(0) as i32;
        let anchor = Anchor::parse(&ctx.string("anchor")?)?;
        let mut pixels = ctx.image.to_rgba8_vec();
        let width = ctx.image.width();
        let height = ctx.image.height();
        if self.0 {
            let mut y = 0i32;
            while y < height as i32 {
                let mut x = 0i32;
                while x < width as i32 {
                    paint(
                        &mut pixels,
                        width,
                        height,
                        &scaled,
                        layer_w,
                        layer_h,
                        x,
                        y,
                        opacity,
                        Blend::Normal,
                    );
                    x += layer_w as i32;
                }
                y += layer_h as i32;
            }
        } else {
            let (mut x, mut y) = anchor_box(anchor, width, height, layer_w, layer_h, 0, 0);
            let shift = match anchor {
                Anchor::TopRight | Anchor::Right | Anchor::BottomRight => -margin,
                _ => margin,
            };
            x += shift;
            y += if matches!(
                anchor,
                Anchor::BottomLeft | Anchor::Bottom | Anchor::BottomRight
            ) {
                -margin
            } else {
                margin
            };
            paint(
                &mut pixels,
                width,
                height,
                &scaled,
                layer_w,
                layer_h,
                x,
                y,
                opacity,
                Blend::Normal,
            );
        }
        *ctx.image = Image::from_rgba8(width, height, pixels)?;
        Ok(())
    }
}

pub(crate) fn load_layer(path: &str, ctx: &Ctx<'_>) -> Result<Image> {
    if path.is_empty() || !Path::new(path).is_file() {
        return Err(EngineError::new(
            ErrorCode::FileMissing,
            format!("file \"{path}\" does not exist"),
        ));
    }
    crate::io::decode(Path::new(path), ctx.settings).map(|(image, _)| image)
}

impl Operation for Border {
    fn spec(&self) -> OpSpec {
        let (id, name, help) = if self.0 {
            (
                "border_pct",
                "Border (percent)",
                "Width is a percent of the shorter side, on every edge.",
            )
        } else {
            (
                "border_px",
                "Border (pixels)",
                "The same width is added on every edge.",
            )
        };
        spec(id, name, "border")
            .geometry()
            .param(if self.0 {
                Param::percent("width")
                    .default_num(0.0)
                    .label("Width")
                    .help(help)
            } else {
                Param::int("width")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Width")
                    .help(help)
            })
            .param(Param::color("color", [0, 0, 0, 255]).label("Color"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = ctx.image.width();
        let height = ctx.image.height();
        let pad = if self.0 {
            (ctx.f64("width")? / 100.0 * f64::from(width.min(height)))
                .round()
                .max(0.0) as u32
        } else {
            ctx.i64("width")?.max(0) as u32
        };
        if pad == 0 {
            return Ok(());
        }
        let color = ctx.color("color")?;
        let out_w = width.saturating_add(pad.saturating_mul(2));
        let out_h = height.saturating_add(pad.saturating_mul(2));
        guard(out_w, out_h, ctx)?;
        *ctx.image = ctx.image.place(
            out_w,
            out_h,
            i64::from(pad),
            i64::from(pad),
            [color.r, color.g, color.b, color.a],
        )?;
        Ok(())
    }
}

impl Operation for Background {
    fn spec(&self) -> OpSpec {
        if self.0 {
            spec("bg_gradient", "Background (gradient)", "background")
                .param(Param::color("from", [255, 255, 255, 255]).label("From"))
                .param(Param::color("to", [0, 0, 0, 255]).label("To"))
                .param(Param::angle("angle").default_num(0.0).label("Angle"))
        } else {
            spec("bg_solid", "Background (solid)", "background")
                .param(Param::color("color", [255, 255, 255, 255]).label("Color"))
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let gradient = self.0;
        let solid = if gradient {
            Rgba::new(0, 0, 0, 255)
        } else {
            ctx.color("color")?
        };
        let from = if gradient { ctx.color("from")? } else { solid };
        let to = if gradient { ctx.color("to")? } else { solid };
        let angle = if gradient {
            ctx.f64("angle")?.to_radians()
        } else {
            0.0
        };
        let width = ctx.image.width();
        let mut pixels = ctx.image.to_rgba8_vec();
        for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let x = index as u32 % width;
            let y = index as u32 / width;
            let back = if gradient {
                gradient_color(from, to, x, y, width, ctx.image.height(), angle, false)
            } else {
                solid
            };
            let over = over(
                [pixel[0], pixel[1], pixel[2], pixel[3]],
                [back.r, back.g, back.b, 255],
            );
            pixel.copy_from_slice(&over);
        }
        *ctx.image = Image::from_rgba8(width, ctx.image.height(), pixels)?;
        Ok(())
    }
}

impl Operation for Frame {
    fn spec(&self) -> OpSpec {
        spec("frame", "Frame", "frame")
            .geometry()
            .param(
                Param::int("width")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Width")
                    .help("0 keeps the current size."),
            )
            .param(
                Param::int("height")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Height"),
            )
            .param(Param::color("color", [255, 255, 255, 255]).label("Color"))
            .param(anchor_param())
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mut width = ctx.i64("width")?.max(0) as u32;
        let mut height = ctx.i64("height")?.max(0) as u32;
        if width == 0 {
            width = ctx.image.width();
        }
        if height == 0 {
            height = ctx.image.height();
        }
        guard(width, height, ctx)?;
        let anchor = Anchor::parse(&ctx.string("anchor")?)?;
        let (ax, ay) = anchor.pixel(ctx.image.width(), ctx.image.height());
        let (cx, cy) = anchor.pixel(width, height);
        let color = ctx.color("color")?;
        *ctx.image = ctx.image.place(
            width,
            height,
            cx - ax,
            cy - ay,
            [color.r, color.g, color.b, color.a],
        )?;
        Ok(())
    }
}

impl Operation for Gradient {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("grad_radial", "Gradient overlay (radial)")
        } else {
            ("grad_linear", "Gradient overlay (linear)")
        };
        spec(id, name, "gradient")
            .param(Param::color("from", [0, 0, 0, 255]).label("From"))
            .param(Param::color("to", [255, 255, 255, 255]).label("To"))
            .param(
                Param::percent("opacity")
                    .default_num(0.0)
                    .label("Opacity")
                    .help("0 is unchanged."),
            )
            .param(
                Param::choices(
                    "mode",
                    &[
                        "normal",
                        "multiply",
                        "screen",
                        "overlay",
                        "darken",
                        "lighten",
                        "add",
                        "difference",
                    ],
                    "normal",
                )
                .label("Mode"),
            )
            .param(Param::angle("angle").default_num(0.0).label("Angle"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let opacity = ctx.f64("opacity")? / 100.0;
        if opacity <= 0.0 {
            return Ok(());
        }
        let from = ctx.color("from")?;
        let to = ctx.color("to")?;
        let mode = blend_named(&ctx.string("mode")?);
        let angle = ctx.f64("angle")?.to_radians();
        let width = ctx.image.width();
        let height = ctx.image.height();
        let mut pixels = ctx.image.to_rgba8_vec();
        for y in 0..height {
            for x in 0..width {
                let color = gradient_color(from, to, x, y, width, height, angle, self.0);
                let index = ((y * width + x) * 4) as usize;
                let src = [color.r, color.g, color.b, (opacity * 255.0).round() as u8];
                let dst = [
                    pixels[index],
                    pixels[index + 1],
                    pixels[index + 2],
                    pixels[index + 3],
                ];
                pixels[index..index + 4].copy_from_slice(&blend_pixel(mode, src, dst));
            }
        }
        *ctx.image = Image::from_rgba8(width, height, pixels)?;
        Ok(())
    }
}

impl Operation for BlendOp {
    fn spec(&self) -> OpSpec {
        spec(self.0.id(), self.0.name(), "blend").param(Param::path("file", "").label("File"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let layer = load_layer(&ctx.string("file")?, ctx)?;
        let scaled = scale_nearest(
            &layer.to_rgba8_vec(),
            layer.width(),
            layer.height(),
            ctx.image.width(),
            ctx.image.height(),
        );
        let mut pixels = ctx.image.to_rgba8_vec();
        paint(
            &mut pixels,
            ctx.image.width(),
            ctx.image.height(),
            &scaled,
            ctx.image.width(),
            ctx.image.height(),
            0,
            0,
            1.0,
            self.0,
        );
        *ctx.image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), pixels)?;
        Ok(())
    }
}

fn blend_named(name: &str) -> Blend {
    match name {
        "multiply" => Blend::Multiply,
        "screen" => Blend::Screen,
        "overlay" => Blend::Overlay,
        "darken" => Blend::Darken,
        "lighten" => Blend::Lighten,
        "add" => Blend::Add,
        "difference" => Blend::Difference,
        _ => Blend::Normal,
    }
}

/// Channel blend in 0..=255. `src` is the incoming color and `dst` is the base.
fn blend_channel(mode: Blend, src: u8, dst: u8) -> u8 {
    let s = f64::from(src) / 255.0;
    let d = f64::from(dst) / 255.0;
    let mixed = match mode {
        Blend::Multiply => s * d,
        Blend::Screen => 1.0 - (1.0 - s) * (1.0 - d),
        Blend::Overlay => {
            if d < 0.5 {
                2.0 * s * d
            } else {
                1.0 - 2.0 * (1.0 - s) * (1.0 - d)
            }
        }
        Blend::Darken => s.min(d),
        Blend::Lighten => s.max(d),
        Blend::Add => (s + d).min(1.0),
        Blend::Difference => (s - d).abs(),
        Blend::Normal => s,
    };
    (mixed * 255.0).round().clamp(0.0, 255.0) as u8
}

fn blend_pixel(mode: Blend, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    if matches!(mode, Blend::Normal) {
        return over(src, dst);
    }
    let mixed = [
        blend_channel(mode, src[0], dst[0]),
        blend_channel(mode, src[1], dst[1]),
        blend_channel(mode, src[2], dst[2]),
        src[3],
    ];
    over(mixed, dst)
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

#[allow(clippy::too_many_arguments)]
fn paint(
    dst: &mut [u8],
    width: u32,
    height: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    origin_x: i32,
    origin_y: i32,
    opacity: f64,
    mode: Blend,
) {
    for y in 0..src_h {
        for x in 0..src_w {
            let dx = origin_x + x as i32;
            let dy = origin_y + y as i32;
            if dx < 0 || dy < 0 || dx >= width as i32 || dy >= height as i32 {
                continue;
            }
            let from = ((y * src_w + x) * 4) as usize;
            let mut pixel = [src[from], src[from + 1], src[from + 2], src[from + 3]];
            pixel[3] = (f64::from(pixel[3]) * opacity).round() as u8;
            let to = ((dy as u32 * width + dx as u32) * 4) as usize;
            let mixed = blend_pixel(
                mode,
                pixel,
                [dst[to], dst[to + 1], dst[to + 2], dst[to + 3]],
            );
            dst[to..to + 4].copy_from_slice(&mixed);
        }
    }
}

fn scale_nearest(pixels: &[u8], width: u32, height: u32, out_w: u32, out_h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((out_w * out_h * 4) as usize);
    for y in 0..out_h {
        for x in 0..out_w {
            let sx = (f64::from(x) * f64::from(width) / f64::from(out_w)).floor() as u32;
            let sy = (f64::from(y) * f64::from(height) / f64::from(out_h)).floor() as u32;
            let index = ((sy.min(height - 1) * width + sx.min(width - 1)) * 4) as usize;
            out.extend_from_slice(&pixels[index..index + 4]);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn gradient_color(
    from: Rgba,
    to: Rgba,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    angle: f64,
    radial: bool,
) -> Rgba {
    let t = if radial {
        let dx = f64::from(x) - f64::from(width) / 2.0;
        let dy = f64::from(y) - f64::from(height) / 2.0;
        let max = (f64::from(width).hypot(f64::from(height)) / 2.0).max(1.0);
        (dx.hypot(dy) / max).clamp(0.0, 1.0)
    } else {
        let along = f64::from(x) * angle.cos() + f64::from(y) * angle.sin();
        let span = f64::from(width.saturating_sub(1)).max(1.0);
        (along / span).clamp(0.0, 1.0)
    };
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    Rgba::new(mix(from.r, to.r), mix(from.g, to.g), mix(from.b, to.b), 255)
}

fn guard(width: u32, height: u32, ctx: &Ctx<'_>) -> Result<()> {
    if u64::from(width) * u64::from(height) > ctx.settings.max_pixels {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            "the result exceeds the pixel cap",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::builtin_registry;
    use crate::params::Params;
    use crate::pipeline::{SourceInfo, execute};
    use crate::registry::Backends;
    use crate::settings::Settings;
    use crate::stack::Stack;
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

    fn run(image: Image, build: impl FnOnce(&mut Stack)) -> Result<Image> {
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
        .map(|result| result.image)
    }

    #[test]
    fn blend_modes_match_the_reference_table() {
        assert_eq!(blend_channel(Blend::Multiply, 255, 128), 128);
        assert_eq!(blend_channel(Blend::Screen, 0, 128), 128);
        assert_eq!(blend_channel(Blend::Overlay, 255, 64), 128);
        assert_eq!(blend_channel(Blend::Darken, 10, 20), 10);
        assert_eq!(blend_channel(Blend::Lighten, 10, 20), 20);
        assert_eq!(blend_channel(Blend::Add, 200, 100), 255);
        assert_eq!(blend_channel(Blend::Difference, 10, 40), 30);
        assert_eq!(blend_channel(Blend::Normal, 20, 40), 20);
    }

    #[test]
    fn a_missing_watermark_is_rejected_and_zero_opacity_is_unchanged() {
        let image = Image::from_rgba8(2, 2, [1, 2, 3, 255].repeat(4)).unwrap();
        let mut stack = Stack::new();
        let mut params = Params::new();
        params.insert("file", json!("/no/such/watermark.png"));
        stack.insert_below("watermark_image", params);
        assert!(
            stack
                .alerts(&builtin_registry(), &Backends::native_only())
                .iter()
                .any(|alert| alert.code == ErrorCode::FileMissing)
        );
        let same = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("file", json!("/no/such/watermark.png"));
            params.insert("opacity", json!(0));
            stack.insert_below("watermark_image", params);
        })
        .unwrap();
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());

        let layer = Image::from_rgba8(1, 1, vec![0, 255, 0, 255]).unwrap();
        let bytes = crate::io::encode(
            &layer,
            &crate::output::FormatState {
                format: crate::output::OutputFormat::Png,
                quality: 80,
                lossless: true,
                background: Rgba::new(0, 0, 0, 255),
            },
        )
        .unwrap();
        let path = std::env::temp_dir().join("bedabelizer-watermark-test.png");
        std::fs::write(&path, bytes).unwrap();
        let file = path.to_string_lossy().to_string();
        let unchanged = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("file", json!(file.clone()));
            params.insert("opacity", json!(0));
            stack.insert_below("watermark_image", params);
        })
        .unwrap();
        assert_eq!(unchanged.to_rgba8_vec(), image.to_rgba8_vec());
        let painted = run(image, |stack| {
            let mut params = Params::new();
            params.insert("file", json!(file));
            params.insert("opacity", json!(100));
            stack.insert_below("watermark_image", params);
        })
        .unwrap();
        assert!(
            painted
                .to_rgba8_vec()
                .chunks_exact(4)
                .any(|pixel| pixel[1] == 255)
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn background_fills_only_transparent_pixels_and_border_grows() {
        let image = Image::from_rgba8(2, 1, vec![255, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        let backed = run(image, |stack| {
            let mut params = Params::new();
            params.insert("color", json!("#0000ffff"));
            stack.insert_below("bg_solid", params);
        })
        .unwrap();
        assert_eq!(backed.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(backed.pixel(1, 0), [0, 0, 255, 255]);

        let framed = run(
            Image::from_rgba8(1, 1, vec![1, 2, 3, 255]).unwrap(),
            |stack| {
                let mut params = Params::new();
                params.insert("width", json!(2));
                params.insert("color", json!("#ffffffff"));
                stack.insert_below("border_px", params);
            },
        )
        .unwrap();
        assert_eq!((framed.width(), framed.height()), (5, 5));
        assert_eq!(framed.pixel(2, 2), [1, 2, 3, 255]);
        assert_eq!(framed.pixel(0, 0), [255, 255, 255, 255]);
    }

    #[test]
    fn text_draws_without_a_missing_glyph_box() {
        let image = Image::from_rgba8(64, 64, vec![0; 64 * 64 * 4]).unwrap();
        let drawn = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("text", json!("A"));
            params.insert(
                "font",
                json!({"family": "bundled", "size": 14.0, "weight": 400}),
            );
            params.insert("anchor", json!("top_left"));
            stack.insert_below("add_text", params);
        })
        .unwrap();
        assert!(
            drawn
                .to_rgba8_vec()
                .chunks_exact(4)
                .any(|pixel| pixel[0] == 255)
        );

        let untouched = run(image, |stack| {
            let mut params = Params::new();
            params.insert("text", json!("א"));
            params.insert(
                "font",
                json!({"family": "bundled", "size": 14.0, "weight": 400}),
            );
            stack.insert_below("add_text", params);
        })
        .unwrap();
        assert!(untouched.to_rgba8_vec().iter().all(|value| *value == 0));
    }

    #[cfg(windows)]
    #[test]
    fn windows_system_font_draws_the_default_font_text() {
        let image = Image::from_rgba8(160, 64, vec![0; 160 * 64 * 4]).unwrap();
        let drawn = run(image, |stack| {
            let mut params = Params::new();
            params.insert("text", json!("Hello"));
            params.insert(
                "font",
                json!({"family": "sans-serif", "size": 32.0, "weight": 400}),
            );
            params.insert("anchor", json!("top_left"));
            stack.insert_below("add_text", params);
        })
        .unwrap();
        assert!(find_font("sans-serif").is_some());
        assert!(drawn.to_rgba8_vec().iter().any(|value| *value != 0));
    }
}
