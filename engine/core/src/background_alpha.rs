//! Background to alpha: turn a solid background colour into smooth transparency.
//!
//! A subject mask cannot make a glow or a thin film translucent, because those are not
//! the subject. This operation unmixes colour instead. A pixel `P` seen over a known
//! background `B` is `P = a*F + (1-a)*B`. The alpha is the smallest `a` for which a valid
//! foreground colour `F` in [0, 1] exists in every channel (the "colour to alpha" method):
//!
//! - `P_c > B_c` needs `a >= (P_c - B_c) / (1 - B_c)`,
//! - `P_c < B_c` needs `a >= (B_c - P_c) / B_c`,
//!
//! and `a` is the largest of the three channel bounds. `F = (P - (1-a)*B) / a` is stored
//! un-premultiplied. The AI subject mask is optional guidance: where it is confident
//! (>= 0.9) alpha is forced to 1, so white or magenta parts of the subject stay.
//!
//! shortcut: the background must be one solid colour. A textured background has no single
//! `B`, and the mask only protects the subject, it does not remove a texture.

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::{AlphaMode, Image};
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec};
use crate::value::{Mask, Rgba};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(BackgroundToAlpha));
}

struct BackgroundToAlpha;

/// The setting values of the operation, in unit ranges.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub background: Rgba,
    /// Alpha at or below this is fully transparent (0..=1).
    pub softness: f32,
    /// How much partial coverage is kept (0..=1). 0 snaps alpha to 0 or 1.
    pub glow_keep: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            background: Rgba::new(255, 255, 255, 255),
            softness: 0.04,
            glow_keep: 1.0,
        }
    }
}

/// Mask level at which alpha starts to be protected and where it is fully forced.
const PROTECT_FROM: f32 = 0.5;
const PROTECT_FULL: f32 = 0.9;

/// Convert the background colour of `image` to alpha. `protect` is a subject mask of the
/// image size. Existing alpha is multiplied, never overwritten. 16-bit stays 16-bit.
pub fn background_to_alpha(
    image: &Image,
    settings: Settings,
    protect: Option<&Mask>,
) -> Result<Image> {
    if let Some(mask) = protect
        && (mask.width != image.width() || mask.height != image.height())
    {
        return Err(EngineError::new(
            ErrorCode::MaskStale,
            "the subject mask is not the size of the image",
        ));
    }
    let straight;
    let source = if image.alpha_mode() == AlphaMode::Premultiplied {
        straight = image.to_straight();
        &straight
    } else {
        image
    };
    let wide = source.is_rgba16();
    let mut samples = source.to_rgba16_vec();
    let bg = [
        f32::from(settings.background.r) / 255.0,
        f32::from(settings.background.g) / 255.0,
        f32::from(settings.background.b) / 255.0,
    ];
    let softness = settings.softness.clamp(0.0, 0.99);
    let keep = settings.glow_keep.clamp(0.0, 1.0);
    for (index, px) in samples.chunks_exact_mut(4).enumerate() {
        if px[3] == 0 {
            continue;
        }
        let p = [
            f32::from(px[0]) / 65535.0,
            f32::from(px[1]) / 65535.0,
            f32::from(px[2]) / 65535.0,
        ];
        let mut alpha = unmix_alpha(p, bg);
        alpha = ((alpha - softness) / (1.0 - softness)).clamp(0.0, 1.0);
        let hard = if alpha >= 0.5 { 1.0 } else { 0.0 };
        alpha = keep * alpha + (1.0 - keep) * hard;
        let guard = protect.map_or(0.0, |mask| {
            let level = f32::from(mask.data[index]) / 255.0;
            ((level - PROTECT_FROM) / (PROTECT_FULL - PROTECT_FROM)).clamp(0.0, 1.0)
        });
        let mut colour = p;
        if alpha > 0.0 {
            for c in 0..3 {
                colour[c] = ((p[c] - (1.0 - alpha) * bg[c]) / alpha).clamp(0.0, 1.0);
            }
        }
        if guard > 0.0 {
            // Inside the subject the pixel is what it is: blend toward the original.
            alpha += (1.0 - alpha) * guard;
            for c in 0..3 {
                colour[c] += (p[c] - colour[c]) * guard;
            }
        }
        for c in 0..3 {
            px[c] = (colour[c] * 65535.0).round().clamp(0.0, 65535.0) as u16;
        }
        // Multiply the alpha the image already had.
        px[3] = (f32::from(px[3]) * alpha).round().clamp(0.0, 65535.0) as u16;
    }
    let mut out = if wide {
        Image::from_rgba16(source.width(), source.height(), samples)?
    } else {
        let bytes = samples
            .iter()
            .map(|&v| u8::try_from((u32::from(v) + 128) / 257).unwrap_or(255))
            .collect();
        Image::from_rgba8(source.width(), source.height(), bytes)?
    };
    out.metadata = image.metadata.clone();
    out.orientation = image.orientation;
    Ok(out)
}

/// The smallest alpha that lets a valid foreground colour exist for `p` over `bg`.
fn unmix_alpha(p: [f32; 3], bg: [f32; 3]) -> f32 {
    let mut alpha = 0.0f32;
    for c in 0..3 {
        let need = if p[c] > bg[c] {
            (p[c] - bg[c]) / (1.0 - bg[c])
        } else if p[c] < bg[c] {
            (bg[c] - p[c]) / bg[c]
        } else {
            0.0
        };
        alpha = alpha.max(need);
    }
    alpha.clamp(0.0, 1.0)
}

const PRESETS: [(&str, [u8; 3]); 2] = [("white", [255, 255, 255]), ("magenta", [255, 0, 255])];

impl Operation for BackgroundToAlpha {
    fn spec(&self) -> OpSpec {
        OpSpec::new(
            "background_to_alpha",
            "Background to alpha",
            Category::Features,
            Backend::Native,
        )
        .family("alpha")
        .param(
            Param::choices("preset", &["custom", "white", "magenta"], "custom")
                .label("Background preset")
                .help(
                    "White or magenta, or Custom to use the color below. A color set by a line above \
                     wins over both unless Override set color is on.",
                ),
        )
        .param(
            Param::color("background", [255, 255, 255, 255])
                .label("Background")
                .help("The solid color behind the subject. Pick it with the eyedropper."),
        )
        .param(
            Param::percent("softness")
                .default_num(4.0)
                .label("Softness")
                .help("Colors this close to the background become fully transparent."),
        )
        .param(
            Param::percent("glow_keep")
                .default_num(100.0)
                .label("Glow keep")
                .help(
                    "How much faint partial coverage is kept. 0 makes every pixel fully \
                     transparent or fully opaque.",
                ),
        )
        .param(
            Param::bool("protect_subject", false)
                .label("Protect subject (AI)")
                .help(
                    "Keep pixels the subject model is sure about fully opaque, so white or \
                     magenta parts of the subject are not removed. Needs the background-removal \
                     download.",
                ),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let preset = ctx.string("preset")?;
        let background = match PRESETS.iter().find(|(name, _)| *name == preset) {
            Some((_, [r, g, b])) if !ctx.inputs.contains_key("color") => Rgba::new(*r, *g, *b, 255),
            _ => ctx.color("background")?,
        };
        let settings = Settings {
            background,
            softness: ctx.f64("softness")? as f32 / 100.0,
            glow_keep: ctx.f64("glow_keep")? as f32 / 100.0,
        };
        let mask = if ctx.bool("protect_subject")? {
            let model = crate::ml::pick_model("auto")?;
            Some(crate::ml::subject_mask(ctx.image, &model)?)
        } else {
            None
        };
        *ctx.image = background_to_alpha(ctx.image, settings, mask.as_ref())?;
        Ok(())
    }
}
