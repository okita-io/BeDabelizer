//! Filters and effects. Each takes an optional mask and blends by `mask/255`.
//!
//! Blur radius 0 is unchanged, and blur samples are clamped to the edge.
//! Sharpen amount 0 is unchanged. Noise is seeded. Morphology uses a disc.

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Mask, Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    for kind in [
        Kind::Gauss,
        Kind::GaussPct,
        Kind::Box,
        Kind::Motion,
        Kind::Radial,
        Kind::Sharpen,
        Kind::Unsharp,
        Kind::Median,
        Kind::Bilateral,
        Kind::Despeckle,
        Kind::Sobel,
        Kind::Laplacian,
        Kind::Emboss,
        Kind::Pixelate,
        Kind::NoiseUniform,
        Kind::NoiseGauss,
        Kind::NoiseSp,
        Kind::Vignette,
        Kind::Dilate,
        Kind::Erode,
        Kind::Shadow,
        Kind::Glow,
    ] {
        ops.push(Box::new(Filter(kind)));
    }
}

struct Filter(Kind);

#[derive(Clone, Copy)]
enum Kind {
    Gauss,
    GaussPct,
    Box,
    Motion,
    Radial,
    Sharpen,
    Unsharp,
    Median,
    Bilateral,
    Despeckle,
    Sobel,
    Laplacian,
    Emboss,
    Pixelate,
    NoiseUniform,
    NoiseGauss,
    NoiseSp,
    Vignette,
    Dilate,
    Erode,
    Shadow,
    Glow,
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Filters, Backend::Native)
        .family(family)
        .input(Slot::optional("mask", ValueKind::Mask))
}

fn radius(spec: OpSpec, help: &'static str) -> OpSpec {
    spec.param(
        Param::float("radius")
            .default_num(0.0)
            .pixels()
            .limit(0.0, 100.0)
            .label("Radius")
            .help(help),
    )
}

impl Filter {
    fn base_spec(&self) -> OpSpec {
        match self.0 {
            Kind::Gauss => radius(
                spec("blur_gauss", "Blur (Gaussian)", "blur"),
                "0 is unchanged. Samples clamp to the edge.",
            ),
            Kind::GaussPct => spec("blur_gauss_pct", "Blur (Gaussian, percent)", "blur").param(
                Param::percent("radius")
                    .default_num(0.0)
                    .limit(0.0, 50.0)
                    .label("Radius")
                    .help(
                        "Percent of the shorter side. 0 is unchanged. Samples clamp to the edge.",
                    ),
            ),
            Kind::Box => radius(
                spec("blur_box", "Blur (box)", "blur"),
                "0 is unchanged. Samples clamp to the edge.",
            ),
            Kind::Motion => radius(
                spec("blur_motion", "Blur (motion)", "blur"),
                "0 is unchanged. Samples clamp to the edge.",
            )
            .param(Param::angle("angle").default_num(0.0).label("Angle")),
            Kind::Radial => radius(
                spec("blur_radial", "Blur (radial)", "blur"),
                "0 is unchanged. Samples clamp to the edge.",
            ),
            Kind::Sharpen => spec("sharpen_simple", "Sharpen", "sharpen").param(
                Param::float("amount")
                    .default_num(0.0)
                    .limit(0.0, 5.0)
                    .label("Amount")
                    .help("0 is unchanged. A flat image stays flat."),
            ),
            Kind::Unsharp => spec("sharpen_unsharp", "Sharpen (unsharp mask)", "sharpen")
                .param(
                    Param::float("radius")
                        .default_num(1.0)
                        .pixels()
                        .limit(0.0, 100.0)
                        .label("Radius"),
                )
                .param(
                    Param::float("amount")
                        .default_num(0.0)
                        .limit(0.0, 5.0)
                        .label("Amount")
                        .help("0 is unchanged."),
                ),
            Kind::Median => radius(
                spec("denoise_median", "Denoise (median)", "denoise"),
                "0 is unchanged.",
            ),
            Kind::Bilateral => radius(
                spec("denoise_bilateral", "Denoise (bilateral)", "denoise"),
                "0 is unchanged.",
            ),
            Kind::Despeckle => spec("despeckle", "Despeckle", "denoise"),
            Kind::Sobel => spec("edge_sobel", "Edge detect (Sobel)", "edge"),
            Kind::Laplacian => spec("edge_laplacian", "Edge detect (Laplacian)", "edge"),
            Kind::Emboss => spec("emboss", "Emboss", "emboss"),
            Kind::Pixelate => spec("pixelate", "Pixelate", "pixelate").param(
                Param::int("block")
                    .default_int(1)
                    .limit(1.0, 10_000.0)
                    .pixels()
                    .label("Block")
                    .help("1 is unchanged."),
            ),
            Kind::NoiseUniform => noise_spec("noise_uniform", "Add noise (uniform)"),
            Kind::NoiseGauss => noise_spec("noise_gauss", "Add noise (Gaussian)"),
            Kind::NoiseSp => noise_spec("noise_sp", "Add noise (salt and pepper)"),
            Kind::Vignette => spec("vignette", "Vignette", "vignette").param(
                Param::percent("amount")
                    .default_num(0.0)
                    .label("Amount")
                    .help("0 is unchanged."),
            ),
            Kind::Dilate => radius(
                spec("dilate", "Dilate", "morph"),
                "Euclidean radius. 0 is unchanged.",
            ),
            Kind::Erode => radius(
                spec("erode", "Erode", "morph"),
                "Euclidean radius. 0 is unchanged.",
            ),
            Kind::Shadow => spec("drop_shadow", "Drop shadow", "shadow")
                .geometry_when("expand")
                .param(
                    Param::int("dx")
                        .pixels()
                        .default_int(8)
                        .limit(-1000.0, 1000.0)
                        .label("X"),
                )
                .param(
                    Param::int("dy")
                        .pixels()
                        .default_int(8)
                        .limit(-1000.0, 1000.0)
                        .label("Y"),
                )
                .param(
                    Param::float("blur")
                        .pixels()
                        .default_num(4.0)
                        .limit(0.0, 100.0)
                        .label("Blur"),
                )
                .param(Param::color("color", [0, 0, 0, 255]).label("Color"))
                .param(
                    Param::percent("opacity")
                        .default_num(0.0)
                        .label("Opacity")
                        .help("0 is unchanged. The canvas grows when Expand is on."),
                )
                .param(Param::bool("expand", false).label("Expand")),
            Kind::Glow => spec("glow", "Glow", "shadow")
                .param(
                    Param::float("radius")
                        .default_num(4.0)
                        .pixels()
                        .limit(0.0, 100.0)
                        .label("Radius"),
                )
                .param(Param::color("color", [255, 255, 255, 255]).label("Color"))
                .param(
                    Param::percent("amount")
                        .default_num(0.0)
                        .label("Amount")
                        .help("0 is unchanged."),
                ),
        }
    }
}

impl Operation for Filter {
    fn spec(&self) -> OpSpec {
        let spec = self.base_spec();
        match self.0 {
            Kind::Gauss
            | Kind::GaussPct
            | Kind::Box
            | Kind::Sharpen
            | Kind::Unsharp
            | Kind::Shadow
            | Kind::Glow => spec.gpu(),
            _ => spec,
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = optional_mask(ctx)?;
        let width = ctx.image.width();
        let height = ctx.image.height();
        let source = ctx.image.to_rgba8_vec();
        let (mut next, out_w, out_h) = match self.0 {
            Kind::Gauss => {
                let radius = ctx.f64("radius")?;
                (
                    colorwise(&source, |p| blur_gauss(p, width, height, radius)),
                    width,
                    height,
                )
            }
            Kind::GaussPct => {
                let radius = ctx.f64("radius")? / 100.0 * f64::from(width.min(height));
                (
                    colorwise(&source, |p| blur_gauss(p, width, height, radius)),
                    width,
                    height,
                )
            }
            Kind::Box => {
                let radius = ctx.f64("radius")?;
                (
                    colorwise(&source, |p| blur_box(p, width, height, radius)),
                    width,
                    height,
                )
            }
            Kind::Motion => {
                let (radius, angle) = (ctx.f64("radius")?, ctx.f64("angle")?);
                (
                    colorwise(&source, |p| blur_motion(p, width, height, radius, angle)),
                    width,
                    height,
                )
            }
            Kind::Radial => {
                let radius = ctx.f64("radius")?;
                (
                    colorwise(&source, |p| blur_radial(p, width, height, radius)),
                    width,
                    height,
                )
            }
            Kind::Sharpen => {
                let amount = ctx.f64("amount")?;
                (
                    colorwise(&source, |p| sharpen(p, width, height, 1.0, amount, 0.0)),
                    width,
                    height,
                )
            }
            Kind::Unsharp => {
                let (radius, amount) = (ctx.f64("radius")?, ctx.f64("amount")?);
                (
                    colorwise(&source, |p| sharpen(p, width, height, radius, amount, 0.0)),
                    width,
                    height,
                )
            }
            Kind::Median => {
                let radius = ctx.f64("radius")?;
                (
                    colorwise(&source, |p| median(p, width, height, radius, false)),
                    width,
                    height,
                )
            }
            Kind::Bilateral => {
                let radius = ctx.f64("radius")?;
                (
                    colorwise(&source, |p| bilateral(p, width, height, radius)),
                    width,
                    height,
                )
            }
            Kind::Despeckle => (
                colorwise(&source, |p| median(p, width, height, 1.0, true)),
                width,
                height,
            ),
            Kind::Sobel => (sobel(&source, width, height), width, height),
            Kind::Laplacian => (laplacian(&source, width, height), width, height),
            Kind::Emboss => (emboss(&source, width, height), width, height),
            Kind::Pixelate => {
                let block = ctx.i64("block")?.max(1) as u32;
                (
                    colorwise(&source, |p| pixelate(p, width, height, block)),
                    width,
                    height,
                )
            }
            Kind::NoiseUniform => (
                noise(
                    &source,
                    ctx.f64("amount")?,
                    ctx.i64("seed")?,
                    Noise::Uniform,
                ),
                width,
                height,
            ),
            Kind::NoiseGauss => (
                noise(&source, ctx.f64("amount")?, ctx.i64("seed")?, Noise::Gauss),
                width,
                height,
            ),
            Kind::NoiseSp => (
                noise(&source, ctx.f64("amount")?, ctx.i64("seed")?, Noise::Salt),
                width,
                height,
            ),
            Kind::Vignette => (
                vignette(&source, width, height, ctx.f64("amount")?),
                width,
                height,
            ),
            Kind::Dilate => (
                morph(&source, width, height, ctx.f64("radius")?, true),
                width,
                height,
            ),
            Kind::Erode => (
                morph(&source, width, height, ctx.f64("radius")?, false),
                width,
                height,
            ),
            Kind::Shadow => shadow(ctx, &source, width, height)?,
            Kind::Glow => (
                glow(
                    &source,
                    width,
                    height,
                    ctx.f64("radius")?,
                    ctx.color("color")?,
                    ctx.f64("amount")?,
                ),
                width,
                height,
            ),
        };
        if out_w == width && out_h == height {
            blend(&mut next, &source, mask);
        }
        if u64::from(out_w) * u64::from(out_h) > ctx.settings.max_pixels {
            return Err(EngineError::new(
                ErrorCode::TooLarge,
                "the filter result exceeds the pixel cap",
            ));
        }
        *ctx.image = Image::from_rgba8(out_w, out_h, next)?;
        Ok(())
    }
}

/// Run a filter that averages neighbours on premultiplied color, so a transparent pixel's
/// hidden color (usually black) does not darken the edge of what is visible. Opaque images
/// skip the conversion.
fn colorwise(source: &[u8], op: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
    if source.chunks_exact(4).all(|pixel| pixel[3] == 255) {
        return op(source);
    }
    let mut premultiplied = source.to_vec();
    crate::image::premultiply_u8(&mut premultiplied);
    let mut out = op(&premultiplied);
    crate::image::unpremultiply_u8(&mut out);
    out
}

fn noise_spec(id: &'static str, name: &'static str) -> OpSpec {
    spec(id, name, "noise")
        .param(
            Param::float("amount")
                .default_num(0.0)
                .limit(0.0, 255.0)
                .label("Amount")
                .help("0 is unchanged. The seed makes the result repeatable."),
        )
        .param(
            Param::int("seed")
                .default_int(1)
                .limit(0.0, 1_000_000_000.0)
                .label("Seed"),
        )
}

fn blur_gauss(pixels: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    if radius <= 0.0 {
        return pixels.to_vec();
    }
    separable(pixels, width, height, &kernel(radius))
}

fn kernel(radius: f64) -> Vec<f64> {
    let sigma = radius.max(0.01);
    let rad = (3.0 * sigma).ceil() as i32;
    let mut weights: Vec<f64> = (-rad..=rad)
        .map(|offset| (-f64::from(offset * offset) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum = weights.iter().sum::<f64>();
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

#[cfg(test)]
pub(crate) fn kernel_for_tests(radius: f64) -> Vec<f64> {
    kernel(radius)
}

#[cfg(test)]
pub(crate) fn separable_for_tests(
    pixels: &[u8],
    width: u32,
    height: u32,
    weights: &[f64],
) -> Vec<u8> {
    separable_cpu(pixels, width, height, weights)
}

/// The blur behind Gaussian and box blur, sharpen, shadow and glow. The GPU takes it when
/// it is switched on and the image is large enough (see `gpu`); otherwise the CPU does.
fn separable(pixels: &[u8], width: u32, height: u32, weights: &[f64]) -> Vec<u8> {
    crate::gpu::separable(pixels, width, height, weights)
        .unwrap_or_else(|| separable_cpu(pixels, width, height, weights))
}

fn separable_cpu(pixels: &[u8], width: u32, height: u32, weights: &[f64]) -> Vec<u8> {
    let rad = weights.len() as i32 / 2;
    let mut horizontal = vec![[0.0; 4]; pixels.len() / 4];
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0; 4];
            for (index, weight) in weights.iter().enumerate() {
                let sample = at(
                    pixels,
                    width,
                    height,
                    x as i32 + index as i32 - rad,
                    y as i32,
                );
                for channel in 0..4 {
                    acc[channel] += f64::from(sample[channel]) * weight;
                }
            }
            horizontal[(y * width + x) as usize] = acc;
        }
    }
    let mut out = Vec::with_capacity(pixels.len());
    let mut carry = [0.0; 4];
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0; 4];
            for (index, weight) in weights.iter().enumerate() {
                let sample_y = (y as i32 + index as i32 - rad).clamp(0, height as i32 - 1) as u32;
                let sample = horizontal[(sample_y * width + x) as usize];
                for channel in 0..4 {
                    acc[channel] += sample[channel] * weight;
                }
            }
            for channel in 0..4 {
                let exact = (acc[channel] + carry[channel]).clamp(0.0, 255.0);
                let rounded = exact.round().clamp(0.0, 255.0);
                carry[channel] = exact - rounded;
                out.push(rounded as u8);
            }
        }
    }
    for channel in 0..4 {
        let target: i32 = pixels
            .chunks_exact(4)
            .map(|pixel| i32::from(pixel[channel]))
            .sum();
        let got: i32 = out
            .chunks_exact(4)
            .map(|pixel| i32::from(pixel[channel]))
            .sum();
        let delta = target - got;
        if delta == 0 {
            continue;
        }
        let Some(index) = out
            .chunks_exact(4)
            .enumerate()
            .max_by_key(|(_, pixel)| pixel[channel])
            .map(|(index, _)| index)
        else {
            continue;
        };
        let sample = &mut out[index * 4 + channel];
        *sample = (i32::from(*sample) + delta).clamp(0, 255) as u8;
    }
    out
}

fn blur_box(pixels: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    let rad = radius.round() as i32;
    if rad <= 0 {
        return pixels.to_vec();
    }
    let span = (rad * 2 + 1) as f64;
    let weights = vec![1.0 / span; rad as usize * 2 + 1];
    separable(pixels, width, height, &weights)
}

fn blur_motion(pixels: &[u8], width: u32, height: u32, radius: f64, angle: f64) -> Vec<u8> {
    let steps = radius.round() as i32;
    if steps <= 0 {
        return pixels.to_vec();
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut acc = [0.0; 4];
            let count = (steps * 2 + 1) as f64;
            for step in -steps..=steps {
                let sample = at(
                    pixels,
                    width,
                    height,
                    x + (f64::from(step) * cos).round() as i32,
                    y + (f64::from(step) * sin).round() as i32,
                );
                for channel in 0..4 {
                    acc[channel] += f64::from(sample[channel]);
                }
            }
            out.extend(acc.map(|value| (value / count).round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

fn blur_radial(pixels: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    if radius <= 0.0 {
        return pixels.to_vec();
    }
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0; 4];
            let steps = 8.0;
            for step in 0..=8 {
                let t = f64::from(step) / steps;
                let sx = f64::from(x) + (cx - f64::from(x)) * t * (radius / 10.0).min(1.0);
                let sy = f64::from(y) + (cy - f64::from(y)) * t * (radius / 10.0).min(1.0);
                let sample = at(pixels, width, height, sx.round() as i32, sy.round() as i32);
                for channel in 0..4 {
                    acc[channel] += f64::from(sample[channel]);
                }
            }
            out.extend(acc.map(|value| (value / (steps + 1.0)).round() as u8));
        }
    }
    out
}

fn sharpen(
    pixels: &[u8],
    width: u32,
    height: u32,
    radius: f64,
    amount: f64,
    _threshold: f64,
) -> Vec<u8> {
    if amount <= 0.0 {
        return pixels.to_vec();
    }
    let blurred = blur_gauss(pixels, width, height, radius.max(0.5));
    pixels
        .chunks_exact(4)
        .zip(blurred.chunks_exact(4))
        .flat_map(|(pixel, soft)| {
            let mut out = [0u8; 4];
            for channel in 0..3 {
                let value = f64::from(pixel[channel])
                    + amount * (f64::from(pixel[channel]) - f64::from(soft[channel]));
                out[channel] = value.round().clamp(0.0, 255.0) as u8;
            }
            out[3] = pixel[3];
            out
        })
        .collect()
}

fn median(pixels: &[u8], width: u32, height: u32, radius: f64, only_outliers: bool) -> Vec<u8> {
    let rad = radius.round() as i32;
    if rad <= 0 {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut samples = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    if f64::from(dx * dx + dy * dy).sqrt() > f64::from(rad) {
                        continue;
                    }
                    let sample = at(pixels, width, height, x + dx, y + dy);
                    for (channel, bucket) in samples.iter_mut().enumerate() {
                        bucket.push(sample[channel]);
                    }
                }
            }
            let center = at(pixels, width, height, x, y);
            let mut pixel = center;
            for channel in 0..3 {
                samples[channel].sort_unstable();
                let mid = samples[channel][samples[channel].len() / 2];
                if !only_outliers || center[channel].abs_diff(mid) > 40 {
                    pixel[channel] = mid;
                }
            }
            out.extend(pixel);
        }
    }
    out
}

fn bilateral(pixels: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    let rad = radius.round() as i32;
    if rad <= 0 {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let center = at(pixels, width, height, x, y);
            let mut acc = [0.0; 3];
            let mut weight_sum = 0.0;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    let sample = at(pixels, width, height, x + dx, y + dy);
                    let space = (-f64::from(dx * dx + dy * dy)
                        / (2.0 * f64::from(rad * rad).max(1.0)))
                    .exp();
                    let dr = f64::from(sample[0]) - f64::from(center[0]);
                    let dg = f64::from(sample[1]) - f64::from(center[1]);
                    let db = f64::from(sample[2]) - f64::from(center[2]);
                    let color = (-(dr * dr + dg * dg + db * db) / (2.0 * 30.0 * 30.0)).exp();
                    let weight = space * color;
                    weight_sum += weight;
                    for channel in 0..3 {
                        acc[channel] += f64::from(sample[channel]) * weight;
                    }
                }
            }
            out.extend([
                (acc[0] / weight_sum).round() as u8,
                (acc[1] / weight_sum).round() as u8,
                (acc[2] / weight_sum).round() as u8,
                center[3],
            ]);
        }
    }
    out
}

fn sobel(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    convolve_edges(
        pixels,
        width,
        height,
        &[-1, 0, 1, -2, 0, 2, -1, 0, 1],
        &[-1, -2, -1, 0, 0, 0, 1, 2, 1],
    )
}

fn laplacian(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let kernel = [0, 1, 0, 1, -4, 1, 0, 1, 0];
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut acc = [0i32; 3];
            for ky in 0..3 {
                for kx in 0..3 {
                    let sample = at(pixels, width, height, x + kx - 1, y + ky - 1);
                    let weight = kernel[(ky * 3 + kx) as usize];
                    for channel in 0..3 {
                        acc[channel] += i32::from(sample[channel]) * weight;
                    }
                }
            }
            let center = at(pixels, width, height, x, y);
            out.extend([
                acc[0].unsigned_abs().min(255) as u8,
                acc[1].unsigned_abs().min(255) as u8,
                acc[2].unsigned_abs().min(255) as u8,
                center[3],
            ]);
        }
    }
    out
}

fn convolve_edges(pixels: &[u8], width: u32, height: u32, gx: &[i32; 9], gy: &[i32; 9]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut sx = [0i32; 3];
            let mut sy = [0i32; 3];
            for ky in 0..3 {
                for kx in 0..3 {
                    let sample = at(pixels, width, height, x + kx - 1, y + ky - 1);
                    let index = (ky * 3 + kx) as usize;
                    for channel in 0..3 {
                        sx[channel] += i32::from(sample[channel]) * gx[index];
                        sy[channel] += i32::from(sample[channel]) * gy[index];
                    }
                }
            }
            let center = at(pixels, width, height, x, y);
            out.extend([
                mag(sx[0], sy[0]),
                mag(sx[1], sy[1]),
                mag(sx[2], sy[2]),
                center[3],
            ]);
        }
    }
    out
}

fn mag(x: i32, y: i32) -> u8 {
    ((f64::from(x * x + y * y)).sqrt())
        .round()
        .clamp(0.0, 255.0) as u8
}

fn emboss(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let kernel = [-1, -1, 0, -1, 0, 1, 0, 1, 1];
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut acc = [0i32; 3];
            for ky in 0..3 {
                for kx in 0..3 {
                    let sample = at(pixels, width, height, x + kx - 1, y + ky - 1);
                    let weight = kernel[(ky * 3 + kx) as usize];
                    for channel in 0..3 {
                        acc[channel] += i32::from(sample[channel]) * weight;
                    }
                }
            }
            let center = at(pixels, width, height, x, y);
            out.extend([
                (acc[0] + 128).clamp(0, 255) as u8,
                (acc[1] + 128).clamp(0, 255) as u8,
                (acc[2] + 128).clamp(0, 255) as u8,
                center[3],
            ]);
        }
    }
    out
}

fn pixelate(pixels: &[u8], width: u32, height: u32, block: u32) -> Vec<u8> {
    if block <= 1 {
        return pixels.to_vec();
    }
    let mut out = vec![0; pixels.len()];
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let bw = block.min(width - x);
            let bh = block.min(height - y);
            let mut acc = [0u32; 4];
            for row in y..y + bh {
                for col in x..x + bw {
                    let sample = at(pixels, width, height, col as i32, row as i32);
                    for channel in 0..4 {
                        acc[channel] += u32::from(sample[channel]);
                    }
                }
            }
            let count = bw * bh;
            let color = acc.map(|value| (value / count) as u8);
            for row in y..y + bh {
                for col in x..x + bw {
                    let index = ((row * width + col) * 4) as usize;
                    out[index..index + 4].copy_from_slice(&color);
                }
            }
            x += block;
        }
        y += block;
    }
    out
}

#[derive(Clone, Copy)]
enum Noise {
    Uniform,
    Gauss,
    Salt,
}

fn noise(pixels: &[u8], amount: f64, seed: i64, kind: Noise) -> Vec<u8> {
    if amount <= 0.0 {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(pixels.len());
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let unit = hash(seed as u64, index as u64);
        let mut next = [pixel[0], pixel[1], pixel[2], pixel[3]];
        match kind {
            Noise::Uniform => {
                let delta = (unit - 0.5) * amount;
                for channel in 0..3 {
                    next[channel] = (f64::from(pixel[channel]) + delta)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
            Noise::Gauss => {
                let other = hash(seed as u64, index as u64 + 1_000_003);
                let gauss =
                    (-2.0 * unit.max(1e-9).ln()).sqrt() * (std::f64::consts::TAU * other).cos();
                for channel in 0..3 {
                    next[channel] = (f64::from(pixel[channel]) + gauss * amount)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
            Noise::Salt => {
                if unit < amount / 255.0 {
                    let tone = if hash(seed as u64, index as u64 + 17) < 0.5 {
                        0
                    } else {
                        255
                    };
                    next = [tone, tone, tone, pixel[3]];
                }
            }
        }
        out.extend(next);
    }
    out
}

fn hash(seed: u64, index: u64) -> f64 {
    let mut value = seed.wrapping_add(index).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    value ^= value >> 30;
    value = value.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value ^= value >> 27;
    (value >> 11) as f64 / (1u64 << 53) as f64
}

fn vignette(pixels: &[u8], width: u32, height: u32, amount: f64) -> Vec<u8> {
    if amount <= 0.0 {
        return pixels.to_vec();
    }
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let max = (cx * cx + cy * cy).sqrt().max(1.0);
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height {
        for x in 0..width {
            let dx = f64::from(x) - cx;
            let dy = f64::from(y) - cy;
            let falloff = ((dx * dx + dy * dy).sqrt() / max).powi(2) * amount / 100.0;
            let sample = at(pixels, width, height, x as i32, y as i32);
            out.extend([
                (f64::from(sample[0]) * (1.0 - falloff))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (f64::from(sample[1]) * (1.0 - falloff))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                (f64::from(sample[2]) * (1.0 - falloff))
                    .round()
                    .clamp(0.0, 255.0) as u8,
                sample[3],
            ]);
        }
    }
    out
}

fn morph(pixels: &[u8], width: u32, height: u32, radius: f64, dilate: bool) -> Vec<u8> {
    if radius <= 0.0 {
        return pixels.to_vec();
    }
    let rad = radius.ceil() as i32;
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut pixel = if dilate {
                [0, 0, 0, 0]
            } else {
                [255, 255, 255, 255]
            };
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    if f64::from(dx * dx + dy * dy).sqrt() > radius {
                        continue;
                    }
                    let sample = at(pixels, width, height, x + dx, y + dy);
                    for channel in 0..4 {
                        pixel[channel] = if dilate {
                            pixel[channel].max(sample[channel])
                        } else {
                            pixel[channel].min(sample[channel])
                        };
                    }
                }
            }
            out.extend(pixel);
        }
    }
    out
}

fn shadow(ctx: &Ctx<'_>, pixels: &[u8], width: u32, height: u32) -> Result<(Vec<u8>, u32, u32)> {
    let opacity = ctx.f64("opacity")? / 100.0;
    if opacity <= 0.0 {
        return Ok((pixels.to_vec(), width, height));
    }
    let dx = ctx.i64("dx")? as i32;
    let dy = ctx.i64("dy")? as i32;
    let blur = ctx.f64("blur")?;
    let color = ctx.color("color")?;
    let expand = ctx.bool("expand")?;
    let pad = if expand {
        blur.ceil() as i32 + dx.abs().max(dy.abs())
    } else {
        0
    };
    let out_w = width.saturating_add(pad as u32 * 2).max(1);
    let out_h = height.saturating_add(pad as u32 * 2).max(1);
    let mut alpha = vec![0u8; (out_w * out_h) as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let sample = at(pixels, width, height, x as i32, y as i32);
            let sx = x as i32 + pad + dx;
            let sy = y as i32 + pad + dy;
            if sx < 0 || sy < 0 || sx >= out_w as i32 || sy >= out_h as i32 {
                continue;
            }
            let index = ((sy as u32 * out_w + sx as u32) * 4) as usize;
            let value = (f64::from(sample[3]) * opacity).round() as u8;
            alpha[index + 3] = value;
        }
    }
    let alpha = if blur > 0.0 {
        blur_gauss(&alpha, out_w, out_h, blur)
    } else {
        alpha
    };
    let mut out = vec![0u8; alpha.len()];
    for y in 0..out_h {
        for x in 0..out_w {
            let index = ((y * out_w + x) * 4) as usize;
            let shadow_a = f64::from(alpha[index + 3]) / 255.0;
            let src_x = x as i32 - pad;
            let src_y = y as i32 - pad;
            let source =
                if src_x >= 0 && src_y >= 0 && src_x < width as i32 && src_y < height as i32 {
                    at(pixels, width, height, src_x, src_y)
                } else {
                    [0, 0, 0, 0]
                };
            out[index..index + 4].copy_from_slice(&over(
                source,
                [color.r, color.g, color.b, (shadow_a * 255.0).round() as u8],
            ));
        }
    }
    Ok((out, out_w, out_h))
}

fn glow(pixels: &[u8], width: u32, height: u32, radius: f64, color: Rgba, amount: f64) -> Vec<u8> {
    if amount <= 0.0 {
        return pixels.to_vec();
    }
    let mut alpha = vec![0u8; pixels.len()];
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        alpha[index * 4 + 3] = pixel[3];
    }
    let blurred = blur_gauss(&alpha, width, height, radius.max(0.5));
    let mut out = Vec::with_capacity(pixels.len());
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let glow_a = (f64::from(blurred[index * 4 + 3]) * amount / 100.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        out.extend(over(
            [pixel[0], pixel[1], pixel[2], pixel[3]],
            [color.r, color.g, color.b, glow_a],
        ));
    }
    out
}

fn over(source: [u8; 4], dest: [u8; 4]) -> [u8; 4] {
    let sa = f64::from(source[3]) / 255.0;
    let da = f64::from(dest[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let mix = |channel: usize| {
        ((f64::from(source[channel]) * sa + f64::from(dest[channel]) * da * (1.0 - sa)) / out_a)
            .round() as u8
    };
    [mix(0), mix(1), mix(2), (out_a * 255.0).round() as u8]
}

fn at(pixels: &[u8], width: u32, height: u32, x: i32, y: i32) -> [u8; 4] {
    let x = x.clamp(0, width as i32 - 1) as u32;
    let y = y.clamp(0, height as i32 - 1) as u32;
    let index = ((y * width + x) * 4) as usize;
    [
        pixels[index],
        pixels[index + 1],
        pixels[index + 2],
        pixels[index + 3],
    ]
}

pub(crate) fn optional_mask<'a>(ctx: &'a Ctx<'_>) -> Result<Option<&'a Mask>> {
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

pub(crate) fn blend(next: &mut [u8], source: &[u8], mask: Option<&Mask>) {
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

    #[test]
    fn gaussian_blur_by_percent_matches_the_same_radius_in_pixels() {
        // 10 wide by 20 tall: 10 percent of the shorter side is 1 pixel.
        let mut pixels = vec![0u8; 10 * 20 * 4];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        let at = (10 * 10 + 5) * 4;
        pixels[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
        let image = Image::from_rgba8(10, 20, pixels).unwrap();
        let pct = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("radius", json!(10.0));
            stack.insert_below("blur_gauss_pct", params);
        });
        let px = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("radius", json!(1.0));
            stack.insert_below("blur_gauss", params);
        });
        assert_eq!(pct.to_rgba8_vec(), px.to_rgba8_vec());
        assert_ne!(pct.to_rgba8_vec(), image.to_rgba8_vec(), "it blurred");
        let same = run(image.clone(), |stack| {
            stack.insert_below("blur_gauss_pct", Params::new());
        });
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec(), "0 is unchanged");
    }

    #[test]
    fn a_gaussian_blur_keeps_the_white_pixel_and_zero_radius_is_unchanged() {
        let mut pixels = vec![0u8; 15 * 15 * 4];
        let center = (7 * 15 + 7) * 4;
        pixels[center..center + 4].copy_from_slice(&[255, 255, 255, 255]);
        let image = Image::from_rgba8(15, 15, pixels).unwrap();
        let same = run(image.clone(), |stack| {
            stack.insert_below("blur_gauss", Params::new());
        });
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());
        let blurred = run(image, |stack| {
            let mut params = Params::new();
            params.insert("radius", json!(2));
            stack.insert_below("blur_gauss", params);
        });
        // The white pixel sits on transparent black. Blurring spreads its opacity, not its
        // color: the alpha channel keeps the original total, and every pixel that still shows
        // anything is white, not grey from the hidden black behind it.
        let out = blurred.to_rgba8_vec();
        let alpha: i32 = out.chunks_exact(4).map(|pixel| i32::from(pixel[3])).sum();
        assert!((alpha - 255).abs() <= 8, "alpha sum {alpha}");
        for pixel in out.chunks_exact(4).filter(|pixel| pixel[3] >= 8) {
            assert!(pixel[0] >= 250, "a visible pixel went grey: {pixel:?}");
        }
    }

    #[test]
    fn sharpen_of_a_flat_image_is_unchanged_and_median_removes_a_speck() {
        let flat = Image::from_rgba8(4, 4, [40, 50, 60, 255].repeat(16)).unwrap();
        let same = run(flat.clone(), |stack| {
            let mut params = Params::new();
            params.insert("amount", json!(1));
            stack.insert_below("sharpen_simple", params);
        });
        assert_eq!(same.to_rgba8_vec(), flat.to_rgba8_vec());

        let mut pixels = vec![0u8; 9 * 4];
        pixels[4 * 4..4 * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
        let noisy = Image::from_rgba8(3, 3, pixels).unwrap();
        let cleaned = run(noisy, |stack| {
            let mut params = Params::new();
            params.insert("radius", json!(1));
            stack.insert_below("denoise_median", params);
        });
        assert!(
            cleaned
                .to_rgba8_vec()
                .chunks_exact(4)
                .all(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0)
        );
    }

    #[test]
    fn edges_pixelate_noise_and_morphology_follow_their_rules() {
        let flat = Image::from_rgba8(5, 5, [20, 30, 40, 255].repeat(25)).unwrap();
        let edges = run(flat, |stack| {
            stack.insert_below("edge_sobel", Params::new());
        });
        assert!(
            edges
                .to_rgba8_vec()
                .chunks_exact(4)
                .all(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0)
        );

        let mut block = vec![0u8; 4 * 4 * 4];
        block[..4].copy_from_slice(&[0, 0, 0, 255]);
        block[4..8].copy_from_slice(&[255, 255, 255, 255]);
        block[16..20].copy_from_slice(&[0, 0, 0, 255]);
        block[20..24].copy_from_slice(&[255, 255, 255, 255]);
        let image = Image::from_rgba8(4, 4, block).unwrap();
        let pixels = run(image, |stack| {
            let mut params = Params::new();
            params.insert("block", json!(2));
            stack.insert_below("pixelate", params);
        });
        assert_eq!(pixels.pixel(0, 0), pixels.pixel(1, 0));
        assert_eq!(pixels.pixel(0, 0), pixels.pixel(0, 1));

        let gray = Image::from_rgba8(32, 32, [128, 128, 128, 255].repeat(32 * 32)).unwrap();
        let noisy = run(gray, |stack| {
            let mut params = Params::new();
            params.insert("amount", json!(12));
            params.insert("seed", json!(7));
            stack.insert_below("noise_gauss", params);
        });
        let sum: u64 = noisy
            .to_rgba8_vec()
            .chunks_exact(4)
            .map(|pixel| u64::from(pixel[0]))
            .sum();
        let mean = sum as f64 / 1024.0;
        assert!((mean - 128.0).abs() <= 1.0, "mean {mean}");

        let solid = Image::from_rgba8(11, 11, [255, 255, 255, 255].repeat(121)).unwrap();
        let closed = run(solid, |stack| {
            let mut grow = Params::new();
            grow.insert("radius", json!(2));
            stack.insert_below("dilate", grow.clone());
            stack.insert_below("erode", grow);
        });
        assert_eq!(closed.pixel(5, 5), [255, 255, 255, 255]);
    }

    #[test]
    fn a_drop_shadow_lands_at_the_offset() {
        let mut pixels = vec![0u8; 5 * 4];
        pixels[4..8].copy_from_slice(&[255, 0, 0, 255]);
        let image = Image::from_rgba8(5, 1, pixels).unwrap();
        let shadowed = run(image, |stack| {
            let mut params = Params::new();
            params.insert("dx", json!(2));
            params.insert("dy", json!(0));
            params.insert("blur", json!(0));
            params.insert("opacity", json!(100));
            params.insert("expand", json!(false));
            stack.insert_below("drop_shadow", params);
        });
        assert_eq!(shadowed.pixel(1, 0), [255, 0, 0, 255]);
        assert_eq!(shadowed.pixel(3, 0)[0], 0);
        assert_eq!(shadowed.pixel(3, 0)[3], 255);
    }
}
