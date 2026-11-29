//! Color and tone. Every operation takes an optional mask and blends by `mask/255`.
//!
//! Exposure is in stops of linear light. Grayscale luma is Rec. 709 in linear light.
//! Saturation 0 is that grayscale. Hue shifts of 0 and 360 are unchanged. Posterize
//! at 256 levels is unchanged. CMYK is not native and reports that ImageMagick is required.

use std::collections::BTreeMap;

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Mask, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    for kind in [
        Kind::Brightness,
        Kind::Exposure,
        Kind::Gamma,
        Kind::Levels,
        Kind::Curves,
        Kind::Hue,
        Kind::Saturation,
        Kind::Vibrance,
        Kind::Temperature,
        Kind::GrayLuma,
        Kind::GrayAvg,
        Kind::GrayWeights,
        Kind::Sepia,
        Kind::InvertAll,
        Kind::InvertColor,
        Kind::Threshold,
        Kind::Posterize,
        Kind::Solarize,
        Kind::Equalize,
        Kind::AutoContrast,
        Kind::AwbGray,
        Kind::AwbPoint,
        Kind::Colorize,
        Kind::Duotone,
        Kind::Mixer,
        Kind::Swap,
        Kind::Extract,
        Kind::Replace,
        Kind::Reduce,
        Kind::DitherFs,
        Kind::DitherOrdered,
        Kind::DitherBayer,
        Kind::Mode,
        Kind::Profile,
        Kind::Opacity,
    ] {
        ops.push(Box::new(ColorOp(kind)));
    }
}

struct ColorOp(Kind);

#[derive(Clone, Copy)]
enum Kind {
    Brightness,
    Exposure,
    Gamma,
    Levels,
    Curves,
    Hue,
    Saturation,
    Vibrance,
    Temperature,
    GrayLuma,
    GrayAvg,
    GrayWeights,
    Sepia,
    InvertAll,
    InvertColor,
    Threshold,
    Posterize,
    Solarize,
    Equalize,
    AutoContrast,
    AwbGray,
    AwbPoint,
    Colorize,
    Duotone,
    Mixer,
    Swap,
    Extract,
    Replace,
    Reduce,
    DitherFs,
    DitherOrdered,
    DitherBayer,
    Mode,
    Profile,
    Opacity,
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::ColorTone, Backend::Native)
        .family(family)
        .input(Slot::optional("mask", ValueKind::Mask))
}

impl Operation for ColorOp {
    fn spec(&self) -> OpSpec {
        match self.0 {
            Kind::Brightness => spec("brightness_contrast", "Brightness and contrast", "tone")
                .param(
                    Param::float("brightness")
                        .default_num(0.0)
                        .limit(-100.0, 100.0)
                        .label("Brightness"),
                )
                .param(
                    Param::float("contrast")
                        .default_num(0.0)
                        .limit(-100.0, 100.0)
                        .label("Contrast"),
                ),
            Kind::Exposure => spec("exposure", "Exposure", "tone").param(
                Param::float("stops")
                    .default_num(0.0)
                    .limit(-8.0, 8.0)
                    .label("Stops")
                    .help("One stop doubles linear light. 0 is unchanged."),
            ),
            Kind::Gamma => spec("gamma", "Gamma", "tone").param(
                Param::float("gamma")
                    .default_num(1.0)
                    .limit(0.01, 10.0)
                    .label("Gamma")
                    .help("1 is unchanged."),
            ),
            Kind::Levels => spec("levels", "Levels", "tone")
                .param(
                    Param::int("in_black")
                        .default_int(0)
                        .limit(0.0, 255.0)
                        .label("Input black"),
                )
                .param(
                    Param::int("in_white")
                        .default_int(255)
                        .limit(0.0, 255.0)
                        .label("Input white"),
                )
                .param(
                    Param::float("gamma")
                        .default_num(1.0)
                        .limit(0.01, 10.0)
                        .label("Gamma"),
                )
                .param(
                    Param::int("out_black")
                        .default_int(0)
                        .limit(0.0, 255.0)
                        .label("Output black"),
                )
                .param(
                    Param::int("out_white")
                        .default_int(255)
                        .limit(0.0, 255.0)
                        .label("Output white"),
                ),
            Kind::Curves => spec("curves", "Curves", "tone").param(
                Param::curve("curve")
                    .label("Curve")
                    .help("Piecewise linear and clamped. Monotone points stay monotone."),
            ),
            Kind::Hue => spec("hue", "Hue shift", "hue").param(
                Param::angle("degrees")
                    .default_num(0.0)
                    .label("Degrees")
                    .help("0 and 360 are unchanged."),
            ),
            Kind::Saturation => spec("saturation", "Saturation", "hue").param(
                Param::percent("amount")
                    .default_num(100.0)
                    .limit(0.0, 100.0)
                    .label("Amount")
                    .help("100 is unchanged. 0 is Rec. 709 grayscale."),
            ),
            Kind::Vibrance => spec("vibrance", "Vibrance", "hue").param(
                Param::float("amount")
                    .default_num(0.0)
                    .limit(-100.0, 100.0)
                    .label("Amount")
                    .help("0 is unchanged."),
            ),
            Kind::Temperature => spec("temperature", "Temperature and tint", "hue")
                .param(
                    Param::float("temperature")
                        .default_num(0.0)
                        .limit(-100.0, 100.0)
                        .label("Temperature"),
                )
                .param(
                    Param::float("tint")
                        .default_num(0.0)
                        .limit(-100.0, 100.0)
                        .label("Tint")
                        .help("0 and 0 are unchanged."),
                ),
            Kind::GrayLuma => spec("gray_luma", "Grayscale (luminance)", "grayscale"),
            Kind::GrayAvg => spec("gray_avg", "Grayscale (average)", "grayscale"),
            Kind::GrayWeights => spec("gray_weights", "Grayscale (weights)", "grayscale")
                .param(Param::float("red").default_num(0.2126).label("Red"))
                .param(Param::float("green").default_num(0.7152).label("Green"))
                .param(Param::float("blue").default_num(0.0722).label("Blue")),
            Kind::Sepia => spec("sepia", "Sepia", "sepia"),
            Kind::InvertAll => spec("invert_all", "Invert (all channels)", "invert"),
            Kind::InvertColor => spec("invert_color", "Invert (color only)", "invert"),
            Kind::Threshold => spec("threshold", "Threshold", "threshold").param(
                Param::int("level")
                    .default_int(128)
                    .limit(0.0, 255.0)
                    .label("Level"),
            ),
            Kind::Posterize => spec("posterize", "Posterize", "posterize").param(
                Param::int("levels")
                    .default_int(256)
                    .limit(2.0, 256.0)
                    .label("Levels")
                    .help("256 is unchanged."),
            ),
            Kind::Solarize => spec("solarize", "Solarize", "solarize").param(
                Param::int("threshold")
                    .default_int(256)
                    .limit(0.0, 256.0)
                    .label("Threshold")
                    .help("Channels above the threshold invert. 256 is unchanged."),
            ),
            Kind::Equalize => spec("equalize", "Equalize", "equalize"),
            Kind::AutoContrast => spec("auto_contrast", "Auto contrast", "equalize"),
            Kind::AwbGray => spec(
                "awb_gray_world",
                "Auto white balance (gray world)",
                "white_balance",
            ),
            Kind::AwbPoint => spec(
                "awb_point",
                "Auto white balance (white point)",
                "white_balance",
            )
            .input(Slot::required("color", crate::value::ValueKind::Color)),
            Kind::Colorize => spec("colorize", "Colorize", "colorize")
                .param(Param::color("color", [255, 0, 0, 255]).label("Color"))
                .param(
                    Param::percent("amount")
                        .default_num(0.0)
                        .label("Amount")
                        .help("0 is unchanged."),
                ),
            Kind::Duotone => spec("duotone", "Duotone", "colorize")
                .param(Param::color("shadow", [0, 0, 0, 255]).label("Shadow"))
                .param(Param::color("highlight", [255, 255, 255, 255]).label("Highlight"))
                .param(
                    Param::percent("amount")
                        .default_num(0.0)
                        .label("Amount")
                        .help("0 is unchanged."),
                ),
            Kind::Mixer => mixer_spec(),
            Kind::Swap => spec("swap_channels", "Swap channels", "channels").param(
                Param::choices("order", &["rgb", "bgr", "rbg", "grb", "gbr", "brg"], "rgb")
                    .label("Order"),
            ),
            Kind::Extract => spec("extract_channel", "Extract channel", "channels").param(
                Param::choices("channel", &["red", "green", "blue", "alpha"], "red")
                    .label("Channel"),
            ),
            Kind::Replace => spec("replace_color", "Replace color", "replace")
                .param(Param::color("from", [0, 0, 0, 255]).label("From"))
                .param(Param::color("to", [0, 0, 0, 255]).label("To"))
                .param(
                    Param::percent("tolerance")
                        .default_num(0.0)
                        .label("Tolerance")
                        .help("0 replaces exact RGB matches. Alpha is kept."),
                ),
            Kind::Reduce => spec("reduce_colors", "Reduce colors", "reduce").param(
                Param::int("count")
                    .default_int(256)
                    .limit(1.0, 256.0)
                    .label("Colors")
                    .help("At most this many colors."),
            ),
            Kind::DitherFs => dither_spec("dither_fs", "Dither (Floyd-Steinberg)"),
            Kind::DitherOrdered => dither_spec("dither_ordered", "Dither (ordered)"),
            Kind::DitherBayer => dither_spec("dither_bayer", "Dither (Bayer)"),
            Kind::Mode => spec("color_mode", "Color mode", "mode").param(
                Param::choices("mode", &["rgb", "gray", "cmyk"], "rgb")
                    .label("Mode")
                    .help("CMYK needs ImageMagick and is reported as unavailable."),
            ),
            Kind::Profile => spec("convert_profile", "Convert color profile", "profile").param(
                Param::choices("target", &["srgb", "display_p3"], "srgb")
                    .label("Target")
                    .help("display_p3 maps sRGB pixels forward. srgb maps Display P3 pixels back."),
            ),
            Kind::Opacity => spec("opacity", "Opacity", "opacity").param(
                Param::percent("amount")
                    .default_num(100.0)
                    .label("Amount")
                    .help("100 is unchanged."),
            ),
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        if matches!(self.0, Kind::Mode) && ctx.string("mode")? == "cmyk" {
            return Err(EngineError::new(
                ErrorCode::BackendMissing,
                "CMYK needs ImageMagick",
            ));
        }
        if matches!(self.0, Kind::AwbPoint)
            && !matches!(ctx.inputs.get("color"), Some(Value::Color(_)))
        {
            return Err(EngineError::new(
                ErrorCode::NoProducer,
                "white balance needs a color from a line above",
            ));
        }
        let mask = optional_mask(ctx)?;
        let width = ctx.image.width();
        let height = ctx.image.height();
        let source = ctx.image.to_rgba8_vec();
        let mut next = match self.0 {
            Kind::Equalize => equalize(&source),
            Kind::AutoContrast => stretch(&source),
            Kind::AwbGray => gray_world(&source),
            Kind::AwbPoint => white_point(&source, color_input(ctx)?),
            Kind::Reduce => reduce(&source, ctx.i64("count")?.max(1) as usize),
            Kind::DitherFs => dither(
                &source,
                width,
                ctx.i64("levels")?.max(2) as u32,
                Dither::Floyd,
            ),
            Kind::DitherOrdered => dither(
                &source,
                width,
                ctx.i64("levels")?.max(2) as u32,
                Dither::Ordered,
            ),
            Kind::DitherBayer => dither(
                &source,
                width,
                ctx.i64("levels")?.max(2) as u32,
                Dither::Bayer,
            ),
            _ => source.clone(),
        };
        if !matches!(
            self.0,
            Kind::Equalize
                | Kind::AutoContrast
                | Kind::AwbGray
                | Kind::AwbPoint
                | Kind::Reduce
                | Kind::DitherFs
                | Kind::DitherOrdered
                | Kind::DitherBayer
        ) {
            next = source
                .chunks_exact(4)
                .map(|pixel| map_pixel(self.0, ctx, [pixel[0], pixel[1], pixel[2], pixel[3]]))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect();
        }
        blend(&mut next, &source, mask);
        *ctx.image = Image::from_rgba8(width, height, next)?;
        Ok(())
    }
}

fn mixer_spec() -> OpSpec {
    let mut spec = spec("channel_mixer", "Channel mixer", "channels");
    for (key, value) in [
        ("rr", 1.0),
        ("rg", 0.0),
        ("rb", 0.0),
        ("gr", 0.0),
        ("gg", 1.0),
        ("gb", 0.0),
        ("br", 0.0),
        ("bg", 0.0),
        ("bb", 1.0),
    ] {
        spec = spec.param(Param::float(key).default_num(value).label(key));
    }
    spec
}

fn dither_spec(id: &'static str, name: &'static str) -> OpSpec {
    spec(id, name, "dither").param(
        Param::int("levels")
            .default_int(256)
            .limit(2.0, 256.0)
            .label("Levels")
            .help("256 is unchanged."),
    )
}

fn map_pixel(kind: Kind, ctx: &Ctx<'_>, pixel: [u8; 4]) -> Result<Vec<u8>> {
    let [r, g, b, a] = pixel;
    let out = match kind {
        Kind::Brightness => {
            let bright = ctx.f64("brightness")? / 100.0 * 255.0;
            let contrast = 1.0 + ctx.f64("contrast")? / 100.0;
            let apply = |channel: u8| {
                let shifted = f64::from(channel) + bright;
                ((shifted - 128.0) * contrast + 128.0)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            [apply(r), apply(g), apply(b), a]
        }
        Kind::Exposure => {
            let scale = ctx.f64("stops")?.exp2();
            [expose(r, scale), expose(g, scale), expose(b, scale), a]
        }
        Kind::Gamma => {
            let gamma = ctx.f64("gamma")?;
            [
                gamma_map(r, gamma),
                gamma_map(g, gamma),
                gamma_map(b, gamma),
                a,
            ]
        }
        Kind::Levels => levels(ctx, pixel)?,
        Kind::Curves => {
            let curve = curve_points(ctx);
            [
                curve_map(r, &curve),
                curve_map(g, &curve),
                curve_map(b, &curve),
                a,
            ]
        }
        Kind::Hue => {
            let degrees = ctx.f64("degrees")?;
            if degrees.rem_euclid(360.0) == 0.0 {
                pixel
            } else {
                let (h, s, v) = hsv(r, g, b);
                let rgb = hsv_to_rgb((h + degrees).rem_euclid(360.0), s, v);
                [rgb[0], rgb[1], rgb[2], a]
            }
        }
        Kind::Saturation => {
            let amount = ctx.f64("amount")? / 100.0;
            if (amount - 1.0).abs() < 1e-9 {
                pixel
            } else {
                let gray = luma_u8(r, g, b);
                let mix = |channel: u8| {
                    (f64::from(gray) + (f64::from(channel) - f64::from(gray)) * amount).round()
                        as u8
                };
                [mix(r), mix(g), mix(b), a]
            }
        }
        Kind::Vibrance => vibrance(pixel, ctx.f64("amount")?),
        Kind::Temperature => temperature(pixel, ctx.f64("temperature")?, ctx.f64("tint")?),
        Kind::GrayLuma => gray(pixel, 0.2126, 0.7152, 0.0722),
        Kind::GrayAvg => gray(pixel, 1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0),
        Kind::GrayWeights => gray(pixel, ctx.f64("red")?, ctx.f64("green")?, ctx.f64("blue")?),
        Kind::Sepia => sepia(pixel),
        Kind::InvertAll => [255 - r, 255 - g, 255 - b, 255 - a],
        Kind::InvertColor => [255 - r, 255 - g, 255 - b, a],
        Kind::Threshold => {
            let level = u8::try_from(ctx.i64("level")?.clamp(0, 255)).unwrap_or(128);
            let tone = if luma_u8(r, g, b) >= level { 255 } else { 0 };
            [tone, tone, tone, a]
        }
        Kind::Posterize => {
            let levels = ctx.i64("levels")?.clamp(2, 256) as u32;
            [poster(r, levels), poster(g, levels), poster(b, levels), a]
        }
        Kind::Solarize => {
            let threshold = ctx.i64("threshold")?.clamp(0, 256) as u16;
            let solar = |channel: u8| {
                if u16::from(channel) > threshold {
                    255 - channel
                } else {
                    channel
                }
            };
            [solar(r), solar(g), solar(b), a]
        }
        Kind::Colorize => {
            let color = ctx.color("color")?;
            let amount = ctx.f64("amount")? / 100.0;
            [
                lerp(r, color.r, amount),
                lerp(g, color.g, amount),
                lerp(b, color.b, amount),
                a,
            ]
        }
        Kind::Duotone => duotone(ctx, pixel)?,
        Kind::Mixer => mix_channels(ctx, pixel)?,
        Kind::Swap => swap(pixel, &ctx.string("order")?),
        Kind::Extract => extract(pixel, &ctx.string("channel")?),
        Kind::Replace => replace(ctx, pixel)?,
        Kind::Mode => {
            if ctx.string("mode")? == "gray" {
                gray(pixel, 0.2126, 0.7152, 0.0722)
            } else {
                pixel
            }
        }
        Kind::Profile => profile(pixel, ctx.string("target")? == "display_p3"),
        Kind::Opacity => {
            let amount = ctx.f64("amount")? / 100.0;
            [
                r,
                g,
                b,
                (f64::from(a) * amount).round().clamp(0.0, 255.0) as u8,
            ]
        }
        _ => pixel,
    };
    Ok(out.to_vec())
}

fn expose(channel: u8, scale: f64) -> u8 {
    from_linear(to_linear(channel) * scale)
}

fn gamma_map(channel: u8, gamma: f64) -> u8 {
    let value = f64::from(channel) / 255.0;
    (value.powf(1.0 / gamma) * 255.0).round().clamp(0.0, 255.0) as u8
}

fn levels(ctx: &Ctx<'_>, pixel: [u8; 4]) -> Result<[u8; 4]> {
    let in_black = ctx.f64("in_black")?;
    let in_white = ctx.f64("in_white")?.max(in_black + 1.0);
    let gamma = ctx.f64("gamma")?;
    let out_black = ctx.f64("out_black")?;
    let out_white = ctx.f64("out_white")?;
    let map = |channel: u8| {
        let mut t = ((f64::from(channel) - in_black) / (in_white - in_black)).clamp(0.0, 1.0);
        t = t.powf(1.0 / gamma);
        (out_black + t * (out_white - out_black))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Ok([map(pixel[0]), map(pixel[1]), map(pixel[2]), pixel[3]])
}

fn curve_points(ctx: &Ctx<'_>) -> Vec<(f64, f64)> {
    let Some(value) = ctx.params.get("curve") else {
        return vec![(0.0, 0.0), (1.0, 1.0)];
    };
    let serde_json::Value::Array(points) = value else {
        return vec![(0.0, 0.0), (1.0, 1.0)];
    };
    let mut parsed = Vec::new();
    for point in points {
        if let serde_json::Value::Array(pair) = point {
            if pair.len() == 2 {
                let x = pair[0].as_f64().unwrap_or(0.0);
                let y = pair[1].as_f64().unwrap_or(0.0);
                parsed.push((x, y.clamp(0.0, 1.0)));
            }
        }
    }
    if parsed.len() < 2 {
        vec![(0.0, 0.0), (1.0, 1.0)]
    } else {
        parsed
    }
}

fn curve_map(channel: u8, points: &[(f64, f64)]) -> u8 {
    let x = f64::from(channel) / 255.0;
    let y = if x <= points[0].0 {
        points[0].1
    } else if x >= points[points.len() - 1].0 {
        points[points.len() - 1].1
    } else {
        let index = points
            .windows(2)
            .position(|pair| x >= pair[0].0 && x <= pair[1].0)
            .unwrap_or(0);
        let (x0, y0) = points[index];
        let (x1, y1) = points[index + 1];
        let t = if (x1 - x0).abs() < 1e-9 {
            0.0
        } else {
            (x - x0) / (x1 - x0)
        };
        y0 + (y1 - y0) * t
    };
    (y.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn vibrance(pixel: [u8; 4], amount: f64) -> [u8; 4] {
    if amount.abs() < 1e-9 {
        return pixel;
    }
    let (h, s, v) = hsv(pixel[0], pixel[1], pixel[2]);
    let boost = amount / 100.0;
    let sat = if boost >= 0.0 {
        s + (1.0 - s) * boost
    } else {
        s * (1.0 + boost)
    };
    let rgb = hsv_to_rgb(h, sat.clamp(0.0, 1.0), v);
    [rgb[0], rgb[1], rgb[2], pixel[3]]
}

fn temperature(pixel: [u8; 4], temperature: f64, tint: f64) -> [u8; 4] {
    if temperature.abs() < 1e-9 && tint.abs() < 1e-9 {
        return pixel;
    }
    let warm = temperature / 100.0;
    let green = tint / 100.0;
    [
        from_linear((to_linear(pixel[0]) * (1.0 + 0.25 * warm)).clamp(0.0, 1.0)),
        from_linear((to_linear(pixel[1]) * (1.0 + 0.25 * green)).clamp(0.0, 1.0)),
        from_linear((to_linear(pixel[2]) * (1.0 - 0.25 * warm)).clamp(0.0, 1.0)),
        pixel[3],
    ]
}

fn gray(pixel: [u8; 4], red: f64, green: f64, blue: f64) -> [u8; 4] {
    let tone = from_linear(
        (to_linear(pixel[0]) * red + to_linear(pixel[1]) * green + to_linear(pixel[2]) * blue)
            .clamp(0.0, 1.0),
    );
    [tone, tone, tone, pixel[3]]
}

fn sepia(pixel: [u8; 4]) -> [u8; 4] {
    let (r, g, b) = (
        f64::from(pixel[0]),
        f64::from(pixel[1]),
        f64::from(pixel[2]),
    );
    let mix = |a: f64, c: f64, d: f64| (a * r + c * g + d * b).round().clamp(0.0, 255.0) as u8;
    [
        mix(0.393, 0.769, 0.189),
        mix(0.349, 0.686, 0.168),
        mix(0.272, 0.534, 0.131),
        pixel[3],
    ]
}

fn poster(channel: u8, levels: u32) -> u8 {
    if levels >= 256 {
        return channel;
    }
    let steps = f64::from(levels - 1);
    ((f64::from(channel) / 255.0 * steps).round() / steps * 255.0).round() as u8
}

fn duotone(ctx: &Ctx<'_>, pixel: [u8; 4]) -> Result<[u8; 4]> {
    let amount = ctx.f64("amount")? / 100.0;
    if amount < 1e-9 {
        return Ok(pixel);
    }
    let shadow = ctx.color("shadow")?;
    let highlight = ctx.color("highlight")?;
    let t = f64::from(luma_u8(pixel[0], pixel[1], pixel[2])) / 255.0;
    let tone = [
        lerp(shadow.r, highlight.r, t),
        lerp(shadow.g, highlight.g, t),
        lerp(shadow.b, highlight.b, t),
        pixel[3],
    ];
    Ok([
        lerp(pixel[0], tone[0], amount),
        lerp(pixel[1], tone[1], amount),
        lerp(pixel[2], tone[2], amount),
        pixel[3],
    ])
}

fn mix_channels(ctx: &Ctx<'_>, pixel: [u8; 4]) -> Result<[u8; 4]> {
    let weight = |key: &str| ctx.f64(key);
    let mix = |a: &str, b: &str, c: &str| -> Result<u8> {
        let value = f64::from(pixel[0]) * weight(a)?
            + f64::from(pixel[1]) * weight(b)?
            + f64::from(pixel[2]) * weight(c)?;
        Ok(value.round().clamp(0.0, 255.0) as u8)
    };
    Ok([
        mix("rr", "rg", "rb")?,
        mix("gr", "gg", "gb")?,
        mix("br", "bg", "bb")?,
        pixel[3],
    ])
}

fn swap(pixel: [u8; 4], order: &str) -> [u8; 4] {
    let [r, g, b, a] = pixel;
    let [r, g, b] = match order {
        "bgr" => [b, g, r],
        "rbg" => [r, b, g],
        "grb" => [g, r, b],
        "gbr" => [g, b, r],
        "brg" => [b, r, g],
        _ => [r, g, b],
    };
    [r, g, b, a]
}

fn extract(pixel: [u8; 4], channel: &str) -> [u8; 4] {
    let tone = match channel {
        "green" => pixel[1],
        "blue" => pixel[2],
        "alpha" => pixel[3],
        _ => pixel[0],
    };
    [tone, tone, tone, 255]
}

fn replace(ctx: &Ctx<'_>, pixel: [u8; 4]) -> Result<[u8; 4]> {
    let from = ctx.color("from")?;
    let to = ctx.color("to")?;
    let tolerance = ctx.f64("tolerance")?;
    let dr = f64::from(pixel[0].abs_diff(from.r));
    let dg = f64::from(pixel[1].abs_diff(from.g));
    let db = f64::from(pixel[2].abs_diff(from.b));
    let distance = (dr * dr + dg * dg + db * db).sqrt() / (255.0 * 3.0_f64.sqrt()) * 100.0;
    if distance <= tolerance {
        Ok([to.r, to.g, to.b, pixel[3]])
    } else {
        Ok(pixel)
    }
}

fn equalize(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for channel in 0..3 {
        let mut hist = [0u32; 256];
        for pixel in pixels.chunks_exact(4) {
            hist[pixel[channel] as usize] += 1;
        }
        let total = pixels.len() as u32 / 4;
        let mut cdf = [0u32; 256];
        let mut running = 0;
        for (value, count) in hist.iter().enumerate() {
            running += count;
            cdf[value] = running;
        }
        let min = cdf.iter().copied().find(|count| *count > 0).unwrap_or(0);
        for pixel in out.chunks_exact_mut(4) {
            let value = pixel[channel] as usize;
            let mapped = if total <= min {
                pixel[channel]
            } else {
                ((f64::from(cdf[value] - min) / f64::from(total - min)) * 255.0).round() as u8
            };
            pixel[channel] = mapped;
        }
    }
    out
}

fn stretch(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for channel in 0..3 {
        let mut low = 255u8;
        let mut high = 0u8;
        for pixel in pixels.chunks_exact(4) {
            low = low.min(pixel[channel]);
            high = high.max(pixel[channel]);
        }
        if high <= low {
            continue;
        }
        for pixel in out.chunks_exact_mut(4) {
            let t = f64::from(pixel[channel] - low) / f64::from(high - low);
            pixel[channel] = (t * 255.0).round() as u8;
        }
    }
    out
}

fn gray_world(pixels: &[u8]) -> Vec<u8> {
    let mut sum = [0.0; 3];
    let count = (pixels.len() / 4) as f64;
    for pixel in pixels.chunks_exact(4) {
        for channel in 0..3 {
            sum[channel] += to_linear(pixel[channel]);
        }
    }
    let mean = [sum[0] / count, sum[1] / count, sum[2] / count];
    let target = (mean[0] + mean[1] + mean[2]) / 3.0;
    let scale = mean.map(|value| if value < 1e-6 { 1.0 } else { target / value });
    pixels
        .chunks_exact(4)
        .flat_map(|pixel| {
            [
                from_linear((to_linear(pixel[0]) * scale[0]).clamp(0.0, 1.0)),
                from_linear((to_linear(pixel[1]) * scale[1]).clamp(0.0, 1.0)),
                from_linear((to_linear(pixel[2]) * scale[2]).clamp(0.0, 1.0)),
                pixel[3],
            ]
        })
        .collect()
}

fn white_point(pixels: &[u8], color: crate::value::Rgba) -> Vec<u8> {
    let scale = |channel: u8| {
        if channel == 0 {
            1.0
        } else {
            1.0 / to_linear(channel)
        }
    };
    let (sr, sg, sb) = (scale(color.r), scale(color.g), scale(color.b));
    pixels
        .chunks_exact(4)
        .flat_map(|pixel| {
            [
                from_linear((to_linear(pixel[0]) * sr).clamp(0.0, 1.0)),
                from_linear((to_linear(pixel[1]) * sg).clamp(0.0, 1.0)),
                from_linear((to_linear(pixel[2]) * sb).clamp(0.0, 1.0)),
                pixel[3],
            ]
        })
        .collect()
}

fn color_input(ctx: &Ctx<'_>) -> Result<crate::value::Rgba> {
    match ctx.inputs.get("color") {
        Some(Value::Color(color)) => Ok(*color),
        _ => Err(EngineError::new(
            ErrorCode::NoProducer,
            "white balance needs a color from a line above",
        )),
    }
}

fn reduce(pixels: &[u8], count: usize) -> Vec<u8> {
    let mut counts = BTreeMap::<[u8; 4], usize>::new();
    for pixel in pixels.chunks_exact(4) {
        *counts
            .entry([pixel[0], pixel[1], pixel[2], pixel[3]])
            .or_default() += 1;
    }
    if counts.len() <= count {
        return pixels.to_vec();
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let palette: Vec<[u8; 4]> = ranked
        .into_iter()
        .take(count)
        .map(|(color, _)| color)
        .collect();
    pixels
        .chunks_exact(4)
        .flat_map(|pixel| nearest(pixel, &palette))
        .collect()
}

fn nearest(pixel: &[u8], palette: &[[u8; 4]]) -> [u8; 4] {
    *palette
        .iter()
        .min_by_key(|color| {
            let dr = i32::from(pixel[0]) - i32::from(color[0]);
            let dg = i32::from(pixel[1]) - i32::from(color[1]);
            let db = i32::from(pixel[2]) - i32::from(color[2]);
            dr * dr + dg * dg + db * db
        })
        .unwrap_or(&[pixel[0], pixel[1], pixel[2], pixel[3]])
}

#[derive(Clone, Copy)]
enum Dither {
    Floyd,
    Ordered,
    Bayer,
}

#[allow(clippy::needless_range_loop)]
fn dither(pixels: &[u8], width: u32, levels: u32, kind: Dither) -> Vec<u8> {
    if levels >= 256 {
        return pixels.to_vec();
    }
    let height = pixels.len() as u32 / 4 / width;
    let mut work: Vec<[f64; 3]> = pixels
        .chunks_exact(4)
        .map(|pixel| {
            [
                f64::from(pixel[0]),
                f64::from(pixel[1]),
                f64::from(pixel[2]),
            ]
        })
        .collect();
    let step = 255.0 / f64::from(levels - 1);
    let quantize = |value: f64, extra: f64| {
        let snapped = ((value + extra) / step).round() * step;
        snapped.clamp(0.0, 255.0)
    };
    let bayer = [
        [0.0, 8.0, 2.0, 10.0],
        [12.0, 4.0, 14.0, 6.0],
        [3.0, 11.0, 1.0, 9.0],
        [15.0, 7.0, 13.0, 5.0],
    ];
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            for channel in 0..3 {
                let extra = match kind {
                    Dither::Floyd => 0.0,
                    Dither::Ordered | Dither::Bayer => {
                        (bayer[(y % 4) as usize][(x % 4) as usize] / 16.0 - 0.5) * step
                    }
                };
                let snapped = quantize(work[index][channel], extra);
                let error = work[index][channel] - snapped;
                work[index][channel] = snapped;
                if matches!(kind, Dither::Floyd) {
                    for (dx, dy, weight) in [(1, 0, 7.0), (-1, 1, 3.0), (0, 1, 5.0), (1, 1, 1.0)] {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && nx < width as i32 && ny < height as i32 {
                            work[(ny as u32 * width + nx as u32) as usize][channel] +=
                                error * weight / 16.0;
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(pixels.len());
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        out.extend([
            work[index][0].round() as u8,
            work[index][1].round() as u8,
            work[index][2].round() as u8,
            pixel[3],
        ]);
    }
    out
}

fn profile(pixel: [u8; 4], to_p3: bool) -> [u8; 4] {
    let forward = [
        [0.8224621, 0.1775380, 0.0],
        [0.0331942, 0.9668058, 0.0],
        [0.0170826, 0.0723974, 0.9105199],
    ];
    let back = invert3(forward);
    let matrix = if to_p3 { forward } else { back };
    let linear = [
        to_linear(pixel[0]),
        to_linear(pixel[1]),
        to_linear(pixel[2]),
    ];
    let mapped = [
        matrix[0][0] * linear[0] + matrix[0][1] * linear[1] + matrix[0][2] * linear[2],
        matrix[1][0] * linear[0] + matrix[1][1] * linear[1] + matrix[1][2] * linear[2],
        matrix[2][0] * linear[0] + matrix[2][1] * linear[1] + matrix[2][2] * linear[2],
    ];
    [
        from_linear(mapped[0].clamp(0.0, 1.0)),
        from_linear(mapped[1].clamp(0.0, 1.0)),
        from_linear(mapped[2].clamp(0.0, 1.0)),
        pixel[3],
    ]
}

fn invert3(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let inv = 1.0 / det;
    [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv,
        ],
    ]
}

fn optional_mask<'a>(ctx: &'a Ctx<'_>) -> Result<Option<&'a Mask>> {
    match ctx.inputs.get("mask") {
        Some(Value::Mask(mask)) => {
            if mask.is_stale(ctx.image.width(), ctx.image.height()) {
                Err(EngineError::new(
                    ErrorCode::MaskStale,
                    "the mask was built for a different image size",
                ))
            } else {
                Ok(Some(mask))
            }
        }
        Some(_) => Err(EngineError::new(
            ErrorCode::BindingBroken,
            "the mask input is not a mask",
        )),
        None => Ok(None),
    }
}

fn blend(next: &mut [u8], source: &[u8], mask: Option<&Mask>) {
    let Some(mask) = mask else {
        return;
    };
    for (index, pixel) in next.chunks_exact_mut(4).enumerate() {
        let t = f64::from(mask.data[index]) / 255.0;
        for channel in 0..4 {
            let from = f64::from(source[index * 4 + channel]);
            let to = f64::from(pixel[channel]);
            pixel[channel] = (from + (to - from) * t).round() as u8;
        }
    }
}

fn luma_u8(r: u8, g: u8, b: u8) -> u8 {
    from_linear(0.2126 * to_linear(r) + 0.7152 * to_linear(g) + 0.0722 * to_linear(b))
}

fn to_linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(channel: f64) -> u8 {
    let encoded = if channel <= 0.0031308 {
        12.92 * channel
    } else {
        1.055 * channel.clamp(0.0, 1.0).powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn lerp(from: u8, to: u8, t: f64) -> u8 {
    (f64::from(from) + (f64::from(to) - f64::from(from)) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn hsv(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if (max - r).abs() < 1e-9 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-9 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let sat = if max == 0.0 { 0.0 } else { delta / max };
    (hue, sat, max)
}

fn hsv_to_rgb(hue: f64, sat: f64, value: f64) -> [u8; 3] {
    let c = value * sat;
    let x = c * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = value - c;
    let (r, g, b) = match hue as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |channel: f64| ((channel + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [byte(r), byte(g), byte(b)]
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
    fn exposure_doubles_linear_light_and_identity_params_hold() {
        let image = Image::from_rgba8(1, 1, vec![188, 188, 188, 255]).unwrap();
        let exposed = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("stops", json!(1));
            stack.insert_below("exposure", params);
        })
        .unwrap();
        assert_eq!(exposed.pixel(0, 0), [255, 255, 255, 255]);

        let colored = Image::from_rgba8(1, 1, vec![200, 40, 80, 128]).unwrap();
        let same = run(colored.clone(), |stack| {
            let mut hue = Params::new();
            hue.insert("degrees", json!(360));
            stack.insert_below("hue", hue);
            stack.insert_below("posterize", Params::new());
        })
        .unwrap();
        assert_eq!(same.pixel(0, 0), colored.pixel(0, 0));

        let gray = run(colored.clone(), |stack| {
            let mut params = Params::new();
            params.insert("amount", json!(0));
            stack.insert_below("saturation", params);
        })
        .unwrap();
        let luma = run(colored, |stack| {
            stack.insert_below("gray_luma", Params::new());
        })
        .unwrap();
        assert_eq!(gray.pixel(0, 0), luma.pixel(0, 0));
        assert_eq!(gray.pixel(0, 0)[0], gray.pixel(0, 0)[1]);
    }

    #[test]
    fn invert_twice_is_identity_and_a_half_mask_blends_halfway() {
        let image = Image::from_rgba8(1, 1, vec![0, 0, 0, 200]).unwrap();
        let restored = run(image.clone(), |stack| {
            stack.insert_below("invert_color", Params::new());
            stack.insert_below("invert_color", Params::new());
        })
        .unwrap();
        assert_eq!(restored.pixel(0, 0), image.pixel(0, 0));

        let blended = run(image, |stack| {
            let mut rect = Params::new();
            rect.insert("rect", json!([0, 0, 1, 1]));
            stack.insert_below("rect", rect);
            stack.insert_below("select_rect", Params::new());
            let mut opacity = Params::new();
            opacity.insert("opacity", json!(128.0 / 255.0 * 100.0));
            stack.insert_below("sel_opacity", opacity);
            stack.insert_below("invert_color", Params::new());
        })
        .unwrap();
        assert_eq!(blended.pixel(0, 0), [128, 128, 128, 200]);
    }

    #[test]
    fn replace_reduce_and_cmyk_follow_their_rules() {
        let image =
            Image::from_rgba8(1, 3, vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255]).unwrap();
        let replaced = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("from", json!("#ff0000"));
            params.insert("to", json!("#0000ff"));
            params.insert("tolerance", json!(0));
            stack.insert_below("replace_color", params);
        })
        .unwrap();
        assert_eq!(replaced.pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(replaced.pixel(0, 1)[3], 128);

        let reduced = run(image, |stack| {
            let mut params = Params::new();
            params.insert("count", json!(2));
            stack.insert_below("reduce_colors", params);
        })
        .unwrap();
        let mut colors = BTreeMap::new();
        for y in 0..3 {
            *colors.entry(reduced.pixel(0, y)).or_insert(0) += 1;
        }
        assert!(colors.len() <= 2);

        let err = run(
            Image::from_rgba8(1, 1, vec![0, 0, 0, 255]).unwrap(),
            |stack| {
                let mut params = Params::new();
                params.insert("mode", json!("cmyk"));
                stack.insert_below("color_mode", params);
            },
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::BackendMissing);
    }
}
