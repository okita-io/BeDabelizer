//! Selections. Masks are 8-bit, 255 fully selected.
//!
//! Color distance is RGB, HSV, or Lab. Tolerance 0 is an exact match and 100
//! selects the whole image. Grow and shrink use Euclidean distance. Delete
//! sets alpha to `alpha × (1 − mask/255)`. Fill lerps toward the fill color by
//! `mask/255`. Connectivity for regions, holes, and specks is 4-connected.

use std::collections::VecDeque;

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Mask, Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(SelectColor));
    ops.push(Box::new(SelectShape(false)));
    ops.push(Box::new(SelectShape(true)));
    for kind in EllipseKind::ALL {
        ops.push(Box::new(SelectEllipse(kind)));
    }
    ops.push(Box::new(SelectTransparent));
    ops.push(Box::new(SelectBrightness));
    ops.push(Box::new(SelectChannel));
    ops.push(Box::new(SelectNone));
    for kind in [
        Edit::Invert,
        Edit::GrowPx,
        Edit::GrowPct,
        Edit::ShrinkPx,
        Edit::ShrinkPct,
        Edit::Soften,
        Edit::Sharpen,
        Edit::Smooth,
        Edit::Border,
        Edit::FillHoles,
        Edit::Specks,
        Edit::Largest,
        Edit::Opacity,
        Edit::Scale,
        Edit::Union,
        Edit::Intersect,
        Edit::Subtract,
    ] {
        ops.push(Box::new(MaskEdit(kind)));
    }
    ops.push(Box::new(DeleteSelected));
    ops.push(Box::new(FillSelected(false)));
    ops.push(Box::new(FillSelected(true)));
    ops.push(Box::new(MaskToAlpha));
    ops.push(Box::new(ShowSelection));
}

struct SelectColor;
struct SelectShape(bool);
struct SelectTransparent;
struct SelectBrightness;
struct SelectChannel;
struct SelectNone;
struct MaskEdit(Edit);
struct DeleteSelected;
struct FillSelected(bool);
struct MaskToAlpha;
struct ShowSelection;

#[derive(Clone, Copy)]
enum Edit {
    Invert,
    GrowPx,
    GrowPct,
    ShrinkPx,
    ShrinkPct,
    Soften,
    Sharpen,
    Smooth,
    Border,
    FillHoles,
    Specks,
    Largest,
    Opacity,
    Scale,
    Union,
    Intersect,
    Subtract,
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Selection, Backend::Native).family(family)
}

fn mask_out(spec: OpSpec) -> OpSpec {
    spec.output(Slot::required("mask", ValueKind::Mask))
}

fn mask_in(spec: OpSpec) -> OpSpec {
    spec.input(Slot::required("mask", ValueKind::Mask))
}

impl Operation for SelectColor {
    fn spec(&self) -> OpSpec {
        mask_out(spec("select_color_range", "Select color range", "select_color"))
            .input(Slot::required("color", ValueKind::Color))
            .input(Slot::optional("point", ValueKind::Point))
            .param(Param::choices("space", &["rgb", "hsv", "lab"], "rgb").label("Space"))
            .param(
                Param::percent("tolerance")
                    .default_num(0.0)
                    .limit(0.0, 100.0)
                    .label("Tolerance")
                    .help("0 selects an exact match. 100 selects every pixel."),
            )
            .param(
                Param::percent("softness")
                    .default_num(0.0)
                    .limit(0.0, 100.0)
                    .label("Softness")
                    .help("Mask falls from 255 to 0 across this band past the tolerance."),
            )
            .param(
                Param::bool("contiguous", false)
                    .label("Contiguous")
                    .help("With a point, keep the 4-connected region nearest that point. Without a point, the whole image is eligible."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let color = require_color(ctx, "color")?;
        let tolerance = ctx.f64("tolerance")?;
        let softness = ctx.f64("softness")?;
        let space = ctx.string("space")?;
        let point = match ctx.inputs.get("point") {
            Some(Value::Point { x, y }) => Some((*x, *y)),
            Some(_) => {
                return Err(EngineError::new(
                    ErrorCode::BindingBroken,
                    "the sampling point is not a point",
                ));
            }
            None => None,
        };
        let pixels = ctx.image.to_rgba8_vec();
        let width = ctx.image.width();
        let height = ctx.image.height();
        let mut data = Vec::with_capacity(pixels.len() / 4);
        for pixel in pixels.chunks_exact(4) {
            let distance = color_distance(pixel, color, &space);
            data.push(coverage(distance, tolerance, softness));
        }
        if ctx.bool("contiguous")?
            && let Some((x, y)) = point
        {
            let core: Vec<bool> = data.iter().map(|value| *value == 255).collect();
            let seed = nearest(width, height, &core, x, y);
            let keep = flood(width, height, &core, seed);
            for (value, on) in data.iter_mut().zip(keep) {
                if !on {
                    *value = 0;
                }
            }
        }
        ctx.produce("mask", Value::Mask(Mask::new(width, height, data)?));
        Ok(())
    }
}

fn coverage(distance: f64, tolerance: f64, softness: f64) -> u8 {
    if distance <= tolerance {
        255
    } else if softness <= 0.0 || distance >= tolerance + softness {
        0
    } else {
        ((1.0 - (distance - tolerance) / softness) * 255.0).round() as u8
    }
}

fn color_distance(pixel: &[u8], color: Rgba, space: &str) -> f64 {
    match space {
        "hsv" => hsv_distance(pixel, color),
        "lab" => lab_distance(pixel, color),
        _ => {
            let dr = f64::from(pixel[0].abs_diff(color.r));
            let dg = f64::from(pixel[1].abs_diff(color.g));
            let db = f64::from(pixel[2].abs_diff(color.b));
            (dr * dr + dg * dg + db * db).sqrt() / (255.0 * 3.0_f64.sqrt()) * 100.0
        }
    }
}

fn hsv_distance(pixel: &[u8], color: Rgba) -> f64 {
    let (h0, s0, v0) = hsv(pixel[0], pixel[1], pixel[2]);
    let (h1, s1, v1) = hsv(color.r, color.g, color.b);
    let mut hue = (h0 - h1).abs();
    if hue > 180.0 {
        hue = 360.0 - hue;
    }
    let dh = hue / 180.0;
    let ds = s0 - s1;
    let dv = v0 - v1;
    (dh * dh + ds * ds + dv * dv).sqrt() / 3.0_f64.sqrt() * 100.0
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

fn lab_distance(pixel: &[u8], color: Rgba) -> f64 {
    let (l0, a0, b0) = lab(pixel[0], pixel[1], pixel[2]);
    let (l1, a1, b1) = lab(color.r, color.g, color.b);
    let distance = ((l0 - l1).powi(2) + (a0 - a1).powi(2) + (b0 - b1).powi(2)).sqrt();
    (distance / 100.0 * 100.0).min(100.0)
}

fn lab(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let linear = |channel: u8| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(r), linear(g), linear(b));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

fn nearest(width: u32, height: u32, core: &[bool], x: f64, y: f64) -> Option<usize> {
    let mut best: Option<(i64, usize)> = None;
    for row in 0..height {
        for col in 0..width {
            let index = (row * width + col) as usize;
            if !core[index] {
                continue;
            }
            let dx = (f64::from(col) - x).round() as i64;
            let dy = (f64::from(row) - y).round() as i64;
            let score = dx * dx + dy * dy;
            if best.is_none_or(|(current, _)| score < current) {
                best = Some((score, index));
            }
        }
    }
    best.map(|(_, index)| index)
}

fn flood(width: u32, height: u32, core: &[bool], seed: Option<usize>) -> Vec<bool> {
    let mut keep = vec![false; core.len()];
    let Some(seed) = seed else {
        return keep;
    };
    let mut queue = VecDeque::from([seed]);
    keep[seed] = true;
    while let Some(index) = queue.pop_front() {
        let x = index as u32 % width;
        let y = index as u32 / width;
        for (nx, ny) in neighbors(x, y, width, height) {
            let next = (ny * width + nx) as usize;
            if core[next] && !keep[next] {
                keep[next] = true;
                queue.push_back(next);
            }
        }
    }
    keep
}

fn neighbors(x: u32, y: u32, width: u32, height: u32) -> impl Iterator<Item = (u32, u32)> {
    let mut next = Vec::new();
    if x > 0 {
        next.push((x - 1, y));
    }
    if x + 1 < width {
        next.push((x + 1, y));
    }
    if y > 0 {
        next.push((x, y - 1));
    }
    if y + 1 < height {
        next.push((x, y + 1));
    }
    next.into_iter()
}

impl Operation for SelectShape {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("select_ellipse", "Select box (ellipse)")
        } else {
            ("select_rect", "Select box (rectangle)")
        };
        let spec =
            mask_out(spec(id, name, "select_box")).input(Slot::required("rect", ValueKind::Rect));
        if !self.0 {
            return spec;
        }
        spec.param(
            Param::choices("units", &["pixels", "percent"], "pixels")
                .label("Units")
                .help("Pixels are on the image. Percent is of the image width and height."),
        )
        .param(
            Param::float("radius_x")
                .default_num(0.0)
                .limit(0.0, 100_000.0)
                .label("Radius X")
                .help("Horizontal radius. 0 uses half the box width."),
        )
        .param(
            Param::float("radius_y")
                .default_num(0.0)
                .limit(0.0, 100_000.0)
                .label("Radius Y")
                .help("Vertical radius. 0 uses half the box height."),
        )
        .param(
            Param::angle("angle").label("Rotation").help(
                "Degrees clockwise. 0 keeps the x radius horizontal and the y radius vertical.",
            ),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (x, y, w, h) = require_rect(ctx)?;
        let width = ctx.image.width();
        let height = ctx.image.height();
        let ellipse = self.0;
        let (rx, ry, sin, cos) = if ellipse {
            let percent = ctx.string("units")? == "percent";
            let mut rx = ctx.f64("radius_x")?;
            let mut ry = ctx.f64("radius_y")?;
            if percent {
                rx = rx / 100.0 * f64::from(width);
                ry = ry / 100.0 * f64::from(height);
            } else {
                // Pixel radii are full-size numbers. A preview proxy scales them here.
                rx *= ctx.scale;
                ry *= ctx.scale;
            }
            if rx <= 0.0 {
                rx = w / 2.0;
            }
            if ry <= 0.0 {
                ry = h / 2.0;
            }
            let (sin, cos) = ctx.f64("angle")?.to_radians().sin_cos();
            (rx, ry, sin, cos)
        } else {
            (0.0, 0.0, 0.0, 1.0)
        };
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let mut data = vec![0; (width * height) as usize];
        for row in 0..height {
            for col in 0..width {
                let inside = if ellipse {
                    if rx <= 0.0 || ry <= 0.0 {
                        false
                    } else {
                        let dx = f64::from(col) + 0.5 - cx;
                        let dy = f64::from(row) + 0.5 - cy;
                        let px = dx * cos + dy * sin;
                        let py = -dx * sin + dy * cos;
                        (px / rx) * (px / rx) + (py / ry) * (py / ry) <= 1.0
                    }
                } else {
                    let px = f64::from(col) + 0.5;
                    let py = f64::from(row) + 0.5;
                    px >= x && py >= y && px < x + w && py < y + h
                };
                if inside {
                    data[(row * width + col) as usize] = 255;
                }
            }
        }
        ctx.produce("mask", Value::Mask(Mask::new(width, height, data)?));
        Ok(())
    }
}

/// An ellipse around a center: pixel or percent radii, or a center taken from a point.
#[derive(Clone, Copy)]
enum EllipseKind {
    Pixels,
    Percent,
    PointPixels,
    PointPercent,
}

impl EllipseKind {
    const ALL: [Self; 4] = [
        Self::Pixels,
        Self::Percent,
        Self::PointPixels,
        Self::PointPercent,
    ];

    fn takes_point(self) -> bool {
        matches!(self, Self::PointPixels | Self::PointPercent)
    }

    fn percent(self) -> bool {
        matches!(self, Self::Percent | Self::PointPercent)
    }
}

struct SelectEllipse(EllipseKind);

impl Operation for SelectEllipse {
    fn spec(&self) -> OpSpec {
        let (id, name) = match self.0 {
            EllipseKind::Pixels => ("select_ellipse_px", "Select ellipse (pixels)"),
            EllipseKind::Percent => ("select_ellipse_pct", "Select ellipse (percent)"),
            EllipseKind::PointPixels => (
                "select_ellipse_point_px",
                "Select ellipse from point (pixels)",
            ),
            EllipseKind::PointPercent => (
                "select_ellipse_point_pct",
                "Select ellipse from point (percent)",
            ),
        };
        let mut spec = mask_out(self::spec(id, name, "select_ellipse"));
        if self.0.takes_point() {
            spec = spec.input(Slot::required("point", ValueKind::Point));
        } else if self.0.percent() {
            spec = spec.param(
                Param::point("point", [50.0, 50.0])
                    .label("Center")
                    .help("Center, as a percent of the width and height."),
            );
        } else {
            spec = spec.param(
                Param::point("point", [0.0, 0.0])
                    .pixels()
                    .label("Center")
                    .help("Center, in pixels."),
            );
        }
        let radii = if self.0.percent() {
            (
                Param::percent("radius_x")
                    .default_num(50.0)
                    .limit(0.0, 1000.0)
                    .label("Radius X")
                    .help("Horizontal radius as a percent of the width. 0 selects nothing."),
                Param::percent("radius_y")
                    .default_num(50.0)
                    .limit(0.0, 1000.0)
                    .label("Radius Y")
                    .help("Vertical radius as a percent of the height. 0 selects nothing."),
            )
        } else {
            (
                Param::int("radius_x")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Radius X")
                    .help("Horizontal radius in pixels. 0 selects nothing."),
                Param::int("radius_y")
                    .default_int(0)
                    .limit(0.0, 100_000.0)
                    .pixels()
                    .label("Radius Y")
                    .help("Vertical radius in pixels. 0 selects nothing."),
            )
        };
        spec.param(radii.0).param(radii.1).param(
            Param::angle("angle").label("Rotation").help(
                "Degrees clockwise. 0 keeps the x radius horizontal and the y radius vertical.",
            ),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = ctx.image.width();
        let height = ctx.image.height();
        let (cx, cy) = if self.0.takes_point() {
            require_point(ctx)?
        } else {
            let point = ctx.numbers("point", 2)?;
            (point[0], point[1])
        };
        let (mut rx, mut ry) = (ctx.f64("radius_x")?.max(0.0), ctx.f64("radius_y")?.max(0.0));
        let (mut cx, mut cy) = (cx, cy);
        if self.0.percent() {
            // A point parameter is a percent. A point from a line above is already in pixels.
            if !self.0.takes_point() {
                cx = cx / 100.0 * f64::from(width);
                cy = cy / 100.0 * f64::from(height);
            }
            rx = rx / 100.0 * f64::from(width);
            ry = ry / 100.0 * f64::from(height);
        }
        let angle = ctx.f64("angle")?.to_radians();
        let (sin, cos) = angle.sin_cos();
        let mut data = vec![0; (width * height) as usize];
        if rx > 0.0 && ry > 0.0 {
            for row in 0..height {
                for col in 0..width {
                    let dx = f64::from(col) + 0.5 - cx;
                    let dy = f64::from(row) + 0.5 - cy;
                    // Undo a clockwise rotation so the radii stay on x and y.
                    let x = dx * cos + dy * sin;
                    let y = -dx * sin + dy * cos;
                    if (x / rx) * (x / rx) + (y / ry) * (y / ry) <= 1.0 {
                        data[(row * width + col) as usize] = 255;
                    }
                }
            }
        }
        ctx.produce("mask", Value::Mask(Mask::new(width, height, data)?));
        Ok(())
    }
}

impl Operation for SelectNone {
    fn spec(&self) -> OpSpec {
        mask_out(spec("select_none", "Select none", "select_none"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let width = ctx.image.width();
        let height = ctx.image.height();
        ctx.produce(
            "mask",
            Value::Mask(Mask::new(
                width,
                height,
                vec![0; (width * height) as usize],
            )?),
        );
        Ok(())
    }
}

impl Operation for SelectTransparent {
    fn spec(&self) -> OpSpec {
        mask_out(spec(
            "select_transparent",
            "Select transparent",
            "select_transparent",
        ))
        .param(
            Param::int("threshold")
                .default_int(0)
                .limit(0.0, 255.0)
                .label("Threshold")
                .help("Selects pixels whose alpha is less than or equal to this value."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let threshold = u8::try_from(ctx.i64("threshold")?.clamp(0, 255)).unwrap_or(255);
        let pixels = ctx.image.to_rgba8_vec();
        let data = pixels
            .chunks_exact(4)
            .map(|pixel| if pixel[3] <= threshold { 255 } else { 0 })
            .collect();
        ctx.produce(
            "mask",
            Value::Mask(Mask::new(ctx.image.width(), ctx.image.height(), data)?),
        );
        Ok(())
    }
}

impl Operation for SelectBrightness {
    fn spec(&self) -> OpSpec {
        mask_out(spec(
            "select_brightness",
            "Select by brightness",
            "select_brightness",
        ))
        .param(
            Param::range("range", [0.0, 100.0])
                .label("Range")
                .help("Inclusive range of Rec. 709 linear luma, as a percent."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let range = ctx.numbers("range", 2)?;
        let data = ctx
            .image
            .to_rgba8_vec()
            .chunks_exact(4)
            .map(|pixel| {
                let luma = (0.2126 * linear(pixel[0])
                    + 0.7152 * linear(pixel[1])
                    + 0.0722 * linear(pixel[2]))
                    * 100.0;
                if luma >= range[0] && luma <= range[1] {
                    255
                } else {
                    0
                }
            })
            .collect();
        ctx.produce(
            "mask",
            Value::Mask(Mask::new(ctx.image.width(), ctx.image.height(), data)?),
        );
        Ok(())
    }
}

fn linear(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

impl Operation for SelectChannel {
    fn spec(&self) -> OpSpec {
        mask_out(spec(
            "select_channel",
            "Select by channel",
            "select_channel",
        ))
        .param(
            Param::choices(
                "channel",
                &["red", "green", "blue", "alpha", "hue", "saturation"],
                "red",
            )
            .label("Channel"),
        )
        .param(
            Param::range("range", [0.0, 100.0])
                .label("Range")
                .help("Inclusive percent of the channel. Hue is a percent of the wheel."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let channel = ctx.string("channel")?;
        let range = ctx.numbers("range", 2)?;
        let data = ctx
            .image
            .to_rgba8_vec()
            .chunks_exact(4)
            .map(|pixel| {
                let value = channel_percent(pixel, &channel);
                if value >= range[0] && value <= range[1] {
                    255
                } else {
                    0
                }
            })
            .collect();
        ctx.produce(
            "mask",
            Value::Mask(Mask::new(ctx.image.width(), ctx.image.height(), data)?),
        );
        Ok(())
    }
}

fn channel_percent(pixel: &[u8], channel: &str) -> f64 {
    match channel {
        "green" => f64::from(pixel[1]) / 255.0 * 100.0,
        "blue" => f64::from(pixel[2]) / 255.0 * 100.0,
        "alpha" => f64::from(pixel[3]) / 255.0 * 100.0,
        "hue" => hsv(pixel[0], pixel[1], pixel[2]).0 / 360.0 * 100.0,
        "saturation" => hsv(pixel[0], pixel[1], pixel[2]).1 * 100.0,
        _ => f64::from(pixel[0]) / 255.0 * 100.0,
    }
}

impl Operation for MaskEdit {
    fn spec(&self) -> OpSpec {
        let (id, name, family) = match self.0 {
            Edit::Invert => ("sel_invert", "Invert selection", "sel_invert"),
            Edit::GrowPx => ("sel_grow_px", "Grow selection (pixels)", "sel_grow"),
            Edit::GrowPct => ("sel_grow_pct", "Grow selection (percent)", "sel_grow"),
            Edit::ShrinkPx => ("sel_shrink_px", "Shrink selection (pixels)", "sel_shrink"),
            Edit::ShrinkPct => ("sel_shrink_pct", "Shrink selection (percent)", "sel_shrink"),
            Edit::Soften => ("sel_soften", "Soften selection", "sel_edge"),
            Edit::Sharpen => ("sel_sharpen", "Sharpen selection", "sel_edge"),
            Edit::Smooth => ("sel_smooth", "Smooth selection", "sel_edge"),
            Edit::Border => ("sel_border", "Border selection", "sel_border"),
            Edit::FillHoles => ("sel_fill_holes", "Fill holes", "sel_clean"),
            Edit::Specks => ("sel_remove_specks", "Remove specks", "sel_clean"),
            Edit::Largest => ("sel_keep_largest", "Keep largest region", "sel_clean"),
            Edit::Opacity => ("sel_opacity", "Selection opacity", "sel_opacity"),
            Edit::Scale => ("sel_scale", "Scale selection", "sel_scale"),
            Edit::Union => ("sel_union", "Combine selections (union)", "sel_combine"),
            Edit::Intersect => (
                "sel_intersect",
                "Combine selections (intersect)",
                "sel_combine",
            ),
            Edit::Subtract => (
                "sel_subtract",
                "Combine selections (subtract)",
                "sel_combine",
            ),
        };
        let mut spec = mask_out(mask_in(spec(id, name, family)));
        spec = match self.0 {
            Edit::GrowPx | Edit::ShrinkPx => spec.param(
                Param::float("radius").default_num(0.0).limit(0.0, 10_000.0).pixels().label("Radius").help(
                    "Euclidean radius in pixels. 0 is unchanged. A single pixel grows into a disc.",
                ),
            ),
            Edit::GrowPct | Edit::ShrinkPct => spec.param(
                Param::percent("radius").default_num(0.0).limit(0.0, 100.0).label("Radius").help(
                    "Radius as a percent of the shorter side.",
                ),
            ),
            Edit::Soften | Edit::Smooth => spec.param(
                Param::float("radius").default_num(0.0).limit(0.0, 1_000.0).pixels().label("Radius").help(
                    "0 is unchanged. Soften is a Gaussian blur. Smooth is a circular majority.",
                ),
            ),
            Edit::Sharpen => spec.param(
                Param::int("threshold").default_int(128).limit(0.0, 255.0).label("Threshold").help(
                    "Values below the threshold become 0. Values at or above it become 255.",
                ),
            ),
            Edit::Border => spec.param(
                Param::int("width").default_int(1).limit(0.0, 10_000.0).pixels().label("Width").help(
                    "Ring width in pixels. The interior is cleared. 0 is unchanged.",
                ),
            ),
            Edit::FillHoles | Edit::Specks => spec.param(
                Param::int("max").default_int(0).limit(0.0, 1_000_000.0).pixel_area().label("Max size").help(
                    "4-connected regions of this many pixels or fewer. 0 changes nothing. A tie for the largest region keeps the first in scan order.",
                ),
            ),
            Edit::Opacity => spec.param(
                Param::percent("opacity").default_num(100.0).limit(0.0, 100.0).label("Opacity").help(
                    "100 is unchanged. 0 clears the selection.",
                ),
            ),
            Edit::Scale => spec
                .param(
                    Param::percent("percent")
                        .default_num(100.0)
                        .limit(1.0, 1000.0)
                        .label("Percent")
                        .help(
                            "100 is unchanged. Above 100 enlarges the selection around the anchor. Below 100 shrinks it toward the anchor. Pixels that land outside the canvas are cleared. Sampling is nearest, matching Scale.",
                        ),
                )
                .param(
                    Param::choices(
                        "anchor",
                        &[
                            "selection",
                            "top_left",
                            "top",
                            "top_right",
                            "left",
                            "center",
                            "right",
                            "bottom_left",
                            "bottom",
                            "bottom_right",
                        ],
                        "selection",
                    )
                    .label("Anchor")
                    .help(
                        "The pixel that stays put. \"selection\" is the center of the selected bounds. The other choices are canvas anchors.",
                    ),
                ),
            Edit::Union | Edit::Intersect | Edit::Subtract => spec.input(Slot::required("other", ValueKind::Mask)),
            Edit::Invert | Edit::Largest => spec,
        };
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = require_mask(ctx, "mask")?;
        if matches!(self.0, Edit::Union | Edit::Intersect | Edit::Subtract) {
            let other = require_mask(ctx, "other")?;
            if mask.width != other.width || mask.height != other.height {
                return Err(EngineError::new(
                    ErrorCode::MaskStale,
                    "the two masks have different sizes",
                ));
            }
            let data = mask
                .data
                .iter()
                .zip(&other.data)
                .map(|(a, b)| match self.0 {
                    Edit::Union => *a.max(b),
                    Edit::Intersect => *a.min(b),
                    _ => a.saturating_sub(*b),
                })
                .collect();
            ctx.produce(
                "mask",
                Value::Mask(Mask::new(mask.width, mask.height, data)?),
            );
            return Ok(());
        }
        let width = mask.width;
        let height = mask.height;
        let data = match self.0 {
            Edit::Invert => mask.data.iter().map(|value| 255 - value).collect(),
            Edit::GrowPx | Edit::ShrinkPx | Edit::GrowPct | Edit::ShrinkPct => {
                let mut radius = ctx.f64("radius")?;
                if matches!(self.0, Edit::GrowPct | Edit::ShrinkPct) {
                    radius = radius / 100.0 * f64::from(width.min(height));
                }
                let shrink = matches!(self.0, Edit::ShrinkPx | Edit::ShrinkPct);
                distance_edit(&mask.data, width, height, radius, shrink)
            }
            Edit::Soften => blur(&mask.data, width, height, ctx.f64("radius")?),
            Edit::Sharpen => {
                let threshold = u8::try_from(ctx.i64("threshold")?.clamp(0, 255)).unwrap_or(128);
                mask.data
                    .iter()
                    .map(|value| if *value >= threshold { 255 } else { 0 })
                    .collect()
            }
            Edit::Smooth => smooth(&mask.data, width, height, ctx.f64("radius")?),
            Edit::Border => border(&mask.data, width, height, ctx.i64("width")?.max(0) as u32),
            Edit::FillHoles => {
                fill_holes(&mask.data, width, height, ctx.i64("max")?.max(0) as usize)
            }
            Edit::Specks => {
                remove_specks(&mask.data, width, height, ctx.i64("max")?.max(0) as usize)
            }
            Edit::Largest => keep_largest(&mask.data, width, height),
            Edit::Opacity => {
                let scale = ctx.f64("opacity")? / 100.0;
                mask.data
                    .iter()
                    .map(|value| (f64::from(*value) * scale).round().clamp(0.0, 255.0) as u8)
                    .collect()
            }
            Edit::Scale => {
                let percent = ctx.f64("percent")?;
                if percent <= 0.0 {
                    return Err(EngineError::param("percent", "must be greater than zero"));
                }
                let anchor = scale_anchor(&mask.data, width, height, &ctx.string("anchor")?)?;
                scale_mask(&mask.data, width, height, percent, anchor)
            }
            Edit::Union | Edit::Intersect | Edit::Subtract => unreachable!(),
        };
        ctx.produce("mask", Value::Mask(Mask::new(width, height, data)?));
        Ok(())
    }
}

/// Nearest-neighbor resample around the continuous point `anchor`. The canvas stays the
/// same size. Uses the same mapping as image Scale, so the two line up.
fn scale_mask(data: &[u8], width: u32, height: u32, percent: f64, anchor: (f64, f64)) -> Vec<u8> {
    use crate::ops::scale_source;
    if (percent - 100.0).abs() < f64::EPSILON {
        return data.to_vec();
    }
    let (ax, ay) = anchor;
    let factor = 100.0 / percent;
    let columns: Vec<Option<u32>> = (0..width)
        .map(|x| scale_source(x, ax, factor, width))
        .collect();
    let mut out = vec![0; data.len()];
    for y in 0..height {
        let Some(sy) = scale_source(y, ay, factor, height) else {
            continue;
        };
        let row = (y * width) as usize;
        let source = (sy * width) as usize;
        for (x, sx) in columns.iter().enumerate() {
            if let Some(sx) = sx {
                out[row + x] = data[source + *sx as usize];
            }
        }
    }
    out
}

fn scale_anchor(data: &[u8], width: u32, height: u32, name: &str) -> Result<(f64, f64)> {
    if name == "selection" {
        return Ok(selection_anchor(data, width, height));
    }
    crate::ops::Anchor::parse(name).map(|anchor| anchor.point(width, height))
}

/// Exact center of the selected bounds. Pixels at half strength or more count, so the
/// faint edge of a softened selection does not move it. A mask with no such pixel uses
/// any selected pixel, and an empty mask uses the canvas center.
fn selection_anchor(data: &[u8], width: u32, height: u32) -> (f64, f64) {
    let bounds = |threshold: u8| {
        let mut found: Option<(u32, u32, u32, u32)> = None;
        for y in 0..height {
            for x in 0..width {
                if data[(y * width + x) as usize] < threshold {
                    continue;
                }
                found = Some(match found {
                    None => (x, y, x, y),
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                });
            }
        }
        found
    };
    match bounds(128).or_else(|| bounds(1)) {
        Some((x0, y0, x1, y1)) => (f64::from(x0 + x1 + 1) / 2.0, f64::from(y0 + y1 + 1) / 2.0),
        None => crate::ops::Anchor::Center.point(width, height),
    }
}

fn distance_edit(data: &[u8], width: u32, height: u32, radius: f64, shrink: bool) -> Vec<u8> {
    if radius <= 0.0 {
        return data.to_vec();
    }
    let rad = radius.ceil() as i32;
    let mut out = vec![if shrink { 255 } else { 0 }; data.len()];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut extreme = if shrink { 255 } else { 0 };
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    if f64::from(dx * dx + dy * dy).sqrt() > radius {
                        continue;
                    }
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        if shrink {
                            extreme = 0;
                        }
                        continue;
                    }
                    let sample = data[(ny as u32 * width + nx as u32) as usize];
                    extreme = if shrink {
                        extreme.min(sample)
                    } else {
                        extreme.max(sample)
                    };
                }
            }
            out[(y as u32 * width + x as u32) as usize] = extreme;
        }
    }
    out
}

fn blur(data: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    if radius <= 0.0 {
        return data.to_vec();
    }
    let sigma = radius;
    let rad = (3.0 * sigma).ceil() as i32;
    let kernel: Vec<f64> = (-rad..=rad)
        .map(|offset| (-f64::from(offset * offset) / (2.0 * sigma * sigma)).exp())
        .collect();
    let scale = kernel.iter().sum::<f64>();
    let mut horizontal = vec![0.0; data.len()];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut sum = 0.0;
            for (index, weight) in kernel.iter().enumerate() {
                let sample = (x + index as i32 - rad).clamp(0, width as i32 - 1);
                sum += f64::from(data[(y as u32 * width + sample as u32) as usize]) * weight;
            }
            horizontal[(y as u32 * width + x as u32) as usize] = sum / scale;
        }
    }
    let mut out = vec![0; data.len()];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut sum = 0.0;
            for (index, weight) in kernel.iter().enumerate() {
                let sample = (y + index as i32 - rad).clamp(0, height as i32 - 1);
                sum += horizontal[(sample as u32 * width + x as u32) as usize] * weight;
            }
            out[(y as u32 * width + x as u32) as usize] =
                (sum / scale).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn smooth(data: &[u8], width: u32, height: u32, radius: f64) -> Vec<u8> {
    if radius <= 0.0 {
        return data.to_vec();
    }
    let rad = radius.ceil() as i32;
    let mut out = vec![0; data.len()];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let mut on = 0;
            let mut count = 0;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    if f64::from(dx * dx + dy * dy).sqrt() > radius {
                        continue;
                    }
                    let nx = (x + dx).clamp(0, width as i32 - 1);
                    let ny = (y + dy).clamp(0, height as i32 - 1);
                    count += 1;
                    if data[(ny as u32 * width + nx as u32) as usize] >= 128 {
                        on += 1;
                    }
                }
            }
            out[(y as u32 * width + x as u32) as usize] = if on * 2 >= count { 255 } else { 0 };
        }
    }
    out
}

fn border(data: &[u8], width: u32, height: u32, ring: u32) -> Vec<u8> {
    if ring == 0 {
        return data.to_vec();
    }
    let mut out = vec![0; data.len()];
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            if data[index] == 0 {
                continue;
            }
            let mut edge = false;
            for dy in 0..=ring as i32 {
                for dx in 0..=ring as i32 {
                    if dx.max(dy) == 0 || dx.max(dy) > ring as i32 {
                        continue;
                    }
                    for (sx, sy) in [
                        (x as i32 - dx, y as i32 - dy),
                        (x as i32 + dx, y as i32 + dy),
                    ] {
                        if sx < 0
                            || sy < 0
                            || sx >= width as i32
                            || sy >= height as i32
                            || data[(sy as u32 * width + sx as u32) as usize] == 0
                        {
                            edge = true;
                        }
                    }
                }
            }
            if edge {
                out[index] = data[index];
            }
        }
    }
    out
}

fn components(data: &[u8], width: u32, height: u32, selected: bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; data.len()];
    let mut groups = Vec::new();
    for index in 0..data.len() {
        let on = if selected {
            data[index] > 0
        } else {
            data[index] == 0
        };
        if seen[index] || !on {
            continue;
        }
        let mut group = Vec::new();
        let mut queue = VecDeque::from([index]);
        seen[index] = true;
        while let Some(current) = queue.pop_front() {
            group.push(current);
            let x = current as u32 % width;
            let y = current as u32 / width;
            for (nx, ny) in neighbors(x, y, width, height) {
                let next = (ny * width + nx) as usize;
                let next_on = if selected {
                    data[next] > 0
                } else {
                    data[next] == 0
                };
                if next_on && !seen[next] {
                    seen[next] = true;
                    queue.push_back(next);
                }
            }
        }
        groups.push(group);
    }
    groups
}

fn fill_holes(data: &[u8], width: u32, height: u32, max: usize) -> Vec<u8> {
    let mut out = data.to_vec();
    for group in components(data, width, height, false) {
        let touches = group.iter().any(|index| {
            let x = *index as u32 % width;
            let y = *index as u32 / width;
            x == 0 || y == 0 || x + 1 == width || y + 1 == height
        });
        if !touches && group.len() <= max {
            for index in group {
                out[index] = 255;
            }
        }
    }
    out
}

fn remove_specks(data: &[u8], width: u32, height: u32, max: usize) -> Vec<u8> {
    let mut out = data.to_vec();
    for group in components(data, width, height, true) {
        if group.len() <= max {
            for index in group {
                out[index] = 0;
            }
        }
    }
    out
}

fn keep_largest(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let groups = components(data, width, height, true);
    let Some(best) = groups.iter().reduce(|best, group| {
        if group.len() > best.len() {
            group
        } else {
            best
        }
    }) else {
        return data.to_vec();
    };
    // Components are discovered in scan order, and a tie keeps the earlier one.
    let mut out = vec![0; data.len()];
    for index in best {
        out[*index] = data[*index];
    }
    out
}

impl Operation for DeleteSelected {
    fn spec(&self) -> OpSpec {
        spec("delete_selected", "Delete selected", "delete_selected")
            .input(Slot::required("mask", ValueKind::Mask))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = require_mask(ctx, "mask")?;
        same_size(mask, ctx.image)?;
        let pixels = ctx.image.to_rgba8_vec();
        let mut out = pixels;
        for (pixel, value) in out.chunks_exact_mut(4).zip(&mask.data) {
            let keep = 1.0 - f64::from(*value) / 255.0;
            pixel[3] = (f64::from(pixel[3]) * keep).round().clamp(0.0, 255.0) as u8;
        }
        *ctx.image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), out)?;
        Ok(())
    }
}

impl Operation for FillSelected {
    fn spec(&self) -> OpSpec {
        if self.0 {
            spec("fill_selected_gradient", "Fill selected (gradient)", "fill_selected")
                .input(Slot::required("mask", ValueKind::Mask))
                .param(Param::color("from", [0, 0, 0, 255]).label("From"))
                .param(Param::color("to", [255, 255, 255, 255]).label("To"))
                .param(Param::angle("angle").default_num(0.0).label("Angle").help(
                    "0 runs left to right. The result is the original lerped toward the gradient by mask/255.",
                ))
        } else {
            spec(
                "fill_selected_color",
                "Fill selected (color)",
                "fill_selected",
            )
            .input(Slot::required("mask", ValueKind::Mask))
            .input(Slot::required("color", ValueKind::Color))
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = require_mask(ctx, "mask")?;
        same_size(mask, ctx.image)?;
        let width = ctx.image.width();
        let pixels = ctx.image.to_rgba8_vec();
        let mut out = pixels;
        let gradient = self.0;
        let solid = if gradient {
            Rgba::new(0, 0, 0, 255)
        } else {
            require_color(ctx, "color")?
        };
        let from = if gradient { ctx.color("from")? } else { solid };
        let to = if gradient { ctx.color("to")? } else { solid };
        let angle = if gradient {
            ctx.f64("angle")?.to_radians()
        } else {
            0.0
        };
        for (index, pixel) in out.chunks_exact_mut(4).enumerate() {
            let t = f64::from(mask.data[index]) / 255.0;
            let fill = if gradient {
                let x = index as u32 % width;
                let y = index as u32 / width;
                let along = f64::from(x) * angle.cos() + f64::from(y) * angle.sin();
                let span = f64::from(width.saturating_sub(1)).max(1.0);
                let mix = (along / span).clamp(0.0, 1.0);
                mix_color(from, to, mix)
            } else {
                solid
            };
            for (channel, sample) in pixel.iter_mut().enumerate() {
                let end = f64::from(fill.channel(channel));
                *sample = (f64::from(*sample) + (end - f64::from(*sample)) * t)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        *ctx.image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), out)?;
        Ok(())
    }
}

fn mix_color(from: Rgba, to: Rgba, t: f64) -> Rgba {
    let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    Rgba::new(
        mix(from.r, to.r),
        mix(from.g, to.g),
        mix(from.b, to.b),
        mix(from.a, to.a),
    )
}

impl Operation for MaskToAlpha {
    fn spec(&self) -> OpSpec {
        spec("mask_to_alpha", "Mask to alpha", "mask_to_alpha")
            .input(Slot::required("mask", ValueKind::Mask))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = require_mask(ctx, "mask")?;
        same_size(mask, ctx.image)?;
        let mut pixels = ctx.image.to_rgba8_vec();
        for (pixel, value) in pixels.chunks_exact_mut(4).zip(&mask.data) {
            pixel[3] = *value;
        }
        *ctx.image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), pixels)?;
        Ok(())
    }
}

impl Operation for ShowSelection {
    fn spec(&self) -> OpSpec {
        spec("show_selection", "Show selection", "show_selection")
            .input(Slot::required("mask", ValueKind::Mask))
            .param(Param::choices("mode", &["overlay", "black_and_white"], "overlay").label("Mode").help(
                "Overlay tints selected pixels red by half the mask strength. Black and white replaces the image with the mask.",
            ))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let mask = require_mask(ctx, "mask")?;
        same_size(mask, ctx.image)?;
        let mode = ctx.string("mode")?;
        let mut pixels = ctx.image.to_rgba8_vec();
        for (pixel, value) in pixels.chunks_exact_mut(4).zip(&mask.data) {
            if mode == "black_and_white" {
                pixel[0] = *value;
                pixel[1] = *value;
                pixel[2] = *value;
                pixel[3] = 255;
            } else {
                let t = f64::from(*value) / 255.0 * 0.5;
                pixel[0] = (f64::from(pixel[0]) + (255.0 - f64::from(pixel[0])) * t).round() as u8;
                pixel[1] = (f64::from(pixel[1]) * (1.0 - t)).round() as u8;
                pixel[2] = (f64::from(pixel[2]) * (1.0 - t)).round() as u8;
            }
        }
        *ctx.image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), pixels)?;
        Ok(())
    }
}

fn require_mask<'a>(ctx: &'a Ctx<'_>, slot: &str) -> Result<&'a Mask> {
    match ctx.inputs.get(slot) {
        Some(Value::Mask(mask)) => Ok(mask),
        Some(_) => Err(EngineError::new(
            ErrorCode::BindingBroken,
            format!("{slot} is not a mask"),
        )),
        None => Err(EngineError::new(
            ErrorCode::NoProducer,
            format!("{slot} needs a mask from a line above"),
        )),
    }
}

fn require_color(ctx: &Ctx<'_>, slot: &str) -> Result<Rgba> {
    match ctx.inputs.get(slot) {
        Some(Value::Color(color)) => Ok(*color),
        Some(_) => Err(EngineError::new(
            ErrorCode::BindingBroken,
            format!("{slot} is not a color"),
        )),
        None => Err(EngineError::new(
            ErrorCode::NoProducer,
            format!("{slot} needs a color from a line above"),
        )),
    }
}

fn require_point(ctx: &Ctx<'_>) -> Result<(f64, f64)> {
    match ctx.inputs.get("point") {
        Some(Value::Point { x, y }) => Ok((*x, *y)),
        Some(_) => Err(EngineError::new(
            ErrorCode::BindingBroken,
            "the center is not a point",
        )),
        None => Err(EngineError::new(
            ErrorCode::NoProducer,
            "the center needs a point from a line above",
        )),
    }
}

fn require_rect(ctx: &Ctx<'_>) -> Result<(f64, f64, f64, f64)> {
    match ctx.inputs.get("rect") {
        Some(Value::Rect {
            x,
            y,
            width,
            height,
        }) => Ok((*x, *y, *width, *height)),
        Some(_) => Err(EngineError::new(
            ErrorCode::BindingBroken,
            "the box is not a rect",
        )),
        None => Err(EngineError::new(
            ErrorCode::NoProducer,
            "the box needs a rect from a line above",
        )),
    }
}

fn same_size(mask: &Mask, image: &Image) -> Result<()> {
    if mask.is_stale(image.width(), image.height()) {
        Err(EngineError::new(
            ErrorCode::MaskStale,
            "the mask was built for a different image size",
        ))
    } else {
        Ok(())
    }
}

trait Channel {
    fn channel(self, index: usize) -> u8;
}

impl Channel for Rgba {
    fn channel(self, index: usize) -> u8 {
        [self.r, self.g, self.b, self.a][index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::CancelToken;
    use crate::ops::builtin_registry;
    use crate::output::OutputState;
    use crate::params::Params;
    use crate::pipeline::{Produced, RunState, SourceInfo, execute, run_lines};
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

    fn capture(image: Image, build: impl FnOnce(&mut Stack)) -> Produced {
        let mut stack = Stack::new();
        build(&mut stack);
        let registry = builtin_registry();
        let mut image = image;
        let mut produced = Produced::new();
        let mut output = OutputState::default();
        let mut saves = Vec::new();
        let alerted = stack
            .alerts(&registry, &Backends::native_only())
            .into_iter()
            .map(|alert| alert.line_id)
            .collect();
        run_lines(
            &stack,
            &registry,
            &alerted,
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
        produced
    }

    fn masks(produced: &Produced) -> Vec<Mask> {
        produced
            .values()
            .filter_map(|slots| match slots.get("mask") {
                Some(Value::Mask(mask)) => Some(mask.clone()),
                _ => None,
            })
            .collect()
    }

    fn color_line(stack: &mut Stack, color: [u8; 4]) {
        let mut params = Params::new();
        params.insert(
            "color",
            json!(format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])),
        );
        stack.insert_below("color_preset", params);
    }

    #[test]
    fn tolerance_zero_is_exact_and_contiguous_skips_a_disconnected_region() {
        let image = Image::from_rgba8(
            5,
            1,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 255,
            ],
        )
        .unwrap();
        let produced = capture(image, |stack| {
            color_line(stack, [255, 0, 0, 255]);
            let mut exact = Params::new();
            exact.insert("space", json!("rgb"));
            exact.insert("tolerance", json!(0));
            stack.insert_below("select_color_range", exact);
            let mut all = Params::new();
            all.insert("tolerance", json!(100));
            stack.insert_below("select_color_range", all);
            let mut point = Params::new();
            point.insert("point", json!([0, 0]));
            stack.insert_below("point", point);
            let mut region = Params::new();
            region.insert("tolerance", json!(0));
            region.insert("contiguous", json!(true));
            stack.insert_below("select_color_range", region);
        });
        let found = masks(&produced);
        assert_eq!(found[0].data, vec![255, 0, 0, 0, 255]);
        assert!(found[1].data.iter().all(|value| *value == 255));
        assert_eq!(found[2].data, vec![255, 0, 0, 0, 0]);
        let near = hsv_distance(&[255, 0, 1], Rgba::new(255, 0, 0, 255));
        let far = hsv_distance(&[0, 255, 0], Rgba::new(255, 0, 0, 255));
        assert!(near < 5.0 && far > 20.0);
    }

    #[test]
    fn grow_makes_a_disc_and_shrink_then_grow_does_not_enlarge() {
        let image = Image::from_rgba8(5, 5, [0, 0, 0, 255].repeat(25)).unwrap();
        let produced = capture(image, |stack| {
            color_line(stack, [255, 0, 0, 255]);
            let mut rect = Params::new();
            rect.insert("rect", json!([2, 2, 1, 1]));
            stack.insert_below("rect", rect);
            stack.insert_below("select_rect", Params::new());
            let mut grow = Params::new();
            grow.insert("radius", json!(2));
            stack.insert_below("sel_grow_px", grow);
        });
        let disc = &masks(&produced)[1];
        assert_eq!(disc.data[(2 * 5 + 2) as usize], 255);
        assert_eq!(disc.data[(2 * 5 + 4) as usize], 255);
        assert_eq!(disc.data[0], 0);
        let original = vec![255, 0, 0, 0];
        let shrunk = distance_edit(&original, 4, 1, 1.0, true);
        let opened = distance_edit(&shrunk, 4, 1, 1.0, false);
        assert!(opened.iter().sum::<u8>() <= original.iter().sum::<u8>());
    }

    #[test]
    fn scale_keeps_the_canvas_and_grows_around_the_selection() {
        let image = Image::from_rgba8(4, 1, [0, 0, 0, 255].repeat(4)).unwrap();
        let produced = capture(image, |stack| {
            let mut rect = Params::new();
            rect.insert("rect", json!([1, 0, 1, 1]));
            stack.insert_below("rect", rect);
            stack.insert_below("select_rect", Params::new());
            let mut same = Params::new();
            same.insert("percent", json!(100));
            stack.insert_below("sel_scale", same);
            let mut bigger = Params::new();
            bigger.insert("percent", json!(200));
            stack.insert_below("sel_scale", bigger);
            let mut from_right = Params::new();
            from_right.insert("percent", json!(25));
            from_right.insert("anchor", json!("bottom_right"));
            stack.insert_below("sel_scale", from_right);
        });
        let found = masks(&produced);
        assert_eq!(found[0].width, 4);
        assert_eq!(found[1].data, vec![0, 255, 0, 0]);
        // 200% of one pixel, kept centered on it: it cannot be two pixels and stay
        // centered, so the boundary samples round toward the anchor.
        assert_eq!(found[2].data, vec![255, 255, 255, 0]);
        // A strong shrink toward the bottom-right corner leaves nothing a pixel center hits.
        assert_eq!(found[3].data, vec![0, 0, 0, 0]);

        // An even-width selection stays centered at any size.
        let row = |lo: usize, hi: usize| -> Vec<u8> {
            (0..12)
                .map(|x| if (lo..=hi).contains(&x) { 255 } else { 0 })
                .collect()
        };
        let four = row(4, 7);
        let anchor = selection_anchor(&four, 12, 1);
        assert_eq!(anchor, (6.0, 0.5));
        assert_eq!(scale_mask(&four, 12, 1, 200.0, anchor), row(2, 9));
        assert_eq!(scale_mask(&four, 12, 1, 300.0, anchor), row(0, 11));
        assert_eq!(scale_mask(&four, 12, 1, 50.0, anchor), row(5, 6));
        assert_eq!(
            scale_mask(&four, 12, 1, 100.0, anchor),
            four,
            "100 percent is identity"
        );

        // The faint edge of a softened selection does not move the anchor.
        let mut soft = four.clone();
        soft[0] = 10;
        assert_eq!(selection_anchor(&soft, 12, 1), (6.0, 0.5));
        assert_eq!(selection_anchor(&[0, 10, 0], 3, 1), (1.5, 0.5));
        assert_eq!(selection_anchor(&[0; 4], 2, 2), (1.0, 1.0));

        // From the top-left corner, every pixel doubles, the corner one included.
        let corner = scale_mask(&row(0, 1), 12, 1, 200.0, (0.0, 0.0));
        assert_eq!(corner, row(0, 3));
    }

    #[test]
    fn delete_and_fill_follow_the_mask_and_a_missing_mask_alerts() {
        let image = Image::from_rgba8(1, 1, vec![0, 0, 0, 255]).unwrap();
        let mut stack = Stack::new();
        color_line(&mut stack, [255, 255, 255, 255]);
        let mut rect = Params::new();
        rect.insert("rect", json!([0, 0, 1, 1]));
        stack.insert_below("rect", rect);
        stack.insert_below("select_rect", Params::new());
        let mut opacity = Params::new();
        opacity.insert("opacity", json!(128.0 / 255.0 * 100.0));
        stack.insert_below("sel_opacity", opacity.clone());
        stack.insert_below("fill_selected_color", Params::new());
        let filled = execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            image.clone(),
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap()
        .image;
        assert_eq!(filled.pixel(0, 0)[0], 128);

        let mut deleted = Stack::new();
        let mut rect = Params::new();
        rect.insert("rect", json!([0, 0, 1, 1]));
        deleted.insert_below("rect", rect);
        deleted.insert_below("select_rect", Params::new());
        deleted.insert_below("sel_opacity", opacity);
        deleted.insert_below("delete_selected", Params::new());
        let result = execute(
            &deleted,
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
        .image;
        assert_eq!(result.pixel(0, 0)[3], 127);

        let mut bare = Stack::new();
        bare.insert_below("delete_selected", Params::new());
        assert!(
            bare.alerts(&builtin_registry(), &Backends::native_only())
                .iter()
                .any(|alert| alert.code == ErrorCode::NoProducer)
        );
    }

    #[test]
    fn border_opacity_and_combine_follow_their_rules() {
        let square = vec![255u8; 9];
        let ring = border(&square, 3, 3, 1);
        assert_eq!(ring[4], 0);
        assert_eq!(ring[0], 255);

        let image = Image::from_rgba8(2, 1, [0, 0, 0, 255].repeat(2)).unwrap();
        let stack = Stack::from_json(
            r#"{
                "version": 1,
                "lines": [
                    {"id": "r1", "fn": "rect", "params": {"rect": [0, 0, 1, 1]}},
                    {"id": "m1", "fn": "select_rect", "inputs": {"rect": "r1"}},
                    {"id": "r2", "fn": "rect", "params": {"rect": [1, 0, 1, 1]}},
                    {"id": "m2", "fn": "select_rect", "inputs": {"rect": "r2"}},
                    {"id": "u", "fn": "sel_union", "inputs": {"mask": "m1", "other": "m2"}},
                    {"id": "s", "fn": "sel_subtract", "inputs": {"mask": "m1", "other": "m1"}},
                    {"id": "o", "fn": "sel_opacity", "inputs": {"mask": "m1"}, "params": {"opacity": 0}}
                ]
            }"#,
        )
        .unwrap();
        let produced = run_stack(image, &stack);
        assert_eq!(mask_named(&produced, "u"), vec![255, 255]);
        assert_eq!(mask_named(&produced, "s"), vec![0, 0]);
        assert_eq!(mask_named(&produced, "o"), vec![0, 0]);

        let mut image = Image::from_rgba8(1, 1, vec![0, 0, 0, 255]).unwrap();
        let edit = MaskEdit(Edit::Union);
        let spec = edit.spec();
        let params = Params::new();
        let mut output = OutputState::default();
        let mut layers = crate::layers::LayerState::default();
        let source = source();
        let settings = Settings::default();
        let mut inputs = std::collections::BTreeMap::new();
        inputs.insert(
            "mask".into(),
            Value::Mask(Mask::new(1, 1, vec![255]).unwrap()),
        );
        inputs.insert(
            "other".into(),
            Value::Mask(Mask::new(2, 1, vec![0, 0]).unwrap()),
        );
        let mut ctx = crate::pipeline::Ctx {
            image: &mut image,
            params: &params,
            spec: &spec,
            inputs,
            output: &mut output,
            source: &source,
            settings: &settings,
            plan: None,
            write: false,
            produced: std::collections::BTreeMap::new(),
            saved: None,
            scale: 1.0,
            layers: &mut layers,
        };
        assert_eq!(edit.run(&mut ctx).unwrap_err().code, ErrorCode::MaskStale);
    }

    fn run_stack(image: Image, stack: &Stack) -> Produced {
        let registry = builtin_registry();
        let mut image = image;
        let mut produced = Produced::new();
        let mut output = OutputState::default();
        let mut saves = Vec::new();
        run_lines(
            stack,
            &registry,
            &std::collections::HashSet::new(),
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
        produced
    }

    #[test]
    fn select_none_selects_nothing_and_delete_leaves_the_image() {
        let image = Image::from_rgba8(2, 2, [9, 8, 7, 255].repeat(4)).unwrap();
        let produced = capture(image.clone(), |stack| {
            stack.insert_below("select_none", Params::new());
        });
        assert!(masks(&produced)[0].data.iter().all(|value| *value == 0));

        let mut stack = Stack::new();
        stack.insert_below("select_none", Params::new());
        stack.insert_below("delete_selected", Params::new());
        let result = execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            image.clone(),
            &source(),
            &Settings::default(),
            Vec::new(),
            false,
            None,
        )
        .unwrap();
        assert_eq!(result.image.to_rgba8_vec(), image.to_rgba8_vec());
    }

    fn mask_named(produced: &Produced, id: &str) -> Vec<u8> {
        match produced.get(id).and_then(|slots| slots.get("mask")) {
            Some(Value::Mask(mask)) => mask.data.clone(),
            _ => panic!("missing mask {id}"),
        }
    }

    #[test]
    fn sharpen_of_a_soften_stays_within_a_pixel_of_the_edge() {
        let mut data = vec![0u8; 16];
        data[..8].fill(255);
        let soft = blur(&data, 16, 1, 1.0);
        let sharp: Vec<u8> = soft
            .iter()
            .map(|value| if *value >= 128 { 255 } else { 0 })
            .collect();
        assert!(sharp[..7].iter().all(|value| *value == 255));
        assert!(sharp[9..].iter().all(|value| *value == 0));
    }

    fn ellipse_mask(image: Image, func: &str, params: Params) -> Vec<u8> {
        let produced = capture(image, |stack| {
            stack.insert_below(func, params);
        });
        produced
            .values()
            .find_map(|slots| match slots.get("mask") {
                Some(Value::Mask(mask)) => Some(mask.data.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{func} did not produce a mask"))
    }

    #[test]
    fn an_ellipse_uses_its_radii_and_a_clockwise_rotation_swaps_them() {
        let canvas = Image::from_rgba8(64, 64, [1, 1, 1, 255].repeat(64 * 64)).unwrap();
        let mut params = Params::new();
        params.insert("point", json!([50.0, 50.0]));
        params.insert("radius_x", json!(50.0));
        params.insert("radius_y", json!(50.0));
        let mask = ellipse_mask(canvas, "select_ellipse_pct", params);
        let selected = mask.iter().filter(|value| **value == 255).count() as f64;
        let area = std::f64::consts::PI * 32.0 * 32.0;
        assert!(
            (selected - area).abs() / area <= 0.01,
            "ellipse covers {selected}, area {area:.1}"
        );

        let square = Image::from_rgba8(80, 80, [1, 1, 1, 255].repeat(80 * 80)).unwrap();
        let mut flat = Params::new();
        flat.insert("point", json!([40.0, 40.0]));
        flat.insert("radius_x", json!(30));
        flat.insert("radius_y", json!(8));
        flat.insert("angle", json!(0.0));
        let mut turned = flat.clone();
        turned.insert("angle", json!(90.0));
        let flat = ellipse_mask(square.clone(), "select_ellipse_px", flat);
        let turned = ellipse_mask(square, "select_ellipse_px", turned);
        let at = |mask: &[u8], x: u32, y: u32| mask[(y * 80 + x) as usize];
        assert_eq!(at(&flat, 60, 40), 255);
        assert_eq!(at(&flat, 40, 60), 0);
        assert_eq!(at(&turned, 60, 40), 0);
        assert_eq!(at(&turned, 40, 60), 255);
    }

    #[test]
    fn a_box_ellipse_uses_its_radii_and_falls_back_to_the_box() {
        let square = Image::from_rgba8(80, 80, [1, 1, 1, 255].repeat(80 * 80)).unwrap();
        let mut wide = Params::new();
        wide.insert("units", json!("pixels"));
        wide.insert("radius_x", json!(30.0));
        wide.insert("radius_y", json!(8.0));
        wide.insert("angle", json!(0.0));
        let mut turned = wide.clone();
        turned.insert("angle", json!(90.0));
        let mask = |params: Params| {
            let produced = capture(square.clone(), |stack| {
                let mut rect = Params::new();
                rect.insert("rect", json!([0.0, 0.0, 80.0, 80.0]));
                stack.insert_below("rect", rect);
                stack.insert_below("select_ellipse", params);
            });
            masks(&produced)
                .into_iter()
                .next()
                .expect("ellipse mask")
                .data
        };
        let at = |data: &[u8], x: u32, y: u32| data[(y * 80 + x) as usize];
        let flat = mask(wide);
        let upright = mask(turned);
        assert_eq!(at(&flat, 60, 40), 255);
        assert_eq!(at(&flat, 40, 60), 0);
        assert_eq!(at(&upright, 60, 40), 0);
        assert_eq!(at(&upright, 40, 60), 255);

        let inscribed = mask(Params::new());
        assert_eq!(at(&inscribed, 40, 40), 255);
        assert_eq!(at(&inscribed, 0, 0), 0);
        assert_eq!(at(&flat, 70, 40), 0, "a set radius is smaller than the box");
        assert_eq!(at(&inscribed, 70, 40), 255);
    }

    #[test]
    fn an_ellipse_from_point_uses_that_point_as_its_center() {
        let canvas = Image::from_rgba8(40, 40, [1, 1, 1, 255].repeat(40 * 40)).unwrap();
        let produced = capture(canvas, |stack| {
            let mut point = Params::new();
            point.insert("point", json!([8.0, 12.0]));
            stack.insert_below("point", point);
            let mut ellipse = Params::new();
            ellipse.insert("radius_x", json!(25.0));
            ellipse.insert("radius_y", json!(10.0));
            stack.insert_below("select_ellipse_point_pct", ellipse);
        });
        let mask = produced
            .values()
            .find_map(|slots| match slots.get("mask") {
                Some(Value::Mask(mask)) => Some(mask.data.clone()),
                _ => None,
            })
            .expect("ellipse mask");
        // 25 percent of 40 is 10 pixels wide; 10 percent is 4 pixels tall.
        assert_eq!(mask[(12 * 40 + 8) as usize], 255);
        assert_eq!(mask[(12 * 40 + 30) as usize], 0);

        let mut stack = Stack::new();
        stack.insert_below("select_ellipse_point_px", Params::new());
        let alerts = stack.alerts(&builtin_registry(), &Backends::native_only());
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::NoProducer),
            "{alerts:?}"
        );
    }
}
