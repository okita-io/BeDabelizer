//! Restore / upscale (AI): Real-CUGAN, Real-ESRGAN, SwinIR and Swin2SR through ONNX Runtime.
//!
//! One operation, several downloadable models (see `components`). The picture is cut into
//! tiles (`tiles`), each tile goes through the model on the shared runner (`ml`), and the
//! results are joined at 2x or 4x. Without the runtime and at least one restoration model
//! the operation is hidden and a stack that uses it shows an alert, as for Select subject.
//!
//! shortcut: 8-bit in and out. Real-CUGAN returns 8-bit and the others are clamped to it.
//! Upgrade when a 16-bit workflow asks.

use image::imageops::FilterType;
use ort::value::Tensor;

use crate::components::{self, Id};
use crate::error::{EngineError, ErrorCode, Result};
use crate::image::{AlphaMode, Image};
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec};
use crate::tiles::{self, Plan};

/// What the engine needs to know to run one model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Desc {
    pub id: Id,
    /// The value of the `model` setting that names this family.
    pub family: &'static str,
    pub name: &'static str,
    pub scale: u32,
    /// Context pixels around a tile's core. Real-CUGAN's own tiler pads 18; Real-ESRGAN's
    /// README uses 16.
    pub overlap: u32,
    /// Preferred tile side for `auto`, in input pixels, context included.
    pub tile: u32,
    /// Tiles are padded to a multiple of this.
    pub multiple: u32,
    /// The graph has a scalar `alpha` input (Real-CUGAN's enhancement strength).
    pub strength_input: bool,
    /// The graph returns 8-bit values, not floats in 0 to 1.
    pub output_u8: bool,
    /// A model `auto` must not pick: one the user chooses by name (licence terms, or a
    /// slow transformer).
    pub restricted: bool,
}

pub(crate) const MODELS: [Desc; 5] = [
    Desc {
        id: Id::RealEsrganX4,
        family: "realesrgan",
        name: "Real-ESRGAN x4plus",
        scale: 4,
        overlap: 16,
        tile: 256,
        multiple: 1,
        strength_input: false,
        output_u8: false,
        restricted: false,
    },
    Desc {
        id: Id::RealCugan2x,
        family: "realcugan",
        name: "Real-CUGAN 2x",
        scale: 2,
        overlap: 18,
        tile: 512,
        multiple: 1,
        strength_input: true,
        output_u8: true,
        restricted: false,
    },
    Desc {
        id: Id::RealCugan4x,
        family: "realcugan",
        name: "Real-CUGAN 4x",
        scale: 4,
        overlap: 18,
        tile: 384,
        multiple: 1,
        strength_input: true,
        output_u8: true,
        restricted: false,
    },
    // The two transformers: window 8, so tiles are padded to a multiple of 8; both take and
    // return floats in 0 to 1. 192 input pixels per tile is the measured default (see
    // docs/restoration-plan.md, "SwinIR and Swin2SR measurements").
    Desc {
        id: Id::SwinIrRealX4,
        family: "swinir",
        name: "SwinIR real-world x4",
        scale: 4,
        overlap: 16,
        tile: 192,
        multiple: 8,
        strength_input: false,
        output_u8: false,
        restricted: true,
    },
    Desc {
        id: Id::Swin2SrRealX4,
        family: "swin2sr",
        name: "Swin2SR real-world x4",
        scale: 4,
        overlap: 16,
        tile: 192,
        multiple: 8,
        strength_input: false,
        output_u8: false,
        restricted: true,
    },
];

/// The models the operation offers: Real-CUGAN only when `components::SHOW_REALCUGAN`.
fn offered() -> Vec<Desc> {
    MODELS.into_iter().filter(|m| m.id.listed()).collect()
}

const FAMILIES: [(&str, &str); 4] = [
    ("realesrgan", "Real-ESRGAN"),
    ("realcugan", "Real-CUGAN"),
    ("swinir", "SwinIR"),
    ("swin2sr", "Swin2SR"),
];

/// The runtime and at least one restoration model are installed.
#[must_use]
pub fn ready() -> bool {
    components::installed(Id::OnnxRuntime).is_some()
        && offered()
            .iter()
            .any(|model| components::installed(model.id).is_some())
}

/// Why `choice` at `scale` cannot run, or the model it runs on. `have` says which
/// components are installed. `auto` takes the first unrestricted model in `models`
/// order that does the scale and is installed.
pub(crate) fn choose<'a>(
    models: &'a [Desc],
    choice: &str,
    scale: u32,
    have: &dyn Fn(Id) -> bool,
) -> std::result::Result<&'a Desc, (ErrorCode, String)> {
    let missing = |text: String| (ErrorCode::BackendMissing, text);
    if choice == "auto" {
        let mut does_scale = models.iter().filter(|m| !m.restricted && m.scale == scale);
        return does_scale
            .clone()
            .find(|m| have(m.id))
            .ok_or_else(|| {
                if does_scale.next().is_some() {
                    missing(format!(
                        "no image-restoration model that does {scale}x is downloaded (Settings, Components)"
                    ))
                } else {
                    (ErrorCode::ParamInvalid, format!("no restoration model does {scale}x"))
                }
            });
    }
    let family: Vec<&Desc> = models.iter().filter(|m| m.family == choice).collect();
    let name = FAMILIES
        .iter()
        .find(|(key, _)| *key == choice)
        .map_or(choice, |(_, name)| *name);
    let Some(wanted) = family.iter().find(|m| m.scale == scale) else {
        let offered: Vec<String> = family.iter().map(|m| format!("{}x", m.scale)).collect();
        return Err((
            ErrorCode::ParamInvalid,
            format!(
                "{name} does not do {scale}x; it does {}. Change Scale or Model",
                offered.join(" and ")
            ),
        ));
    };
    if have(wanted.id) {
        Ok(wanted)
    } else {
        Err(missing(format!(
            "the {} model is not downloaded (Settings, Components)",
            wanted.name
        )))
    }
}

/// The alert for a line's `model` and `scale`, or `None` when the model can run. Used by
/// the stack check, before anything runs.
#[must_use]
pub fn line_alert(params: &crate::params::Params) -> Option<(ErrorCode, String)> {
    let text = |key: &str, default: &str| {
        params
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or(default)
            .to_owned()
    };
    let scale = text("scale", "2").parse().unwrap_or(2);
    choose(&offered(), &text("model", "auto"), scale, &|id| {
        components::installed(id).is_some()
    })
    .err()
}

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(RestoreUpscale));
}

struct RestoreUpscale;

impl Operation for RestoreUpscale {
    fn spec(&self) -> OpSpec {
        OpSpec::new(
            "restore_upscale",
            "Restore / upscale (AI)",
            Category::Filters,
            Backend::OnnxRestore,
        )
        .geometry()
        .param(
            Param::choices(
                "model",
                if components::SHOW_REALCUGAN {
                    &["auto", "realcugan", "realesrgan", "swinir", "swin2sr"][..]
                } else {
                    &["auto", "realesrgan", "swinir", "swin2sr"][..]
                },
                "auto",
            )
            .label("Model")
            .help(
                "Auto uses Real-ESRGAN (photographs) when it is downloaded and does \
                     the Scale, and Real-CUGAN (anime and line art) otherwise. Pick \
                     Real-CUGAN yourself for anime. SwinIR and Swin2SR are slow \
                     transformer models for photographs (4x only); pick them yourself, \
                     Auto never uses them or any model with restricted licence terms.",
            ),
        )
        .param(
            Param::choices("scale", &["2", "4"], "2")
                .label("Scale")
                .help(
                    "How many times larger. Real-CUGAN does 2x and 4x; Real-ESRGAN x4plus, \
                 SwinIR and Swin2SR do 4x. For another size add a Resize line afterwards.",
                ),
        )
        .param(
            Param::float("strength")
                .default_num(1.0)
                .limit(0.0, 1.5)
                .label("Strength")
                .help(
                    "How strongly Real-CUGAN enhances (its alpha setting). 1 is its \
                     default. The other models ignore it.",
                ),
        )
        .param(
            Param::choices("tile", &["auto", "128", "192", "256", "384", "512"], "auto")
                .label("Tile size")
                .help(
                    "Pixels per tile, context included. Auto picks the largest that fits \
                     the memory this computer has free. Smaller tiles use less memory and \
                     take a little longer.",
                ),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let scale: u32 = ctx.string("scale")?.parse().unwrap_or(2);
        if ctx.scale < 1.0 {
            // A proxy preview is a plain resize; the model runs on the settled render.
            return plain_resize(ctx.image, scale);
        }
        let choice = ctx.string("model")?;
        let desc = *choose(&offered(), &choice, scale, &|id| {
            components::installed(id).is_some()
        })
        .map_err(|(code, text)| EngineError::new(code, text))?;
        let model = components::installed(desc.id).ok_or_else(|| {
            EngineError::new(ErrorCode::BackendMissing, "the model is not downloaded")
        })?;
        let strength = ctx.f64("strength")? as f32;
        let tile_choice = ctx.string("tile")?;
        let available = components::available_memory_bytes();
        let tile = match tile_choice.parse::<u32>() {
            Ok(tile) => tile,
            Err(_) => tiles::auto_tile(available, desc.scale, desc.tile).ok_or_else(|| {
                EngineError::new(
                    ErrorCode::TooLarge,
                    "not enough free memory to run a restoration model right now",
                )
            })?,
        };
        let (width, height) = (ctx.image.width(), ctx.image.height());
        // A tile cannot be larger than the picture plus its context.
        let tile = tile.min(width.max(height) + 2 * desc.overlap);
        tiles::check_output(width, height, desc.scale, tile, available)?;
        let source = if ctx.image.alpha_mode() == AlphaMode::Premultiplied {
            ctx.image.to_straight().to_rgba8_vec()
        } else {
            ctx.image.to_rgba8_vec()
        };
        let (rgb, alpha) = split_alpha(&source, width, height);
        let plan = Plan {
            tile,
            overlap: desc.overlap,
            scale: desc.scale,
            multiple: desc.multiple,
        };
        let big = crate::ml::with_model(&model, |loaded| {
            tiles::upscale(
                &rgb,
                width,
                height,
                plan,
                |tile_rgb, tw, th| {
                    loaded.run(|session, options| {
                        run_tile(session, options, &desc, tile_rgb, tw, th, strength)
                    })
                },
                |done, total| {
                    crate::cancel::check_current()?;
                    crate::ml::set_tile_progress(done + 1, total);
                    Ok(())
                },
            )
        })?;
        let (out_w, out_h) = (width * desc.scale, height * desc.scale);
        let mut next = Image::from_rgba8(
            out_w,
            out_h,
            join_alpha(&big, alpha, width, height, desc.scale),
        )?;
        next.metadata = ctx.image.metadata.clone();
        next.orientation = ctx.image.orientation;
        *ctx.image = next;
        Ok(())
    }
}

/// Lanczos resize by `scale`, for the preview proxy.
fn plain_resize(image: &mut Image, scale: u32) -> Result<()> {
    let (width, height) = (image.width(), image.height());
    let rgba = image::RgbaImage::from_raw(width, height, image.to_rgba8_vec())
        .ok_or_else(|| EngineError::new(ErrorCode::BackendFailed, "image buffer"))?;
    let big = image::imageops::resize(&rgba, width * scale, height * scale, FilterType::Lanczos3);
    let mut next = Image::from_rgba8(width * scale, height * scale, big.into_raw())?;
    next.metadata = image.metadata.clone();
    next.orientation = image.orientation;
    *image = next;
    Ok(())
}

/// RGB8 for the model, and the alpha plane when the picture is not fully opaque. Colour
/// under a fully transparent pixel is replaced by the nearest visible colour, so garbage
/// under alpha 0 cannot leak into the edge the model sees.
pub(crate) fn split_alpha(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut rgb: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let alpha: Vec<u8> = rgba.chunks_exact(4).map(|p| p[3]).collect();
    if alpha.iter().all(|&a| a == 255) {
        return (rgb, None);
    }
    bleed(&mut rgb, &alpha, width as usize, height as usize);
    (rgb, Some(alpha))
}

/// Fill the colour of every pixel with alpha 0 from the nearest pixel with alpha above 0,
/// breadth first over the four neighbours. Does nothing for a picture with no visible pixel.
fn bleed(rgb: &mut [u8], alpha: &[u8], width: usize, height: usize) {
    let mut seen: Vec<bool> = alpha.iter().map(|&a| a > 0).collect();
    let mut queue: std::collections::VecDeque<usize> =
        (0..seen.len()).filter(|&i| seen[i]).collect();
    while let Some(at) = queue.pop_front() {
        let (x, y) = (at % width, at / width);
        let neighbours = [
            (x > 0).then(|| at - 1),
            (x + 1 < width).then(|| at + 1),
            (y > 0).then(|| at - width),
            (y + 1 < height).then(|| at + width),
        ];
        for next in neighbours.into_iter().flatten() {
            if !seen[next] {
                seen[next] = true;
                rgb.copy_within(at * 3..at * 3 + 3, next * 3);
                queue.push_back(next);
            }
        }
    }
}

/// Rebuild RGBA at the larger size: the model's colour, and the source alpha resized with
/// Lanczos (a mask is not for the model to restore).
pub(crate) fn join_alpha(
    big: &[u8],
    alpha: Option<Vec<u8>>,
    width: u32,
    height: u32,
    scale: u32,
) -> Vec<u8> {
    let (out_w, out_h) = (width * scale, height * scale);
    let big_alpha = alpha.and_then(|plane| {
        let small = image::GrayImage::from_raw(width, height, plane)?;
        Some(image::imageops::resize(&small, out_w, out_h, FilterType::Lanczos3).into_raw())
    });
    let mut out = Vec::with_capacity(out_w as usize * out_h as usize * 4);
    for (i, px) in big.chunks_exact(3).enumerate() {
        out.extend_from_slice(px);
        out.push(big_alpha.as_ref().map_or(255, |plane| plane[i]));
    }
    out
}

/// One tile through the model: RGB8 in, RGB8 out at `desc.scale` times the size.
fn run_tile(
    session: &mut ort::session::Session,
    options: &ort::session::RunOptions<ort::session::NoSelectedOutputs>,
    desc: &Desc,
    rgb: &[u8],
    width: u32,
    height: u32,
    strength: f32,
) -> Result<Vec<u8>> {
    let failed = |err: &dyn std::fmt::Display| {
        EngineError::new(ErrorCode::BackendFailed, format!("ONNX Runtime: {err}"))
    };
    let (w, h) = (width as usize, height as usize);
    let plane = w * h;
    let mut data = vec![0f32; 3 * plane];
    for (i, px) in rgb.chunks_exact(3).enumerate() {
        for c in 0..3 {
            data[c * plane + i] = f32::from(px[c]) / 255.0;
        }
    }
    let input = Tensor::from_array(([1usize, 3, h, w], data)).map_err(|e| failed(&e))?;
    // The first input is the picture whatever the file calls it.
    let name = session
        .inputs()
        .first()
        .map(|outlet| outlet.name().to_owned())
        .ok_or_else(|| failed(&"the model has no input"))?;
    let outputs = if desc.strength_input {
        let alpha = Tensor::from_array(((), vec![strength])).map_err(|e| failed(&e))?;
        session.run_with_options(
            ort::inputs![name.as_str() => input, "alpha" => alpha],
            options,
        )
    } else {
        session.run_with_options(ort::inputs![name.as_str() => input], options)
    }
    .map_err(|e| failed(&e))?;
    let scale = desc.scale as usize;
    let out_plane = plane * scale * scale;
    let bytes: Vec<u8> = if desc.output_u8 {
        let (_, values) = outputs[0]
            .try_extract_tensor::<u8>()
            .map_err(|e| failed(&e))?;
        values.to_vec()
    } else {
        let (_, values) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| failed(&e))?;
        values
            .iter()
            .map(|&v| (v * 255.0).round().clamp(0.0, 255.0) as u8)
            .collect()
    };
    if bytes.len() != 3 * out_plane {
        return Err(failed(&format!(
            "expected {} values for a {width} × {height} tile at {scale}x, got {}",
            3 * out_plane,
            bytes.len()
        )));
    }
    let mut out = Vec::with_capacity(bytes.len());
    for i in 0..out_plane {
        out.extend_from_slice(&[bytes[i], bytes[out_plane + i], bytes[2 * out_plane + i]]);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
