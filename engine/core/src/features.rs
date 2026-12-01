//! Feature finding, marking and extraction. Detection comes from `imageproc`.
//!
//! Find operations leave the image alone and produce point, line or box lists in the
//! current image's pixels. Mark operations draw those lists. Edge, threshold and
//! morphology filters return a new image and blend through an optional mask.

use image::{GrayImage, Luma, imageops::FilterType};
use imageproc::distance_transform::Norm;
use imageproc::region_labelling::{Connectivity, connected_components};
use rayon::prelude::*;

use crate::error::{EngineError, ErrorCode, Result};
use crate::filters::{blend, optional_mask};
use crate::image::Image;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{LineF, Mask, PointF, RectF, Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(Canny));
    ops.push(Box::new(Threshold(false)));
    ops.push(Box::new(Threshold(true)));
    for kind in [
        Morph::Open,
        Morph::Close,
        Morph::Gradient,
        Morph::TopHat,
        Morph::BlackHat,
    ] {
        ops.push(Box::new(MorphOp(kind)));
    }
    ops.push(Box::new(FindCorners));
    ops.push(Box::new(FindLines));
    ops.push(Box::new(FindRegions));
    ops.push(Box::new(FindTemplate));
    ops.push(Box::new(MarkPoints));
    ops.push(Box::new(MarkLines));
    ops.push(Box::new(MarkBoxes));
    ops.push(Box::new(SelectBoxes));
}

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Features, Backend::Native).family(family)
}

fn canny_params(spec: OpSpec) -> OpSpec {
    spec.param(
        Param::float("low")
            .default_num(50.0)
            .limit(0.0, 1500.0)
            .label("Low threshold")
            .help("Weaker edges are kept only where they touch a strong edge."),
    )
    .param(
        Param::float("high")
            .default_num(100.0)
            .limit(0.0, 1500.0)
            .label("High threshold")
            .help("Gradient strength that always counts as an edge."),
    )
}

fn color_param() -> Param {
    Param::color("color", [255, 0, 0, 255]).label("Color")
}

fn thickness_param() -> Param {
    Param::int("thickness")
        .default_int(2)
        .pixels()
        .limit(1.0, 200.0)
        .label("Thickness")
}

fn count_param(default: i64, help: &'static str) -> Param {
    Param::int("count")
        .default_int(default)
        .limit(1.0, 10_000.0)
        .label("Most")
        .help(help)
}

// ---------------------------------------------------------------------------
// Edges, thresholds and morphology
// ---------------------------------------------------------------------------

struct Canny;

impl Operation for Canny {
    fn spec(&self) -> OpSpec {
        canny_params(
            spec("edge_canny", "Edge detect (Canny)", "edges")
                .input(Slot::optional("mask", ValueKind::Mask)),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (low, high) = canny_thresholds(ctx)?;
        let edges = imageproc::edges::canny(&gray(ctx.image), low, high);
        replace_with_gray(ctx, &edges)
    }
}

fn canny_thresholds(ctx: &Ctx<'_>) -> Result<(f32, f32)> {
    let low = ctx.f64("low")? as f32;
    let high = ctx.f64("high")? as f32;
    Ok((low.min(high), high.max(low)))
}

/// `true` is adaptive (local mean), `false` is Otsu (one level for the image).
struct Threshold(bool);

impl Operation for Threshold {
    fn spec(&self) -> OpSpec {
        let base = if self.0 {
            spec("threshold_adaptive", "Threshold (adaptive)", "binarize")
                .param(
                    Param::int("radius")
                        .default_int(15)
                        .pixels()
                        .limit(1.0, 1000.0)
                        .label("Radius")
                        .help("Each pixel is compared with the mean of this neighbourhood."),
                )
                .param(
                    Param::int("offset")
                        .default_int(0)
                        .limit(-255.0, 255.0)
                        .label("Offset")
                        .help("Added to the local mean before comparing."),
                )
        } else {
            spec("threshold_otsu", "Threshold (Otsu)", "binarize")
        };
        base.input(Slot::optional("mask", ValueKind::Mask))
            .param(Param::bool("invert", false).label("Invert"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let luma = gray(ctx.image);
        let mut out = if self.0 {
            let radius = u32::try_from(ctx.i64("radius")?.max(1)).unwrap_or(1);
            let offset = i32::try_from(ctx.i64("offset")?).unwrap_or(0);
            imageproc::contrast::adaptive_threshold(&luma, radius, offset)
        } else {
            let level = imageproc::contrast::otsu_level(&luma);
            imageproc::contrast::threshold(&luma, level, imageproc::contrast::ThresholdType::Binary)
        };
        if ctx.bool("invert")? {
            for pixel in out.iter_mut() {
                *pixel = 255 - *pixel;
            }
        }
        replace_with_gray(ctx, &out)
    }
}

#[derive(Clone, Copy)]
enum Morph {
    Open,
    Close,
    Gradient,
    TopHat,
    BlackHat,
}

struct MorphOp(Morph);

impl Operation for MorphOp {
    fn spec(&self) -> OpSpec {
        let (id, name, help) = match self.0 {
            Morph::Open => (
                "morph_open",
                "Morphology (open)",
                "Removes bright specks smaller than the radius.",
            ),
            Morph::Close => (
                "morph_close",
                "Morphology (close)",
                "Fills dark gaps smaller than the radius.",
            ),
            Morph::Gradient => (
                "morph_gradient",
                "Morphology (gradient)",
                "Bright outlines where the image changes.",
            ),
            Morph::TopHat => (
                "morph_tophat",
                "Morphology (top hat)",
                "Keeps bright detail smaller than the radius.",
            ),
            Morph::BlackHat => (
                "morph_blackhat",
                "Morphology (black hat)",
                "Keeps dark detail smaller than the radius, shown bright.",
            ),
        };
        spec(id, name, "morphology")
            .input(Slot::optional("mask", ValueKind::Mask))
            .param(
                Param::int("radius")
                    .default_int(0)
                    .pixels()
                    .limit(0.0, 255.0)
                    .label("Radius")
                    .help(help),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let radius = u8::try_from(ctx.i64("radius")?.clamp(0, 255)).unwrap_or(0);
        if radius == 0 {
            return Ok(());
        }
        let mask = optional_mask(ctx)?;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let source = ctx.image.to_rgba8_vec();
        let mut next = source.clone();
        for channel in 0..3 {
            let plane = GrayImage::from_fn(width, height, |x, y| {
                Luma([source[((y * width + x) * 4) as usize + channel]])
            });
            let out = morph_plane(&plane, self.0, radius);
            for (index, value) in out.iter().enumerate() {
                next[index * 4 + channel] = *value;
            }
        }
        blend(&mut next, &source, mask);
        set_pixels(ctx, next)
    }
}

fn morph_plane(plane: &GrayImage, kind: Morph, radius: u8) -> GrayImage {
    use imageproc::morphology::{close, dilate, erode, open};
    let norm = Norm::L2;
    match kind {
        Morph::Open => open(plane, norm, radius),
        Morph::Close => close(plane, norm, radius),
        Morph::Gradient => {
            let high = dilate(plane, norm, radius);
            let low = erode(plane, norm, radius);
            difference(&high, &low)
        }
        Morph::TopHat => difference(plane, &open(plane, norm, radius)),
        Morph::BlackHat => difference(&close(plane, norm, radius), plane),
    }
}

fn difference(a: &GrayImage, b: &GrayImage) -> GrayImage {
    let mut out = a.clone();
    for (value, other) in out.iter_mut().zip(b.iter()) {
        *value = value.saturating_sub(*other);
    }
    out
}

// ---------------------------------------------------------------------------
// Find
// ---------------------------------------------------------------------------

struct FindCorners;

impl Operation for FindCorners {
    fn spec(&self) -> OpSpec {
        spec("find_corners", "Find corners", "find")
            .output(Slot::required("points", ValueKind::PointList))
            .param(
                Param::int("threshold")
                    .default_int(30)
                    .limit(1.0, 255.0)
                    .label("Threshold")
                    .help("How much brighter or darker than its ring a corner must be (FAST)."),
            )
            .param(
                Param::int("spacing")
                    .default_int(8)
                    .pixels()
                    .limit(0.0, 1000.0)
                    .label("Spacing")
                    .help("Weaker corners closer than this to a stronger one are dropped."),
            )
            .param(count_param(200, "The strongest corners are kept."))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let threshold = u8::try_from(ctx.i64("threshold")?.clamp(1, 255)).unwrap_or(30);
        let spacing = ctx.i64("spacing")?.max(0) as f64;
        let count = usize::try_from(ctx.i64("count")?.max(1)).unwrap_or(1);
        let mut corners = imageproc::corners::corners_fast9(&gray(ctx.image), threshold);
        corners.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(a.y.cmp(&b.y))
                .then(a.x.cmp(&b.x))
        });
        let mut kept: Vec<PointF> = Vec::new();
        let mut grid = SpacingGrid::new(spacing);
        for corner in corners {
            if kept.len() >= count {
                break;
            }
            let point = PointF {
                x: f64::from(corner.x),
                y: f64::from(corner.y),
            };
            if grid.admit(point) {
                kept.push(point);
            }
        }
        ctx.produce("points", Value::PointList(kept));
        Ok(())
    }
}

/// Greedy spacing: a point is admitted when no admitted point is closer than `spacing`.
struct SpacingGrid {
    spacing: f64,
    cells: std::collections::HashMap<(i64, i64), Vec<PointF>>,
}

impl SpacingGrid {
    fn new(spacing: f64) -> Self {
        Self {
            spacing,
            cells: std::collections::HashMap::new(),
        }
    }

    fn admit(&mut self, point: PointF) -> bool {
        if self.spacing <= 0.0 {
            return true;
        }
        let cell = (
            (point.x / self.spacing).floor() as i64,
            (point.y / self.spacing).floor() as i64,
        );
        for dy in -1..=1 {
            for dx in -1..=1 {
                if let Some(points) = self.cells.get(&(cell.0 + dx, cell.1 + dy)) {
                    let close = points
                        .iter()
                        .any(|other| (other.x - point.x).hypot(other.y - point.y) < self.spacing);
                    if close {
                        return false;
                    }
                }
            }
        }
        self.cells.entry(cell).or_default().push(point);
        true
    }
}

struct FindLines;

impl Operation for FindLines {
    fn spec(&self) -> OpSpec {
        canny_params(spec("find_lines", "Find straight lines", "find"))
            .output(Slot::required("lines", ValueKind::LineList))
            .param(
                Param::int("votes")
                    .default_int(80)
                    .pixels()
                    .limit(1.0, 100_000.0)
                    .label("Votes")
                    .help("Edge pixels a line needs. Lines run across the whole image."),
            )
            .param(
                Param::int("spacing")
                    .default_int(8)
                    .limit(0.0, 180.0)
                    .label("Spacing")
                    .help("Weaker lines this close in angle and distance to a stronger one are dropped."),
            )
            .param(count_param(20, "The lines with the most edge pixels are kept."))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (low, high) = canny_thresholds(ctx)?;
        let votes = u32::try_from(ctx.i64("votes")?.max(1)).unwrap_or(1);
        let spacing = u32::try_from(ctx.i64("spacing")?.max(0)).unwrap_or(0);
        let count = usize::try_from(ctx.i64("count")?.max(1)).unwrap_or(1);
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let edges = imageproc::edges::canny(&gray(ctx.image), low, high);
        let found = imageproc::hough::detect_lines(
            &edges,
            imageproc::hough::LineDetectionOptions {
                vote_threshold: votes,
                suppression_radius: spacing,
            },
        );
        let mut lines: Vec<(usize, LineF)> = found
            .into_iter()
            .filter_map(|line| imageproc::hough::intersection_points(line, width, height))
            .map(|((x1, y1), (x2, y2))| {
                let line = LineF {
                    x1: f64::from(x1),
                    y1: f64::from(y1),
                    x2: f64::from(x2),
                    y2: f64::from(y2),
                };
                (edge_support(&edges, line), line)
            })
            .collect();
        lines.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.1.y1.total_cmp(&b.1.y1))
                .then(a.1.x1.total_cmp(&b.1.x1))
        });
        let lines = lines
            .into_iter()
            .take(count)
            .map(|(_, line)| line)
            .collect();
        ctx.produce("lines", Value::LineList(lines));
        Ok(())
    }
}

/// Edge pixels within a pixel of the segment, used to rank Hough lines.
fn edge_support(edges: &GrayImage, line: LineF) -> usize {
    let (width, height) = edges.dimensions();
    let length = (line.x2 - line.x1).hypot(line.y2 - line.y1);
    let steps = length.ceil().max(1.0) as usize;
    let mut hits = 0;
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        let x = line.x1 + (line.x2 - line.x1) * t;
        let y = line.y1 + (line.y2 - line.y1) * t;
        let near = (-1..=1).any(|d| {
            let (sx, sy) = if (line.x2 - line.x1).abs() > (line.y2 - line.y1).abs() {
                (x, y + f64::from(d))
            } else {
                (x + f64::from(d), y)
            };
            sx >= 0.0
                && sy >= 0.0
                && (sx as u32) < width
                && (sy as u32) < height
                && edges.get_pixel(sx as u32, sy as u32).0[0] > 0
        });
        if near {
            hits += 1;
        }
    }
    hits
}

struct FindRegions;

impl Operation for FindRegions {
    fn spec(&self) -> OpSpec {
        spec("find_regions", "Find regions", "find")
            .input(Slot::optional("mask", ValueKind::Mask))
            .output(Slot::required("boxes", ValueKind::RectList))
            .output(Slot::required("largest", ValueKind::Rect))
            .param(
                Param::choices("find", &["dark", "light", "visible"], "dark")
                    .label("Find")
                    .help(
                        "Dark or light parts split at the Otsu level, or the non-transparent \
                         parts. A selection from a line above is used instead when present.",
                    ),
            )
            .param(
                Param::int("min_area")
                    .default_int(64)
                    .pixel_area()
                    .limit(1.0, 1.0e9)
                    .label("Smallest area")
                    .help("Regions with fewer pixels are ignored."),
            )
            .param(count_param(100, "The largest regions are kept."))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let foreground = match optional_mask(ctx)? {
            Some(mask) => mask.data.iter().map(|value| *value >= 128).collect(),
            None => foreground(ctx.image, &ctx.string("find")?),
        };
        let min_area = usize::try_from(ctx.i64("min_area")?.max(1)).unwrap_or(1);
        let count = usize::try_from(ctx.i64("count")?.max(1)).unwrap_or(1);
        let boxes = regions(width, height, &foreground, min_area, count);
        if let Some(first) = boxes.first() {
            ctx.produce(
                "largest",
                Value::Rect {
                    x: first.x,
                    y: first.y,
                    width: first.width,
                    height: first.height,
                },
            );
        } else {
            ctx.warn("Find regions found no region");
        }
        ctx.produce("boxes", Value::RectList(boxes));
        Ok(())
    }
}

fn foreground(image: &Image, find: &str) -> Vec<bool> {
    let pixels = image.to_rgba8_vec();
    if find == "visible" {
        return pixels.chunks_exact(4).map(|p| p[3] >= 128).collect();
    }
    let luma = gray(image);
    let level = imageproc::contrast::otsu_level(&luma);
    let dark = find != "light";
    luma.iter()
        .zip(pixels.chunks_exact(4))
        .map(|(value, pixel)| pixel[3] >= 128 && ((*value <= level) == dark))
        .collect()
}

/// Bounding boxes of 8-connected regions, largest pixel count first.
fn regions(
    width: u32,
    height: u32,
    foreground: &[bool],
    min_area: usize,
    count: usize,
) -> Vec<RectF> {
    let image = GrayImage::from_fn(width, height, |x, y| {
        Luma([if foreground[(y * width + x) as usize] {
            255
        } else {
            0
        }])
    });
    let labels = connected_components(&image, Connectivity::Eight, Luma([0u8]));
    let most = labels.iter().copied().max().unwrap_or(0) as usize;
    // min x, min y, max x, max y, pixel count
    let mut stats = vec![(u32::MAX, u32::MAX, 0u32, 0u32, 0usize); most + 1];
    for (x, y, label) in labels.enumerate_pixels() {
        let label = label.0[0] as usize;
        if label == 0 {
            continue;
        }
        let entry = &mut stats[label];
        entry.0 = entry.0.min(x);
        entry.1 = entry.1.min(y);
        entry.2 = entry.2.max(x);
        entry.3 = entry.3.max(y);
        entry.4 += 1;
    }
    let mut found: Vec<_> = stats
        .into_iter()
        .filter(|entry| entry.4 >= min_area)
        .collect();
    found.sort_by(|a, b| b.4.cmp(&a.4).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
    found
        .into_iter()
        .take(count)
        .map(|(x0, y0, x1, y1, _)| RectF {
            x: f64::from(x0),
            y: f64::from(y0),
            width: f64::from(x1 - x0 + 1),
            height: f64::from(y1 - y0 + 1),
        })
        .collect()
}

struct FindTemplate;

impl Operation for FindTemplate {
    fn spec(&self) -> OpSpec {
        spec("find_template", "Find image (template)", "find")
            .output(Slot::required("rect", ValueKind::Rect))
            .output(Slot::required("boxes", ValueKind::RectList))
            .param(
                Param::path("template", "")
                    .label("Template image")
                    .help("A small image to look for, at the size it appears in the source."),
            )
            .param(
                Param::float("min_score")
                    .default_num(0.8)
                    .limit(0.0, 1.0)
                    .label("Smallest score")
                    .help("1 is a perfect match. Below this nothing is produced."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let path = ctx.string("template")?;
        let mut template = gray(&crate::composite::load_layer(&path, ctx)?);
        if ctx.scale < 1.0 {
            let width = ((f64::from(template.width()) * ctx.scale).round() as u32).max(1);
            let height = ((f64::from(template.height()) * ctx.scale).round() as u32).max(1);
            template = image::imageops::resize(&template, width, height, FilterType::Triangle);
        }
        let image = gray(ctx.image);
        if template.width() > image.width() || template.height() > image.height() {
            ctx.warn("Find image: the template is larger than the image");
            return Ok(());
        }
        let (x, y, score) = locate(&image, &template);
        let min_score = ctx.f64("min_score")?;
        if score < min_score {
            ctx.warn(format!(
                "Find image: best match scored {score:.2}, below {min_score:.2}"
            ));
            return Ok(());
        }
        let rect = RectF {
            x: f64::from(x),
            y: f64::from(y),
            width: f64::from(template.width()),
            height: f64::from(template.height()),
        };
        ctx.produce(
            "rect",
            Value::Rect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            },
        );
        ctx.produce("boxes", Value::RectList(vec![rect]));
        Ok(())
    }
}

/// Best zero-mean normalized cross-correlation match, searched coarse to fine.
/// The coarsest level keeps the template at least 8 pixels on its short side.
fn locate(image: &GrayImage, template: &GrayImage) -> (u32, u32, f64) {
    let (iw, ih) = image.dimensions();
    let (tw, th) = template.dimensions();
    let short = tw.min(th);
    let by_area = ((f64::from(iw) * f64::from(ih) / 250_000.0).sqrt().ceil()) as u32;
    let by_template = short.div_ceil(32);
    let factor = by_area.max(by_template).min((short / 8).max(1)).max(1);
    let mut levels = vec![factor];
    while let Some(&last) = levels.last() {
        if last <= 1 {
            break;
        }
        levels.push((last / 2).max(1));
    }
    let mut best: Option<(u32, u32, f64)> = None;
    let mut previous = factor;
    for level in levels {
        let image_level = shrink(image, level);
        let template_level = shrink(template, level);
        let found = Matcher::new(&image_level, &template_level).map(|matcher| {
            let candidates = match best {
                None => matcher.everywhere(),
                Some((x, y, _)) => {
                    let cx = i64::from(x) * i64::from(previous) / i64::from(level);
                    let cy = i64::from(y) * i64::from(previous) / i64::from(level);
                    matcher.around(cx, cy, 3)
                }
            };
            matcher.best(candidates)
        });
        if let Some(found) = found {
            best = Some(found);
        }
        previous = level;
    }
    best.unwrap_or((0, 0, 0.0))
}

fn shrink(image: &GrayImage, factor: u32) -> GrayImage {
    if factor <= 1 {
        return image.clone();
    }
    let width = (image.width() / factor).max(1);
    let height = (image.height() / factor).max(1);
    image::imageops::resize(image, width, height, FilterType::Triangle)
}

struct Matcher<'a> {
    image: &'a GrayImage,
    template: Vec<f64>,
    template_norm: f64,
    tw: u32,
    th: u32,
    sum: Vec<f64>,
    squares: Vec<f64>,
}

impl<'a> Matcher<'a> {
    fn new(image: &'a GrayImage, template: &GrayImage) -> Option<Self> {
        let (tw, th) = template.dimensions();
        if tw > image.width() || th > image.height() {
            return None;
        }
        let n = f64::from(tw * th);
        let mean = template.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
        let centered: Vec<f64> = template.iter().map(|v| f64::from(*v) - mean).collect();
        let template_norm = centered.iter().map(|v| v * v).sum::<f64>();
        let (iw, ih) = image.dimensions();
        let stride = iw as usize + 1;
        let mut sum = vec![0.0; stride * (ih as usize + 1)];
        let mut squares = sum.clone();
        for y in 0..ih as usize {
            let mut row = 0.0;
            let mut row_sq = 0.0;
            for x in 0..iw as usize {
                let v = f64::from(image.as_raw()[y * iw as usize + x]);
                row += v;
                row_sq += v * v;
                sum[(y + 1) * stride + x + 1] = sum[y * stride + x + 1] + row;
                squares[(y + 1) * stride + x + 1] = squares[y * stride + x + 1] + row_sq;
            }
        }
        Some(Self {
            image,
            template: centered,
            template_norm,
            tw,
            th,
            sum,
            squares,
        })
    }

    fn everywhere(&self) -> Vec<(u32, u32)> {
        let (iw, ih) = self.image.dimensions();
        (0..=ih - self.th)
            .flat_map(|y| (0..=iw - self.tw).map(move |x| (x, y)))
            .collect()
    }

    fn around(&self, cx: i64, cy: i64, radius: i64) -> Vec<(u32, u32)> {
        let max_x = i64::from(self.image.width() - self.tw);
        let max_y = i64::from(self.image.height() - self.th);
        let mut out = Vec::new();
        for y in (cy - radius).max(0)..=(cy + radius).min(max_y) {
            for x in (cx - radius).max(0)..=(cx + radius).min(max_x) {
                out.push((x as u32, y as u32));
            }
        }
        if out.is_empty() {
            out.push((cx.clamp(0, max_x) as u32, cy.clamp(0, max_y) as u32));
        }
        out
    }

    fn best(&self, candidates: Vec<(u32, u32)>) -> (u32, u32, f64) {
        candidates
            .into_par_iter()
            .map(|(x, y)| (x, y, self.score(x, y)))
            .reduce(
                || (u32::MAX, u32::MAX, f64::NEG_INFINITY),
                |a, b| {
                    let better = b.2 > a.2 || (b.2 == a.2 && (b.1, b.0) < (a.1, a.0));
                    if better { b } else { a }
                },
            )
    }

    fn score(&self, x: u32, y: u32) -> f64 {
        let stride = self.image.width() as usize + 1;
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = (x0 + self.tw as usize, y0 + self.th as usize);
        let area = |table: &[f64]| {
            table[y1 * stride + x1] - table[y0 * stride + x1] - table[y1 * stride + x0]
                + table[y0 * stride + x0]
        };
        let n = f64::from(self.tw * self.th);
        let total = area(&self.sum);
        let variance = area(&self.squares) - total * total / n;
        if variance <= 1e-6 || self.template_norm <= 1e-6 {
            return 0.0;
        }
        let width = self.image.width() as usize;
        let raw = self.image.as_raw();
        let mut cross = 0.0;
        for row in 0..self.th as usize {
            let start = (y0 + row) * width + x0;
            let pixels = &raw[start..start + self.tw as usize];
            let weights = &self.template[row * self.tw as usize..(row + 1) * self.tw as usize];
            for (pixel, weight) in pixels.iter().zip(weights) {
                cross += f64::from(*pixel) * weight;
            }
        }
        cross / (self.template_norm * variance).sqrt()
    }
}

// ---------------------------------------------------------------------------
// Mark
// ---------------------------------------------------------------------------

struct MarkPoints;
struct MarkLines;
struct MarkBoxes;

impl Operation for MarkPoints {
    fn spec(&self) -> OpSpec {
        spec("mark_points", "Mark points", "mark")
            .input(Slot::required("points", ValueKind::PointList))
            .param(Param::choices("shape", &["cross", "circle", "dot"], "cross").label("Shape"))
            .param(
                Param::int("size")
                    .default_int(6)
                    .pixels()
                    .limit(1.0, 1000.0)
                    .label("Size")
                    .help("Radius of each mark."),
            )
            .param(thickness_param())
            .param(color_param())
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::PointList(points) = required(ctx, "points", "a point list")?.clone() else {
            unreachable!("required checks the kind")
        };
        let shape = ctx.string("shape")?;
        let size = ctx.i64("size")?.max(1) as f64;
        let thickness = ctx.i64("thickness")?.max(1) as f64;
        let color = ctx.color("color")?;
        let mut stamp = Stamp::new(ctx.image.width(), ctx.image.height());
        for point in points {
            let (x, y) = (point.x + 0.5, point.y + 0.5);
            match shape.as_str() {
                "circle" => stamp.ring(x, y, size, thickness),
                "dot" => stamp.disc(x, y, size),
                _ => {
                    stamp.line((x - size, y), (x + size, y), thickness);
                    stamp.line((x, y - size), (x, y + size), thickness);
                }
            }
        }
        paint(ctx, &stamp, color)
    }
}

impl Operation for MarkLines {
    fn spec(&self) -> OpSpec {
        spec("mark_lines", "Mark lines", "mark")
            .input(Slot::required("lines", ValueKind::LineList))
            .param(thickness_param())
            .param(color_param())
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::LineList(lines) = required(ctx, "lines", "a line list")?.clone() else {
            unreachable!("required checks the kind")
        };
        let thickness = ctx.i64("thickness")?.max(1) as f64;
        let color = ctx.color("color")?;
        let mut stamp = Stamp::new(ctx.image.width(), ctx.image.height());
        for line in lines {
            stamp.line((line.x1, line.y1), (line.x2, line.y2), thickness);
        }
        paint(ctx, &stamp, color)
    }
}

impl Operation for MarkBoxes {
    fn spec(&self) -> OpSpec {
        spec("mark_boxes", "Mark boxes", "mark")
            .input(Slot::required("boxes", ValueKind::RectList))
            .param(thickness_param())
            .param(color_param())
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::RectList(boxes) = required(ctx, "boxes", "a box list")?.clone() else {
            unreachable!("required checks the kind")
        };
        let thickness = ctx.i64("thickness")?.max(1) as f64;
        let color = ctx.color("color")?;
        let mut stamp = Stamp::new(ctx.image.width(), ctx.image.height());
        for rect in boxes {
            stamp.outline(rect, thickness);
        }
        paint(ctx, &stamp, color)
    }
}

// ---------------------------------------------------------------------------
// Extract
// ---------------------------------------------------------------------------

struct SelectBoxes;

impl Operation for SelectBoxes {
    fn spec(&self) -> OpSpec {
        spec("select_boxes", "Select boxes", "extract")
            .input(Slot::required("boxes", ValueKind::RectList))
            .output(Slot::required("mask", ValueKind::Mask))
            .param(
                Param::int("grow")
                    .default_int(0)
                    .pixels()
                    .limit(-1000.0, 1000.0)
                    .label("Grow")
                    .help("Each box grows by this on every side. Negative shrinks it."),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::RectList(boxes) = required(ctx, "boxes", "a box list")?.clone() else {
            unreachable!("required checks the kind")
        };
        let grow = ctx.i64("grow")? as f64;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let mut data = vec![0u8; width as usize * height as usize];
        for rect in boxes {
            let x0 = (rect.x - grow).floor().max(0.0) as u32;
            let y0 = (rect.y - grow).floor().max(0.0) as u32;
            let x1 = ((rect.x + rect.width + grow).ceil().max(0.0) as u32).min(width);
            let y1 = ((rect.y + rect.height + grow).ceil().max(0.0) as u32).min(height);
            for y in y0..y1 {
                let row = y as usize * width as usize;
                data[row + x0 as usize..row + x1.max(x0) as usize].fill(255);
            }
        }
        ctx.produce("mask", Value::Mask(Mask::new(width, height, data)?));
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Luma of the straight-alpha color, Rec. 601 weights.
pub(crate) fn gray(image: &Image) -> GrayImage {
    let (width, height) = (image.width(), image.height());
    let data = image
        .to_rgba8_vec()
        .chunks_exact(4)
        .map(|p| {
            ((299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2]) + 500) / 1000)
                as u8
        })
        .collect();
    GrayImage::from_raw(width, height, data).unwrap_or_else(|| GrayImage::new(width, height))
}

/// Replace the image with a gray result, keeping alpha and blending through the mask.
fn replace_with_gray(ctx: &mut Ctx<'_>, plane: &GrayImage) -> Result<()> {
    let mask = optional_mask(ctx)?;
    let source = ctx.image.to_rgba8_vec();
    let mut next = source.clone();
    for (pixel, value) in next.chunks_exact_mut(4).zip(plane.iter()) {
        pixel[0] = *value;
        pixel[1] = *value;
        pixel[2] = *value;
    }
    blend(&mut next, &source, mask);
    set_pixels(ctx, next)
}

fn set_pixels(ctx: &mut Ctx<'_>, pixels: Vec<u8>) -> Result<()> {
    let mut next = Image::from_rgba8(ctx.image.width(), ctx.image.height(), pixels)?;
    next.metadata = ctx.image.metadata.clone();
    next.orientation = ctx.image.orientation;
    *ctx.image = next;
    Ok(())
}

fn required<'a>(ctx: &'a Ctx<'_>, slot: &str, what: &str) -> Result<&'a Value> {
    let value = ctx.inputs.get(slot).ok_or_else(|| {
        EngineError::new(
            ErrorCode::NoProducer,
            format!("{} needs {what} from a line above", ctx.spec.name),
        )
    })?;
    let expected = ctx
        .spec
        .inputs
        .iter()
        .find(|input| input.name == slot)
        .map(|input| input.ty);
    if Some(value.kind()) != expected {
        return Err(EngineError::new(
            ErrorCode::BindingBroken,
            format!("the {slot} input is not {what}"),
        ));
    }
    Ok(value)
}

/// Pixels covered by marks. Painting once keeps overlapping marks from doubling alpha.
struct Stamp {
    width: u32,
    height: u32,
    cover: Vec<bool>,
}

impl Stamp {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            cover: vec![false; width as usize * height as usize],
        }
    }

    fn set(&mut self, x: i64, y: i64) {
        if x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height) {
            self.cover[y as usize * self.width as usize + x as usize] = true;
        }
    }

    /// Pixels whose centers lie within `radius` of (`cx`, `cy`), plus the pixel holding it.
    fn disc(&mut self, cx: f64, cy: f64, radius: f64) {
        self.set(cx.floor() as i64, cy.floor() as i64);
        let x0 = (cx - radius).floor().max(-1.0) as i64;
        let x1 = (cx + radius).ceil().min(f64::from(self.width)) as i64;
        let y0 = (cy - radius).floor().max(-1.0) as i64;
        let y1 = (cy + radius).ceil().min(f64::from(self.height)) as i64;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f64 + 0.5 - cx;
                let dy = y as f64 + 0.5 - cy;
                if dx * dx + dy * dy <= radius * radius {
                    self.set(x, y);
                }
            }
        }
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64), thickness: f64) {
        let radius = thickness / 2.0;
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        let limit = 4.0 * f64::from(self.width + self.height);
        let steps = (length / (radius.max(0.5) * 0.5)).ceil().clamp(1.0, limit) as usize;
        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            self.disc(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, radius);
        }
    }

    fn ring(&mut self, cx: f64, cy: f64, radius: f64, thickness: f64) {
        let outer = radius + thickness / 2.0;
        let x0 = (cx - outer).floor().max(0.0) as i64;
        let x1 = (cx + outer).ceil().min(f64::from(self.width)) as i64;
        let y0 = (cy - outer).floor().max(0.0) as i64;
        let y1 = (cy + outer).ceil().min(f64::from(self.height)) as i64;
        for y in y0..y1 {
            for x in x0..x1 {
                let d = (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy);
                if (d - radius).abs() <= thickness / 2.0 {
                    self.set(x, y);
                }
            }
        }
    }

    /// The box border, drawn inside the box so a mark stays within what was found.
    fn outline(&mut self, rect: RectF, thickness: f64) {
        let x0 = rect.x.floor() as i64;
        let y0 = rect.y.floor() as i64;
        let x1 = (rect.x + rect.width).ceil() as i64;
        let y1 = (rect.y + rect.height).ceil() as i64;
        let t = thickness.round().max(1.0) as i64;
        let (width, height) = (i64::from(self.width), i64::from(self.height));
        let clamp_x = |v: i64| v.clamp(0, width);
        let clamp_y = |v: i64| v.clamp(0, height);
        let bands = [
            (x0, y0, x1, (y0 + t).min(y1)),
            (x0, (y1 - t).max(y0), x1, y1),
            (x0, y0, (x0 + t).min(x1), y1),
            ((x1 - t).max(x0), y0, x1, y1),
        ];
        for (bx0, by0, bx1, by1) in bands {
            for y in clamp_y(by0)..clamp_y(by1) {
                for x in clamp_x(bx0)..clamp_x(bx1) {
                    self.set(x, y);
                }
            }
        }
    }
}

/// Paint `color` over covered pixels with straight-alpha "over" compositing.
fn paint(ctx: &mut Ctx<'_>, stamp: &Stamp, color: Rgba) -> Result<()> {
    let mut pixels = ctx.image.to_rgba8_vec();
    let alpha = f64::from(color.a) / 255.0;
    let paint = [color.r, color.g, color.b];
    for (pixel, covered) in pixels.chunks_exact_mut(4).zip(&stamp.cover) {
        if !covered {
            continue;
        }
        let under = f64::from(pixel[3]) / 255.0;
        let out = alpha + under * (1.0 - alpha);
        if out <= 0.0 {
            continue;
        }
        for channel in 0..3 {
            let mixed = (f64::from(paint[channel]) * alpha
                + f64::from(pixel[channel]) * under * (1.0 - alpha))
                / out;
            pixel[channel] = mixed.round().clamp(0.0, 255.0) as u8;
        }
        pixel[3] = (out * 255.0).round() as u8;
    }
    set_pixels(ctx, pixels)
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
            path: PathBuf::from("a.png"),
            file_name: "a.png".to_owned(),
            stem: "a".to_owned(),
            format_name: "png".to_owned(),
            relative_dir: PathBuf::new(),
            index: 0,
        }
    }

    /// Run the stack and return the image, produced values and warnings.
    fn capture(image: Image, lines: &[(&str, Params)]) -> (Image, Produced, Vec<String>) {
        capture_at(image, lines, 1.0)
    }

    /// `capture` for a proxy render reduced by `scale`.
    fn capture_at(
        image: Image,
        lines: &[(&str, Params)],
        scale: f64,
    ) -> (Image, Produced, Vec<String>) {
        let mut stack = Stack::new();
        for (func, params) in lines {
            stack.insert_below(*func, params.clone());
        }
        let registry = builtin_registry();
        let alerts = stack.alerts(&registry, &Backends::native_only());
        assert!(alerts.is_empty(), "alerts: {alerts:?}");
        let mut image = image;
        let mut produced = Produced::new();
        let mut output = OutputState::default();
        let mut saves = Vec::new();
        run_lines(
            &stack,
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
            scale,
            &CancelToken::new(),
            &mut |_, _, _, _| {},
        )
        .unwrap();
        (image, produced, output.warnings)
    }

    fn params(pairs: &[(&str, serde_json::Value)]) -> Params {
        let mut out = Params::new();
        for (key, value) in pairs {
            out.insert(*key, value.clone());
        }
        out
    }

    fn found<'a>(produced: &'a Produced, slot: &str) -> Option<&'a Value> {
        produced.values().find_map(|slots| slots.get(slot))
    }

    /// Black canvas with white filled boxes (x, y, width, height).
    fn boxes_image(width: u32, height: u32, boxes: &[(u32, u32, u32, u32)]) -> Image {
        let mut pixels = [0, 0, 0, 255].repeat((width * height) as usize);
        for &(bx, by, bw, bh) in boxes {
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = ((y * width + x) * 4) as usize;
                    pixels[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
        Image::from_rgba8(width, height, pixels).unwrap()
    }

    /// A smooth texture: random values on a coarse grid, enlarged with a triangle filter.
    fn texture(width: u32, height: u32) -> Image {
        let (gw, gh) = (width / 16 + 2, height / 16 + 2);
        let mut seed = 12_345u32;
        let coarse = GrayImage::from_fn(gw, gh, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            Luma([(seed >> 16) as u8])
        });
        let big = image::imageops::resize(&coarse, width, height, FilterType::Triangle);
        let pixels = big.iter().flat_map(|v| [*v, *v, *v, 255]).collect();
        Image::from_rgba8(width, height, pixels).unwrap()
    }

    #[test]
    fn canny_marks_only_the_boundary_and_keeps_alpha() {
        let image = boxes_image(20, 10, &[(10, 0, 10, 10)]);
        let (out, _, _) = capture(image, &[("edge_canny", Params::new())]);
        for y in 2..8 {
            for x in 0..20 {
                let value = out.pixel(x, y)[0];
                if (8..=11).contains(&x) {
                    continue;
                }
                assert_eq!(value, 0, "unexpected edge at {x},{y}");
            }
            assert!((8..=11).any(|x| out.pixel(x, y)[0] == 255), "row {y}");
        }
        assert!(out.to_rgba8_vec().chunks_exact(4).all(|p| p[3] == 255));
    }

    #[test]
    fn otsu_splits_two_tones_and_invert_swaps_them() {
        let mut pixels = Vec::new();
        for value in [40u8, 50, 60, 200, 210, 220] {
            pixels.extend([value, value, value, 255]);
        }
        let image = Image::from_rgba8(6, 1, pixels).unwrap();
        let (out, _, _) = capture(image.clone(), &[("threshold_otsu", Params::new())]);
        let row: Vec<u8> = (0..6).map(|x| out.pixel(x, 0)[0]).collect();
        assert_eq!(row, vec![0, 0, 0, 255, 255, 255]);
        let (inverted, _, _) = capture(
            image,
            &[("threshold_otsu", params(&[("invert", json!(true))]))],
        );
        assert_eq!(inverted.pixel(0, 0)[0], 255);
        assert_eq!(inverted.pixel(5, 0)[0], 0);
    }

    #[test]
    fn opening_removes_a_speck_and_keeps_a_large_square() {
        let image = boxes_image(30, 30, &[(2, 2, 1, 1), (10, 10, 12, 12)]);
        let (out, _, _) = capture(image, &[("morph_open", params(&[("radius", json!(2))]))]);
        assert_eq!(out.pixel(2, 2)[0], 0);
        assert_eq!(out.pixel(16, 16)[0], 255);
        let (top, _, _) = capture(
            boxes_image(30, 30, &[(2, 2, 1, 1), (10, 10, 12, 12)]),
            &[("morph_tophat", params(&[("radius", json!(2))]))],
        );
        assert_eq!(top.pixel(2, 2)[0], 255, "top hat keeps the speck");
        assert_eq!(top.pixel(16, 16)[0], 0, "top hat drops the square");
    }

    #[test]
    fn corners_of_a_square_are_found_and_spaced() {
        let image = boxes_image(40, 40, &[(10, 10, 20, 20)]);
        let (_, produced, _) = capture(image, &[("find_corners", Params::new())]);
        let Some(Value::PointList(points)) = found(&produced, "points") else {
            panic!("no points");
        };
        for (cx, cy) in [(10.0, 10.0), (29.0, 10.0), (10.0, 29.0), (29.0, 29.0)] {
            assert!(
                points
                    .iter()
                    .any(|p| (p.x - cx).abs() <= 2.0 && (p.y - cy).abs() <= 2.0),
                "no corner near {cx},{cy}: {points:?}"
            );
        }
        for (i, a) in points.iter().enumerate() {
            for b in &points[i + 1..] {
                assert!((a.x - b.x).hypot(a.y - b.y) >= 8.0);
            }
        }
    }

    #[test]
    fn a_horizontal_bar_gives_a_horizontal_line_across_the_image() {
        let image = boxes_image(80, 60, &[(0, 30, 80, 3)]);
        let (_, produced, _) = capture(
            image,
            &[(
                "find_lines",
                params(&[("votes", json!(40)), ("count", json!(1))]),
            )],
        );
        let Some(Value::LineList(lines)) = found(&produced, "lines") else {
            panic!("no lines");
        };
        assert_eq!(lines.len(), 1);
        let line = lines[0];
        assert!((line.y1 - line.y2).abs() <= 2.0, "{line:?}");
        assert!((28.0..=34.0).contains(&line.y1), "{line:?}");
        assert!((line.x2 - line.x1).abs() >= 79.0, "{line:?}");
    }

    #[test]
    fn regions_come_largest_first_and_small_ones_are_dropped() {
        let image = boxes_image(50, 40, &[(2, 3, 5, 4), (20, 10, 20, 15), (45, 35, 2, 2)]);
        let (_, produced, warnings) = capture(
            image,
            &[(
                "find_regions",
                params(&[("find", json!("light")), ("min_area", json!(10))]),
            )],
        );
        assert!(warnings.is_empty());
        let Some(Value::RectList(boxes)) = found(&produced, "boxes") else {
            panic!("no boxes");
        };
        assert_eq!(
            boxes,
            &vec![
                RectF {
                    x: 20.0,
                    y: 10.0,
                    width: 20.0,
                    height: 15.0
                },
                RectF {
                    x: 2.0,
                    y: 3.0,
                    width: 5.0,
                    height: 4.0
                },
            ]
        );
        assert_eq!(
            found(&produced, "largest"),
            Some(&Value::Rect {
                x: 20.0,
                y: 10.0,
                width: 20.0,
                height: 15.0
            })
        );
    }

    #[test]
    fn a_blank_image_has_no_regions_and_says_so() {
        let image = Image::from_rgba8(4, 4, [0, 0, 0, 0].repeat(16)).unwrap();
        let (_, produced, warnings) = capture(
            image,
            &[("find_regions", params(&[("find", json!("visible"))]))],
        );
        assert_eq!(
            found(&produced, "boxes"),
            Some(&Value::RectList(Vec::new()))
        );
        assert_eq!(found(&produced, "largest"), None);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_template_cut_from_the_image_is_found_where_it_was_cut() {
        let image = texture(900, 700);
        let template = image.crop_region(613, 402, 120, 90).unwrap();
        let path =
            std::env::temp_dir().join(format!("bedabelizer-template-{}.png", std::process::id()));
        image::save_buffer(
            &path,
            &template.to_rgba8_vec(),
            120,
            90,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let template_path = path.to_string_lossy().into_owned();
        let (_, produced, warnings) = capture(
            image.clone(),
            &[(
                "find_template",
                params(&[("template", json!(template_path))]),
            )],
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            found(&produced, "rect"),
            Some(&Value::Rect {
                x: 613.0,
                y: 402.0,
                width: 120.0,
                height: 90.0
            })
        );
        let half = Image::from_rgba8(
            450,
            350,
            image::imageops::resize(
                &image::RgbaImage::from_raw(900, 700, image.to_rgba8_vec()).unwrap(),
                450,
                350,
                FilterType::Triangle,
            )
            .into_raw(),
        )
        .unwrap();
        let (_, produced, _) = capture_at(
            half,
            &[(
                "find_template",
                params(&[("template", json!(template_path))]),
            )],
            0.5,
        );
        let Some(Value::Rect { x, y, width, .. }) = found(&produced, "rect") else {
            panic!("no match on the proxy");
        };
        assert!(
            (x - 306.5).abs() <= 1.5 && (y - 201.0).abs() <= 1.5,
            "{x},{y}"
        );
        assert!((width - 60.0).abs() < 0.5);
        let flat = Image::from_rgba8(900, 700, [9, 9, 9, 255].repeat(900 * 700)).unwrap();
        let (_, produced, warnings) = capture(
            flat,
            &[(
                "find_template",
                params(&[("template", json!(template_path))]),
            )],
        );
        assert_eq!(found(&produced, "rect"), None);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn found_boxes_are_marked_on_their_border_and_selected_whole() {
        let image = boxes_image(30, 30, &[(10, 10, 10, 10)]);
        let (out, produced, _) = capture(
            image,
            &[
                ("find_regions", params(&[("find", json!("light"))])),
                (
                    "mark_boxes",
                    params(&[("thickness", json!(2)), ("color", json!("#00ff00ff"))]),
                ),
                ("select_boxes", params(&[("grow", json!(1))])),
            ],
        );
        assert_eq!(out.pixel(10, 10), [0, 255, 0, 255]);
        assert_eq!(out.pixel(11, 15), [0, 255, 0, 255]);
        assert_eq!(out.pixel(12, 15), [255, 255, 255, 255]);
        assert_eq!(out.pixel(5, 5), [0, 0, 0, 255]);
        let Some(Value::Mask(mask)) = found(&produced, "mask") else {
            panic!("no mask");
        };
        let at = |x: usize, y: usize| mask.data[y * 30 + x];
        assert_eq!(
            (at(9, 9), at(20, 20), at(8, 8), at(21, 21)),
            (255, 255, 0, 0)
        );
    }

    #[test]
    fn points_are_marked_and_a_half_transparent_color_blends() {
        let mut stamp = Stamp::new(21, 21);
        stamp.line((10.5 - 5.0, 10.5), (10.5 + 5.0, 10.5), 1.0);
        assert!(stamp.cover[10 * 21 + 5..=10 * 21 + 15].iter().all(|c| *c));
        assert!(!stamp.cover[9 * 21 + 5]);
        let (corners, produced, _) = capture(
            boxes_image(40, 40, &[(10, 10, 20, 20)]),
            &[
                ("find_corners", Params::new()),
                (
                    "mark_points",
                    params(&[("shape", json!("dot")), ("color", json!("#ff000080"))]),
                ),
            ],
        );
        let Some(Value::PointList(points)) = found(&produced, "points") else {
            panic!("no points");
        };
        let p = points[0];
        let marked = corners.pixel(p.x as u32, p.y as u32);
        assert_eq!(marked[3], 255);
        assert!(marked[0] > marked[1], "red over the image: {marked:?}");
        assert!(
            marked[1] > 0 || marked[0] < 255,
            "blended, not replaced: {marked:?}"
        );
    }
}
