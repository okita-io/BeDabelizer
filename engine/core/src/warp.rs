//! Rotations, shears, perspective, trims, and rounded corners.
//!
//! Positive angles are clockwise in image coordinates, where y grows downward.
//! `rot_any_*` at 90 degrees matches `rot_90cw`. A shear of 0 and a perspective
//! whose four points are the unit-square corners leave the image unchanged.

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec};
use crate::settings::Settings;

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(RotateAny(true)));
    ops.push(Box::new(RotateAny(false)));
    ops.push(Box::new(Shear(true)));
    ops.push(Box::new(Shear(false)));
    ops.push(Box::new(Perspective));
    ops.push(Box::new(Trim(true)));
    ops.push(Box::new(Trim(false)));
    ops.push(Box::new(Round(RoundMode::Pixels)));
    ops.push(Box::new(Round(RoundMode::Percent)));
    ops.push(Box::new(Round(RoundMode::Circle)));
    ops.push(Box::new(Round(RoundMode::Ellipse)));
}

struct RotateAny(bool);
struct Shear(bool);
struct Perspective;
struct Trim(bool);
struct Round(RoundMode);

#[derive(Clone, Copy)]
enum RoundMode {
    Pixels,
    Percent,
    Circle,
    Ellipse,
}

fn geometry(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Geometry, Backend::Native)
        .family(family)
        .geometry()
}

fn angle_param() -> Param {
    Param::angle("angle")
        .default_num(0.0)
        .limit(-3600.0, 3600.0)
        .label("Angle")
        .help("Degrees clockwise. Y grows downward. 0 is unchanged. 90 matches Rotate (90 clockwise).")
}

impl Operation for RotateAny {
    fn spec(&self) -> OpSpec {
        if self.0 {
            geometry(
                "rot_any_expand",
                "Rotate (any angle, expand canvas)",
                "rotate",
            )
            .param(angle_param())
        } else {
            geometry("rot_any_keep", "Rotate (any angle, keep canvas)", "rotate")
                .param(angle_param())
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let degrees = ctx.f64("angle")?;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let (canvas_w, canvas_h) = if self.0 {
            bounding_size(width, height, degrees)
        } else {
            (width, height)
        };
        guard(canvas_w, canvas_h, ctx.settings)?;
        let (sin, cos) = degrees.to_radians().sin_cos();
        let src_c = center(width, height);
        let dst_c = center(canvas_w, canvas_h);
        *ctx.image = ctx.image.remap(canvas_w, canvas_h, |x, y| {
            let dx = f64::from(x) - dst_c.0;
            let dy = f64::from(y) - dst_c.1;
            // Inverse of a clockwise turn: map the destination pixel back to the source.
            let sx = (src_c.0 + dx * cos + dy * sin).round() as i64;
            let sy = (src_c.1 - dx * sin + dy * cos).round() as i64;
            inside(sx, sy, width, height)
        });
        Ok(())
    }
}

fn center(width: u32, height: u32) -> (f64, f64) {
    (
        f64::from(width.saturating_sub(1)) / 2.0,
        f64::from(height.saturating_sub(1)) / 2.0,
    )
}

/// Axis-aligned size of the image rectangle after a clockwise turn.
fn bounding_size(width: u32, height: u32, degrees: f64) -> (u32, u32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    // A quarter turn of 4x2 is exactly 2x4, but sin(90 degrees) is not exactly 1 in floating
    // point and a bare ceil would round that up to a whole extra pixel.
    let w = (f64::from(width) * cos + f64::from(height) * sin - 1e-6)
        .ceil()
        .max(1.0);
    let h = (f64::from(width) * sin + f64::from(height) * cos - 1e-6)
        .ceil()
        .max(1.0);
    (w as u32, h as u32)
}

fn inside(x: i64, y: i64, width: u32, height: u32) -> Option<(u32, u32)> {
    if x >= 0 && y >= 0 && x < i64::from(width) && y < i64::from(height) {
        Some((u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0)))
    } else {
        None
    }
}

impl Operation for Shear {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("shear_h", "Shear (horizontal)")
        } else {
            ("shear_v", "Shear (vertical)")
        };
        geometry(id, name, "shear").param(
            Param::float("factor")
                .default_num(0.0)
                .limit(-10.0, 10.0)
                .label("Shear")
                .help("Pixels of shift per row or column. 0 is unchanged. The canvas grows to hold the result."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let factor = ctx.f64("factor")?;
        let horizontal = self.0;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let span = if horizontal { height } else { width };
        let extra = (factor.abs() * f64::from(span.saturating_sub(1)) - 1e-6)
            .ceil()
            .max(0.0) as u32;
        let (canvas_w, canvas_h) = if horizontal {
            (width.saturating_add(extra), height)
        } else {
            (width, height.saturating_add(extra))
        };
        guard(canvas_w, canvas_h, ctx.settings)?;
        let pad = if factor < 0.0 { i64::from(extra) } else { 0 };
        *ctx.image = ctx.image.remap(canvas_w, canvas_h, |x, y| {
            let (sx, sy) = if horizontal {
                let shift = (factor * f64::from(y)).round() as i64;
                (i64::from(x) - pad - shift, i64::from(y))
            } else {
                let shift = (factor * f64::from(x)).round() as i64;
                (i64::from(x), i64::from(y) - pad - shift)
            };
            inside(sx, sy, width, height)
        });
        Ok(())
    }
}

impl Operation for Perspective {
    fn spec(&self) -> OpSpec {
        geometry("perspective", "Perspective", "perspective")
            .param(
                Param::point("top_left", [0.0, 0.0])
                    .pixels()
                    .label("Top left"),
            )
            .param(
                Param::point("top_right", [1.0, 0.0])
                    .pixels()
                    .label("Top right"),
            )
            .param(
                Param::point("bottom_right", [1.0, 1.0])
                    .pixels()
                    .label("Bottom right"),
            )
            .param(
                Param::point("bottom_left", [0.0, 1.0])
                    .pixels()
                    .label("Bottom left"),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let points = [
            point(ctx, "top_left")?,
            point(ctx, "top_right")?,
            point(ctx, "bottom_right")?,
            point(ctx, "bottom_left")?,
        ];
        if shoelace(points).abs() < 1e-8 {
            return Err(EngineError::new(
                ErrorCode::ParamInvalid,
                "the four perspective points do not form an area",
            ));
        }
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let Some(map) = homography(points, unit) else {
            return Err(EngineError::new(
                ErrorCode::ParamInvalid,
                "the four perspective points do not form an area",
            ));
        };
        let (width, height) = (ctx.image.width(), ctx.image.height());
        if width <= 1 && height <= 1 {
            return Ok(());
        }
        let x_scale = f64::from(width.saturating_sub(1));
        let y_scale = f64::from(height.saturating_sub(1));
        *ctx.image = ctx.image.remap(width, height, |x, y| {
            let u = f64::from(x) / x_scale;
            let v = f64::from(y) / y_scale;
            let (sx, sy) = apply(map, u, v);
            inside(
                (sx * x_scale).round() as i64,
                (sy * y_scale).round() as i64,
                width,
                height,
            )
        });
        Ok(())
    }
}

fn point(ctx: &Ctx<'_>, key: &str) -> Result<(f64, f64)> {
    let pair = ctx.numbers(key, 2)?;
    Ok((pair[0], pair[1]))
}

fn shoelace(points: [(f64, f64); 4]) -> f64 {
    let mut sum = 0.0;
    for index in 0..4 {
        let (x0, y0) = points[index];
        let (x1, y1) = points[(index + 1) % 4];
        sum += x0 * y1 - x1 * y0;
    }
    sum / 2.0
}

/// Map `from` onto `to`. Rows are the homography matrix.
fn homography(from: [(f64, f64); 4], to: [(f64, f64); 4]) -> Option<[[f64; 3]; 3]> {
    let mut rows = [[0.0; 9]; 8];
    for (index, ((u, v), (x, y))) in from.into_iter().zip(to).enumerate() {
        let row = index * 2;
        rows[row] = [u, v, 1.0, 0.0, 0.0, 0.0, -x * u, -x * v, x];
        rows[row + 1] = [0.0, 0.0, 0.0, u, v, 1.0, -y * u, -y * v, y];
    }
    let h = solve(&mut rows)?;
    Some([[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1.0]])
}

fn solve(rows: &mut [[f64; 9]; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let mut pivot = col;
        for row in col + 1..8 {
            if rows[row][col].abs() > rows[pivot][col].abs() {
                pivot = row;
            }
        }
        if rows[pivot][col].abs() < 1e-10 {
            return None;
        }
        rows.swap(col, pivot);
        let scale = rows[col][col];
        for value in &mut rows[col][col..] {
            *value /= scale;
        }
        for row in 0..8 {
            if row == col {
                continue;
            }
            let pivot = rows[col];
            let factor = rows[row][col];
            for col_index in col..9 {
                rows[row][col_index] -= factor * pivot[col_index];
            }
        }
    }
    Some([
        rows[0][8], rows[1][8], rows[2][8], rows[3][8], rows[4][8], rows[5][8], rows[6][8],
        rows[7][8],
    ])
}

fn apply(map: [[f64; 3]; 3], u: f64, v: f64) -> (f64, f64) {
    let x = map[0][0] * u + map[0][1] * v + map[0][2];
    let y = map[1][0] * u + map[1][1] * v + map[1][2];
    let w = map[2][0] * u + map[2][1] * v + map[2][2];
    if w.abs() < 1e-12 {
        return (f64::NAN, f64::NAN);
    }
    (x / w, y / w)
}

impl Operation for Trim {
    fn spec(&self) -> OpSpec {
        let (id, name, help) = if self.0 {
            (
                "trim_uniform",
                "Trim borders (uniform color)",
                "Removes edges that match the top-left color. Tolerance 0 keeps only exact matches. A fully uniform image becomes 1×1.",
            )
        } else {
            (
                "trim_alpha",
                "Trim borders (transparent)",
                "Removes edges whose alpha is at or below the tolerance. A fully transparent image becomes 1×1.",
            )
        };
        geometry(id, name, "trim").param(
            Param::int("tolerance")
                .default_int(0)
                .limit(0.0, 255.0)
                .label("Tolerance")
                .help(help),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let tolerance = u8::try_from(ctx.i64("tolerance")?.clamp(0, 255)).unwrap_or(255);
        let uniform = self.0;
        let (x, y, width, height) = trim_box(ctx.image, tolerance, uniform);
        if width == 1 && height == 1 && (ctx.image.width() > 1 || ctx.image.height() > 1) {
            ctx.warn("the whole image matched, so trim kept a single pixel");
        }
        if x == 0 && y == 0 && width == ctx.image.width() && height == ctx.image.height() {
            return Ok(());
        }
        *ctx.image = ctx.image.crop_region(x, y, width, height)?;
        Ok(())
    }
}

fn trim_box(image: &Image, tolerance: u8, uniform: bool) -> (u32, u32, u32, u32) {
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
    let reference = at(0, 0);
    let border = |pixel: [u8; 4]| {
        if uniform {
            pixel
                .iter()
                .zip(reference)
                .all(|(channel, base)| channel.abs_diff(base) <= tolerance)
        } else {
            pixel[3] <= tolerance
        }
    };
    let mut top = 0;
    let mut bottom = height;
    let mut left = 0;
    let mut right = width;
    while top + 1 < bottom && (left..right).all(|x| border(at(x, top))) {
        top += 1;
    }
    while bottom > top + 1 && (left..right).all(|x| border(at(x, bottom - 1))) {
        bottom -= 1;
    }
    while left + 1 < right && (top..bottom).all(|y| border(at(left, y))) {
        left += 1;
    }
    while right > left + 1 && (top..bottom).all(|y| border(at(right - 1, y))) {
        right -= 1;
    }
    (left, top, (right - left).max(1), (bottom - top).max(1))
}

impl Operation for Round {
    fn spec(&self) -> OpSpec {
        match self.0 {
            RoundMode::Pixels => geometry("round_px", "Round corners (pixels)", "round").param(
                Param::int("radius")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Radius")
                    .help("Corner radius in pixels, clamped to half the shorter side. 0 is unchanged."),
            ),
            RoundMode::Percent => geometry("round_pct", "Round corners (percent)", "round").param(
                Param::percent("radius")
                    .default_num(0.0)
                    .limit(0.0, 100.0)
                    .label("Radius")
                    .help("Radius as a percent of the shorter side."),
            ),
            RoundMode::Circle => geometry("round_circle", "Round corners (circle)", "round"),
            RoundMode::Ellipse => geometry("round_ellipse", "Round corners (ellipse)", "round"),
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let short = f64::from(width.min(height));
        let (radius_x, radius_y) = match self.0 {
            RoundMode::Pixels => {
                let radius = ctx.f64("radius")?.max(0.0).min(short / 2.0);
                (radius, radius)
            }
            RoundMode::Percent => {
                let radius = (ctx.f64("radius")?.max(0.0) / 100.0 * short).min(short / 2.0);
                (radius, radius)
            }
            RoundMode::Circle => {
                let radius = short / 2.0;
                (radius, radius)
            }
            RoundMode::Ellipse => (f64::from(width) / 2.0, f64::from(height) / 2.0),
        };
        let mode = self.0;
        *ctx.image = ctx
            .image
            .scale_alpha(|x, y| coverage(mode, x, y, width, height, radius_x, radius_y));
        Ok(())
    }
}

fn coverage(
    mode: RoundMode,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    radius_x: f64,
    radius_y: f64,
) -> f64 {
    let px = f64::from(x) + 0.5;
    let py = f64::from(y) + 0.5;
    let (cx, cy, rx, ry) = match mode {
        RoundMode::Circle | RoundMode::Ellipse => (
            f64::from(width) / 2.0,
            f64::from(height) / 2.0,
            radius_x.max(0.5),
            radius_y.max(0.5),
        ),
        RoundMode::Pixels | RoundMode::Percent => {
            if radius_x <= 0.0 {
                return 1.0;
            }
            let left = px < radius_x;
            let right = px > f64::from(width) - radius_x;
            let top = py < radius_y;
            let bottom = py > f64::from(height) - radius_y;
            if !(left || right) || !(top || bottom) {
                return 1.0;
            }
            let cx = if left {
                radius_x
            } else {
                f64::from(width) - radius_x
            };
            let cy = if top {
                radius_y
            } else {
                f64::from(height) - radius_y
            };
            (cx, cy, radius_x, radius_y)
        }
    };
    let nx = (px - cx) / rx;
    let ny = (py - cy) / ry;
    let dist = (nx * nx + ny * ny).sqrt();
    // One pixel of anti-aliasing, measured in normalized radius units.
    let pixel = (1.0 / rx).hypot(1.0 / ry);
    ((1.0 - dist) / pixel + 0.5).clamp(0.0, 1.0)
}

fn guard(width: u32, height: u32, settings: &Settings) -> Result<()> {
    if u64::from(width) * u64::from(height) > settings.max_pixels {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            format!(
                "{width}x{height} exceeds the {} pixel cap",
                settings.max_pixels
            ),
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

    fn corners() -> Image {
        Image::from_rgba8(
            2,
            2,
            vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
        )
        .unwrap()
    }

    #[test]
    fn ninety_degrees_expanding_matches_the_lossless_quarter_turn() {
        let image = corners();
        let exact = run(image.clone(), |stack| {
            stack.insert_below("rot_90cw", Params::new());
        })
        .unwrap();
        let turned = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("angle", json!(90));
            stack.insert_below("rot_any_expand", params);
        })
        .unwrap();
        assert_eq!(
            (turned.width(), turned.height()),
            (exact.width(), exact.height())
        );
        assert_eq!(turned.to_rgba8_vec(), exact.to_rgba8_vec());

        let still = run(image, |stack| {
            stack.insert_below("rot_any_keep", Params::new());
        })
        .unwrap();
        assert_eq!(still.to_rgba8_vec(), corners().to_rgba8_vec());
    }

    #[test]
    fn zero_shear_is_identity_and_a_unit_shear_grows_the_canvas() {
        let image = corners();
        let same = run(image.clone(), |stack| {
            stack.insert_below("shear_h", Params::new());
        })
        .unwrap();
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());
        let sheared = run(image, |stack| {
            let mut params = Params::new();
            params.insert("factor", json!(1));
            stack.insert_below("shear_h", params);
        })
        .unwrap();
        assert_eq!((sheared.width(), sheared.height()), (3, 2));
        assert_eq!(sheared.pixel(0, 0), [1, 0, 0, 255]);
        assert_eq!(sheared.pixel(0, 1), [0, 0, 0, 0]);
        assert_eq!(sheared.pixel(1, 1), [3, 0, 0, 255]);
    }

    #[test]
    fn identity_perspective_is_unchanged_and_a_flat_quad_is_rejected() {
        let image = corners();
        let same = run(image.clone(), |stack| {
            stack.insert_below("perspective", Params::new());
        })
        .unwrap();
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());
        let err = run(image, |stack| {
            let mut params = Params::new();
            for key in ["top_left", "top_right", "bottom_right", "bottom_left"] {
                params.insert(key, json!([0.0, 0.0]));
            }
            stack.insert_below("perspective", params);
        })
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::ParamInvalid);
    }

    #[test]
    fn uniform_trim_keeps_one_pixel_and_round_corners_clear_the_corner() {
        let flat = Image::from_rgba8(2, 2, [7, 0, 0, 255].repeat(4)).unwrap();
        let mut stack = Stack::new();
        stack.insert_below("trim_uniform", Params::new());
        let trimmed = execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            flat,
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap();
        assert_eq!((trimmed.image.width(), trimmed.image.height()), (1, 1));
        assert_eq!(trimmed.image.pixel(0, 0), [7, 0, 0, 255]);
        assert!(!trimmed.warnings.is_empty());

        let image = Image::from_rgba8(16, 16, [0, 0, 0, 255].repeat(256)).unwrap();
        let rounded = run(image, |stack| {
            let mut params = Params::new();
            params.insert("radius", json!(6));
            stack.insert_below("round_px", params);
        })
        .unwrap();
        assert_eq!(rounded.pixel(0, 0)[3], 0);
        assert_eq!(rounded.pixel(8, 8)[3], 255);
    }
}
