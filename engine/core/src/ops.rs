//! Native operations. Geometry grows with the catalog; name, format, and save stay here.

use image::imageops::FilterType;
use image::{DynamicImage, ImageBuffer, RgbaImage};

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::io::{self, atomic_write};
use crate::output::OutputFormat;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation, SaveAction, SaveRecord};
use crate::registry::{Backend, Category, OpSpec, Registry, Slot};
use crate::settings::{OobPolicy, Settings};
use crate::value::{Rgba, Value};

pub fn register(registry: &mut Registry) -> Result<()> {
    let mut ops: Vec<Box<dyn Operation>> = vec![
        Box::new(AutoOrient),
        Box::new(Resize(ResizeMode::Pixels)),
        Box::new(Resize(ResizeMode::Percent)),
        Box::new(Resize(ResizeMode::Fit)),
        Box::new(Resize(ResizeMode::Fill)),
        Box::new(Resize(ResizeMode::Width)),
        Box::new(Resize(ResizeMode::Height)),
        Box::new(Resize(ResizeMode::Long)),
        Box::new(Resize(ResizeMode::Short)),
        Box::new(Crop(false)),
        Box::new(Crop(true)),
        Box::new(Flip(true)),
        Box::new(Flip(false)),
        Box::new(Rotate(Turn::Cw90)),
        Box::new(Rotate(Turn::Ccw90)),
        Box::new(Rotate(Turn::Half)),
        Box::new(Move(MoveMode::Pixels)),
        Box::new(Move(MoveMode::Percent)),
        Box::new(Flatten),
        Box::new(TextOp),
        Box::new(SetName),
        Box::new(SetFormat),
        Box::new(Save),
    ];
    for anchor in Anchor::ALL {
        ops.push(Box::new(Scale(anchor)));
    }
    ops.push(Box::new(CropAspect));
    crate::geometry::register(&mut ops);
    crate::warp::register(&mut ops);
    crate::values::register(&mut ops);
    crate::selection::register(&mut ops);
    crate::color::register(&mut ops);
    crate::filters::register(&mut ops);
    crate::features::register(&mut ops);
    crate::opencv_ops::register(&mut ops);
    crate::subject::register(&mut ops);
    crate::restore::register(&mut ops);
    crate::background_alpha::register(&mut ops);
    crate::layers::register(&mut ops);
    crate::composite::register(&mut ops);
    crate::metadata::register(&mut ops);
    crate::flow::register(&mut ops);
    for op in ops {
        registry.push(op)?;
    }
    Ok(())
}

#[must_use]
pub fn builtin_registry() -> Registry {
    let mut registry = Registry::empty();
    register(&mut registry).expect("builtin operation ids are unique");
    registry
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Cw90,
    Ccw90,
    Half,
}

#[derive(Clone, Copy)]
enum MoveMode {
    Pixels,
    Percent,
}

#[derive(Clone, Copy)]
enum ResizeMode {
    Pixels,
    Percent,
    Fit,
    Fill,
    Width,
    Height,
    Long,
    Short,
}

struct Resize(ResizeMode);
struct Crop(bool);
struct Flip(bool);
struct Rotate(Turn);
struct Move(MoveMode);
struct Scale(Anchor);
struct CropAspect;
struct Flatten;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    pub(crate) fn catalog(self) -> (&'static str, &'static str) {
        match self {
            Self::TopLeft => ("scale_tl", "Scale (top left)"),
            Self::Top => ("scale_t", "Scale (top)"),
            Self::TopRight => ("scale_tr", "Scale (top right)"),
            Self::Left => ("scale_l", "Scale (left)"),
            Self::Center => ("scale_c", "Scale (center)"),
            Self::Right => ("scale_r", "Scale (right)"),
            Self::BottomLeft => ("scale_bl", "Scale (bottom left)"),
            Self::Bottom => ("scale_b", "Scale (bottom)"),
            Self::BottomRight => ("scale_br", "Scale (bottom right)"),
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "top_left" => Self::TopLeft,
            "top" => Self::Top,
            "top_right" => Self::TopRight,
            "left" => Self::Left,
            "center" => Self::Center,
            "right" => Self::Right,
            "bottom_left" => Self::BottomLeft,
            "bottom" => Self::Bottom,
            "bottom_right" => Self::BottomRight,
            _ => {
                return Err(EngineError::param(
                    "anchor",
                    format!("\"{text}\" is not an anchor"),
                ));
            }
        })
    }

    /// The pixel that stays fixed. Even sizes use the pixel just before the midpoint.
    pub(crate) fn pixel(self, width: u32, height: u32) -> (i64, i64) {
        let along = |edge: u32, place: Place| match place {
            Place::Start => 0,
            Place::Middle => i64::from(edge) / 2,
            Place::End => i64::from(edge.saturating_sub(1)),
        };
        let (x, y) = match self {
            Self::TopLeft => (Place::Start, Place::Start),
            Self::Top => (Place::Middle, Place::Start),
            Self::TopRight => (Place::End, Place::Start),
            Self::Left => (Place::Start, Place::Middle),
            Self::Center => (Place::Middle, Place::Middle),
            Self::Right => (Place::End, Place::Middle),
            Self::BottomLeft => (Place::Start, Place::End),
            Self::Bottom => (Place::Middle, Place::End),
            Self::BottomRight => (Place::End, Place::End),
        };
        (along(width, x), along(height, y))
    }

    /// The fixed point of a scale, in continuous pixel coordinates: a canvas edge, corner
    /// or exact middle, so an even size scales evenly on both sides.
    pub(crate) fn point(self, width: u32, height: u32) -> (f64, f64) {
        let along = |edge: u32, place: Place| match place {
            Place::Start => 0.0,
            Place::Middle => f64::from(edge) / 2.0,
            Place::End => f64::from(edge),
        };
        let (x, y) = match self {
            Self::TopLeft => (Place::Start, Place::Start),
            Self::Top => (Place::Middle, Place::Start),
            Self::TopRight => (Place::End, Place::Start),
            Self::Left => (Place::Start, Place::Middle),
            Self::Center => (Place::Middle, Place::Middle),
            Self::Right => (Place::End, Place::Middle),
            Self::BottomLeft => (Place::Start, Place::End),
            Self::Bottom => (Place::Middle, Place::End),
            Self::BottomRight => (Place::End, Place::End),
        };
        (along(width, x), along(height, y))
    }
}

/// Nearest-neighbor source index for output pixel `out` when scaling by `factor`
/// (100 / percent) around the continuous point `anchor`, along a side of `len` pixels.
/// The output pixel's center is mapped back. A center that lands exactly on a pixel
/// boundary takes the pixel nearer the anchor, so the result is mirror-symmetric around
/// a middle anchor. `None` when the source falls outside the picture.
pub(crate) fn scale_source(out: u32, anchor: f64, factor: f64, len: u32) -> Option<u32> {
    let at = anchor + (f64::from(out) + 0.5 - anchor) * factor;
    let mut index = at.floor();
    if index == at && at > anchor {
        index -= 1.0;
    }
    (index >= 0.0 && index < f64::from(len)).then_some(index as u32)
}

enum Place {
    Start,
    Middle,
    End,
}
struct AutoOrient;
struct TextOp;
struct SetName;
struct SetFormat;
struct Save;

fn filter_param() -> Param {
    Param::choices(
        "filter",
        &["nearest", "bilinear", "bicubic", "lanczos"],
        "lanczos",
    )
    .label("Filter")
}

fn geometry(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Geometry, Backend::Native)
        .family(family)
        .geometry()
}

impl Operation for AutoOrient {
    fn spec(&self) -> OpSpec {
        OpSpec::new(
            "auto_orient",
            "Auto-orient",
            Category::Geometry,
            Backend::Native,
        )
    }
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.image.apply_orientation();
        Ok(())
    }
}

impl Operation for Resize {
    fn spec(&self) -> OpSpec {
        let (id, name) = match self.0 {
            ResizeMode::Pixels => ("resize_px", "Resize (pixels)"),
            ResizeMode::Percent => ("resize_pct", "Resize (percent)"),
            ResizeMode::Fit => ("resize_fit", "Resize (fit within box)"),
            ResizeMode::Fill => ("resize_fill", "Resize (fill box)"),
            ResizeMode::Width => ("resize_width", "Resize (width only)"),
            ResizeMode::Height => ("resize_height", "Resize (height only)"),
            ResizeMode::Long => ("resize_long", "Resize (long edge)"),
            ResizeMode::Short => ("resize_short", "Resize (short edge)"),
        };
        let mut spec = geometry(id, name, "resize").param(filter_param());
        match self.0 {
            ResizeMode::Pixels | ResizeMode::Fit | ResizeMode::Fill => {
                spec = spec
                    .param(
                        Param::int("width")
                            .default_int(1)
                            .limit(1.0, 100_000.0)
                            .pixels()
                            .label("Width"),
                    )
                    .param(
                        Param::int("height")
                            .default_int(1)
                            .limit(1.0, 100_000.0)
                            .pixels()
                            .label("Height"),
                    );
            }
            ResizeMode::Percent => {
                spec = spec.param(
                    Param::percent("percent")
                        .default_num(100.0)
                        .limit(1.0, 1000.0)
                        .label("Percent"),
                );
            }
            ResizeMode::Width => {
                spec = spec.param(
                    Param::int("width")
                        .default_int(1)
                        .limit(1.0, 100_000.0)
                        .pixels()
                        .label("Width"),
                );
            }
            ResizeMode::Height => {
                spec = spec.param(
                    Param::int("height")
                        .default_int(1)
                        .limit(1.0, 100_000.0)
                        .pixels()
                        .label("Height"),
                );
            }
            ResizeMode::Long | ResizeMode::Short => {
                spec = spec.param(
                    Param::int("length")
                        .default_int(1)
                        .limit(1.0, 100_000.0)
                        .pixels()
                        .label("Length"),
                );
            }
        }
        if !matches!(
            self.0,
            ResizeMode::Pixels | ResizeMode::Percent | ResizeMode::Fill
        ) {
            spec = spec.param(Param::bool("allow_upscale", false).label("Allow upscale"));
        }
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let filter = parse_filter(&ctx.string("filter")?)?;
        if matches!(self.0, ResizeMode::Fill) {
            *ctx.image = resize_fill(
                ctx.image,
                dim(ctx.i64("width")?),
                dim(ctx.i64("height")?),
                filter,
                ctx.settings.max_pixels,
            )?;
            return Ok(());
        }
        let (width, height) = target_size(self.0, ctx)?;
        check_pixels(width, height, ctx.settings)?;
        *ctx.image = resample(ctx.image, width, height, filter)?;
        Ok(())
    }
}

fn target_size(mode: ResizeMode, ctx: &Ctx<'_>) -> Result<(u32, u32)> {
    let src_w = ctx.image.width();
    let src_h = ctx.image.height();
    let allow = matches!(
        mode,
        ResizeMode::Fit
            | ResizeMode::Width
            | ResizeMode::Height
            | ResizeMode::Long
            | ResizeMode::Short
    ) && ctx.bool("allow_upscale")?;
    Ok(match mode {
        ResizeMode::Pixels => (dim(ctx.i64("width")?), dim(ctx.i64("height")?)),
        ResizeMode::Percent => {
            let percent = ctx.f64("percent")?;
            (percent_px(src_w, percent), percent_px(src_h, percent))
        }
        ResizeMode::Fit => fit_within(
            src_w,
            src_h,
            dim(ctx.i64("width")?),
            dim(ctx.i64("height")?),
            allow,
        ),
        ResizeMode::Fill => (dim(ctx.i64("width")?), dim(ctx.i64("height")?)),
        ResizeMode::Width => one_side(src_w, src_h, dim(ctx.i64("width")?), true, allow),
        ResizeMode::Height => one_side(src_w, src_h, dim(ctx.i64("height")?), false, allow),
        ResizeMode::Long => edge(src_w, src_h, dim(ctx.i64("length")?), true, allow),
        ResizeMode::Short => edge(src_w, src_h, dim(ctx.i64("length")?), false, allow),
    })
}

fn dim(value: i64) -> u32 {
    u32::try_from(value.max(1)).unwrap_or(u32::MAX)
}

fn percent_px(source: u32, percent: f64) -> u32 {
    (f64::from(source) * percent / 100.0).round().max(1.0) as u32
}

fn fit_within(src_w: u32, src_h: u32, box_w: u32, box_h: u32, allow_up: bool) -> (u32, u32) {
    let mut scale = (f64::from(box_w.max(1)) / f64::from(src_w.max(1)))
        .min(f64::from(box_h.max(1)) / f64::from(src_h.max(1)));
    if !allow_up {
        scale = scale.min(1.0);
    }
    (
        (f64::from(src_w) * scale).round().max(1.0) as u32,
        (f64::from(src_h) * scale).round().max(1.0) as u32,
    )
}

fn one_side(src_w: u32, src_h: u32, target: u32, width: bool, allow_up: bool) -> (u32, u32) {
    let source = if width { src_w } else { src_h };
    let target = if allow_up {
        target.max(1)
    } else {
        target.min(source).max(1)
    };
    let scale = f64::from(target) / f64::from(source.max(1));
    (
        (f64::from(src_w) * scale).round().max(1.0) as u32,
        (f64::from(src_h) * scale).round().max(1.0) as u32,
    )
}

fn edge(src_w: u32, src_h: u32, length: u32, long: bool, allow_up: bool) -> (u32, u32) {
    let basis = if long {
        src_w.max(src_h)
    } else {
        src_w.min(src_h)
    };
    let target = if allow_up {
        length.max(1)
    } else {
        length.min(basis).max(1)
    };
    let scale = f64::from(target) / f64::from(basis.max(1));
    (
        (f64::from(src_w) * scale).round().max(1.0) as u32,
        (f64::from(src_h) * scale).round().max(1.0) as u32,
    )
}

/// Scale so the long edge is at most `long_edge`. Smaller images are unchanged.
pub fn fit_long_edge(image: &Image, long_edge: u32) -> Result<Image> {
    let long = image.width().max(image.height());
    if long_edge == 0 || long <= long_edge {
        return Ok(image.clone());
    }
    let (width, height) = fit_within(image.width(), image.height(), long_edge, long_edge, false);
    resample(image, width, height, FilterType::Triangle)
}

/// Refuse an output that would be larger than the pixel cap before anything is allocated.
fn check_pixels(width: u32, height: u32, settings: &Settings) -> Result<()> {
    check_pixel_cap(width, height, settings.max_pixels)
}

fn check_pixel_cap(width: u32, height: u32, max_pixels: u64) -> Result<()> {
    if u64::from(width) * u64::from(height) > max_pixels {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            format!("{width}x{height} exceeds the {max_pixels} pixel cap"),
        ));
    }
    Ok(())
}

/// Resample in premultiplied alpha so transparent pixels do not pull their color into
/// the edge. 16-bit images stay 16-bit.
fn resample(image: &Image, width: u32, height: u32, filter: FilterType) -> Result<Image> {
    if image.width() == width && image.height() == height {
        return Ok(image.clone());
    }
    let mismatch = || {
        EngineError::new(
            ErrorCode::Encode,
            "pixel buffer does not match the image size",
        )
    };
    let mut out = if image.is_rgba16() {
        let mut pixels = image.to_rgba16_vec();
        crate::image::premultiply_u16(&mut pixels);
        let buffer =
            ImageBuffer::<image::Rgba<u16>, _>::from_raw(image.width(), image.height(), pixels)
                .ok_or_else(mismatch)?;
        let scaled = DynamicImage::ImageRgba16(buffer).resize_exact(width, height, filter);
        let mut raw = scaled.into_rgba16().into_raw();
        crate::image::unpremultiply_u16(&mut raw);
        Image::from_rgba16(width, height, raw)?
    } else {
        let mut pixels = image.to_rgba8_vec();
        crate::image::premultiply_u8(&mut pixels);
        let buffer =
            RgbaImage::from_raw(image.width(), image.height(), pixels).ok_or_else(mismatch)?;
        let scaled = DynamicImage::ImageRgba8(buffer).resize_exact(width, height, filter);
        let mut raw = scaled.into_rgba8().into_raw();
        crate::image::unpremultiply_u8(&mut raw);
        Image::from_rgba8(width, height, raw)?
    };
    out.metadata = image.metadata.clone();
    Ok(out)
}

fn parse_filter(name: &str) -> Result<FilterType> {
    Ok(match name {
        "nearest" => FilterType::Nearest,
        "bilinear" => FilterType::Triangle,
        "bicubic" => FilterType::CatmullRom,
        "lanczos" => FilterType::Lanczos3,
        _ => {
            return Err(EngineError::param(
                "filter",
                format!("\"{name}\" is not a resampling filter"),
            ));
        }
    })
}

impl Operation for Crop {
    fn spec(&self) -> OpSpec {
        let (id, name) = if self.0 {
            ("crop_pct", "Crop (percent)")
        } else {
            ("crop_px", "Crop (pixels)")
        };
        let mut rect = Param::rect("rect", [0.0, 0.0, 100.0, 100.0]).label("Box");
        if !self.0 {
            rect = rect.pixels();
        }
        geometry(id, name, "crop").param(rect)
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let rect = ctx.numbers("rect", 4)?;
        let (x, y, w, h) = if self.0 {
            // Round the edges, not the sizes, so x + w never lands a pixel past a
            // box that ends exactly at 100 percent.
            let (width, height) = (ctx.image.width(), ctx.image.height());
            let (x0, x1) = (pct(rect[0], width), pct(rect[0] + rect[2], width));
            let (y0, y1) = (pct(rect[1], height), pct(rect[1] + rect[3], height));
            (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
        } else {
            (
                rect[0].round() as i64,
                rect[1].round() as i64,
                rect[2].round() as i64,
                rect[3].round() as i64,
            )
        };
        *ctx.image = crop_pixels(ctx.image, x, y, w, h, ctx.settings.oob_policy)?;
        Ok(())
    }
}

fn pct(value: f64, size: u32) -> i64 {
    (value / 100.0 * f64::from(size)).round() as i64
}

pub(crate) fn crop_pixels(
    image: &Image,
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    policy: OobPolicy,
) -> Result<Image> {
    if width <= 0 || height <= 0 {
        return Err(EngineError::param(
            "rect",
            "needs a positive width and height",
        ));
    }
    let image_w = i64::from(image.width());
    let image_h = i64::from(image.height());
    let outside = x < 0 || y < 0 || x + width > image_w || y + height > image_h;
    if outside && policy == OobPolicy::Fail {
        return Err(EngineError::new(
            ErrorCode::OutOfBounds,
            "crop box falls outside the image",
        ));
    }
    let x0 = x.clamp(0, image_w);
    let y0 = y.clamp(0, image_h);
    let x1 = (x + width).clamp(0, image_w);
    let y1 = (y + height).clamp(0, image_h);
    if x1 <= x0 || y1 <= y0 {
        return Err(EngineError::new(
            ErrorCode::OutOfBounds,
            "crop box does not cover any pixels",
        ));
    }
    let out_w = u32::try_from(x1 - x0).unwrap_or(1);
    let out_h = u32::try_from(y1 - y0).unwrap_or(1);
    image.crop_region(
        u32::try_from(x0).unwrap_or(0),
        u32::try_from(y0).unwrap_or(0),
        out_w,
        out_h,
    )
}

impl Operation for Flip {
    fn spec(&self) -> OpSpec {
        if self.0 {
            geometry("flip_h", "Flip horizontal", "flip")
        } else {
            geometry("flip_v", "Flip vertical", "flip")
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        *ctx.image = ctx.image.flipped(self.0);
        Ok(())
    }
}

/// Quarter turns copy pixels. They do not resample.
///
/// Clockwise is a positive turn in image coordinates, where y grows downward.
/// `rot_90cw` sends source `(x, y)` to `(height - 1 - y, x)`.
impl Operation for Rotate {
    fn spec(&self) -> OpSpec {
        let (id, name) = match self.0 {
            Turn::Cw90 => ("rot_90cw", "Rotate (90 clockwise)"),
            Turn::Ccw90 => ("rot_90ccw", "Rotate (90 counterclockwise)"),
            Turn::Half => ("rot_180", "Rotate (180)"),
        };
        geometry(id, name, "rotate")
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (width, height) = (ctx.image.width(), ctx.image.height());
        *ctx.image = ctx.image.remap(
            if self.0 == Turn::Half { width } else { height },
            if self.0 == Turn::Half { height } else { width },
            |x, y| Some(turn_source(self.0, x, y, width, height)),
        );
        Ok(())
    }
}

fn turn_source(turn: Turn, x: u32, y: u32, width: u32, height: u32) -> (u32, u32) {
    match turn {
        Turn::Cw90 => (y, height - 1 - x),
        Turn::Ccw90 => (width - 1 - y, x),
        Turn::Half => (width - 1 - x, height - 1 - y),
    }
}

impl Operation for Move {
    fn spec(&self) -> OpSpec {
        let (id, name, dx, dy) = match self.0 {
            MoveMode::Pixels => (
                "move_px",
                "Move (pixels)",
                Param::int("dx")
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .pixels()
                    .label("Right")
                    .help("Positive values move the content right. Uncovered pixels become transparent."),
                Param::int("dy")
                    .default_int(0)
                    .limit(-100_000.0, 100_000.0)
                    .pixels()
                    .label("Down")
                    .help("Positive values move the content down."),
            ),
            MoveMode::Percent => (
                "move_pct",
                "Move (percent)",
                Param::percent("dx")
                    .default_num(0.0)
                    .limit(-1000.0, 1000.0)
                    .label("Right")
                    .help("Percent of the image width. Positive values move the content right."),
                Param::percent("dy")
                    .default_num(0.0)
                    .limit(-1000.0, 1000.0)
                    .label("Down")
                    .help("Percent of the image height. Positive values move the content down."),
            ),
        };
        geometry(id, name, "move").param(dx).param(dy)
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (dx, dy) = match self.0 {
            MoveMode::Pixels => (ctx.i64("dx")?, ctx.i64("dy")?),
            MoveMode::Percent => (
                pct(ctx.f64("dx")?, ctx.image.width()),
                pct(ctx.f64("dy")?, ctx.image.height()),
            ),
        };
        let (width, height) = (ctx.image.width(), ctx.image.height());
        *ctx.image = ctx.image.remap(width, height, |x, y| {
            let sx = i64::from(x) - dx;
            let sy = i64::from(y) - dy;
            if sx >= 0 && sy >= 0 && sx < i64::from(width) && sy < i64::from(height) {
                Some((
                    u32::try_from(sx).unwrap_or(0),
                    u32::try_from(sy).unwrap_or(0),
                ))
            } else {
                None
            }
        });
        Ok(())
    }
}

impl Operation for Scale {
    fn spec(&self) -> OpSpec {
        let (id, name) = self.0.catalog();
        geometry(id, name, "scale")
        .param(
            Param::percent("percent")
                .default_num(100.0)
                .limit(1.0, 1000.0)
                .label("Percent")
                .help("100 leaves the image unchanged. Above 100 crops around the anchor. Below 100 leaves a transparent margin."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let percent = ctx.f64("percent")?;
        if percent <= 0.0 {
            return Err(EngineError::param("percent", "must be greater than zero"));
        }
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let (ax, ay) = self.0.point(width, height);
        // Nearest sample. At 100 percent every destination pixel reads itself.
        let factor = 100.0 / percent;
        *ctx.image = ctx.image.remap(width, height, |x, y| {
            Some((
                scale_source(x, ax, factor, width)?,
                scale_source(y, ay, factor, height)?,
            ))
        });
        Ok(())
    }
}

pub(crate) fn anchor_param() -> Param {
    Param::choices(
        "anchor",
        &[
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
        "center",
    )
    .label("Anchor")
}

impl Operation for CropAspect {
    fn spec(&self) -> OpSpec {
        geometry("crop_aspect", "Crop (aspect ratio)", "crop")
            .param(anchor_param())
            .param(
                Param::int("ratio_w")
                    .default_int(1)
                    .limit(1.0, 10_000.0)
                    .label("Ratio width"),
            )
            .param(
                Param::int("ratio_h")
                    .default_int(1)
                    .limit(1.0, 10_000.0)
                    .label("Ratio height"),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let anchor = Anchor::parse(&ctx.string("anchor")?)?;
        let (x, y, width, height) = aspect_box(
            ctx.image.width(),
            ctx.image.height(),
            ctx.i64("ratio_w")?.max(1),
            ctx.i64("ratio_h")?.max(1),
            anchor,
        );
        *ctx.image = crop_pixels(ctx.image, x, y, width, height, ctx.settings.oob_policy)?;
        Ok(())
    }
}

/// Largest axis-aligned box of ratio `ratio_w:ratio_h` that fits in the image.
fn aspect_box(
    img_w: u32,
    img_h: u32,
    ratio_w: i64,
    ratio_h: i64,
    anchor: Anchor,
) -> (i64, i64, i64, i64) {
    let img_w = i64::from(img_w.max(1));
    let img_h = i64::from(img_h.max(1));
    let ratio_w = ratio_w.max(1);
    let ratio_h = ratio_h.max(1);
    let mut width = (img_h * ratio_w / ratio_h).clamp(1, img_w);
    let height = (width * ratio_h / ratio_w).clamp(1, img_h);
    width = (height * ratio_w / ratio_h).clamp(1, img_w);
    let spare_x = img_w - width;
    let spare_y = img_h - height;
    let (ax, ay) = anchor.pixel(
        u32::try_from(img_w).unwrap_or(1),
        u32::try_from(img_h).unwrap_or(1),
    );
    let x = if img_w <= 1 {
        0
    } else {
        (spare_x * ax / (img_w - 1)).clamp(0, spare_x)
    };
    let y = if img_h <= 1 {
        0
    } else {
        (spare_y * ay / (img_h - 1)).clamp(0, spare_y)
    };
    (x, y, width, height)
}

impl Operation for Flatten {
    fn spec(&self) -> OpSpec {
        OpSpec::new(
            "flatten_alpha",
            "Flatten alpha",
            Category::ColorTone,
            Backend::Native,
        )
        .param(
            Param::color("background", [255, 255, 255, 255])
                .label("Background")
                .help("Transparent pixels are composited onto this color. The result is opaque."),
        )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        *ctx.image = crate::io::flatten(ctx.image, ctx.color("background")?);
        Ok(())
    }
}

impl Operation for TextOp {
    fn spec(&self) -> OpSpec {
        OpSpec::new("text", "Text", Category::Values, Backend::Native)
            .param(Param::text("text", "").label("Text"))
            .output(Slot::required("text", crate::value::ValueKind::String))
    }
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.produce("text", Value::String(ctx.string("text")?));
        Ok(())
    }
}

impl Operation for SetName {
    fn spec(&self) -> OpSpec {
        OpSpec::new("set_name", "Set name", Category::Output, Backend::Native)
            .param(Param::text("rename", "").label("Rename"))
            .param(Param::text("prefix", "").label("Prefix"))
            .param(Param::text("suffix", "").label("Suffix"))
            .param(Param::bool("number", false).label("Number"))
            .param(Param::text("separator", "-").label("Number separator"))
            .param(Param::int("start").default_int(1).label("Number start"))
            .param(Param::int("step").default_int(1).label("Number step"))
            .param(
                Param::int("padding")
                    .default_int(0)
                    .limit(0.0, 20.0)
                    .label("Number padding"),
            )
            .input(Slot::optional("text", crate::value::ValueKind::String))
    }
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let text = match ctx.inputs.get("text") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        };
        ctx.output.apply_name(ctx.spec, ctx.params, text)
    }
}

impl Operation for SetFormat {
    fn spec(&self) -> OpSpec {
        OpSpec::new(
            "set_format",
            "Set format",
            Category::Output,
            Backend::Native,
        )
        .param(
            Param::choices(
                "format",
                &[
                    "png", "jpeg", "jpg", "webp", "gif", "bmp", "tiff", "tif", "tga", "ico", "qoi",
                    "pnm", "exr", "hdr",
                ],
                "png",
            )
            .label("Format"),
        )
        .param(
            Param::int("quality")
                .default_int(82)
                .limit(1.0, 100.0)
                .label("Quality"),
        )
        .param(Param::bool("lossless", false).label("Lossless"))
        .param(Param::color("background", [255, 255, 255, 255]).label("Background"))
    }
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        ctx.output.apply_format(ctx.spec, ctx.params)?;
        // What a format with no alpha channel flattens onto, most specific first: this line's
        // own color when Override set color is on, a color set above, a background typed on
        // this line, the stack's alpha backdrop, and last the default white.
        let from_above = matches!(ctx.inputs.get("color"), Some(Value::Color(_)));
        let typed = ctx.params.get("background").is_some();
        let overridden = ctx.bool(crate::set_color::OVERRIDE)?;
        let background = match ctx.output.backdrop {
            Some(backdrop) if !from_above && !typed && !overridden => backdrop,
            _ => ctx.color("background")?,
        };
        if let Some(format) = ctx.output.format.as_mut() {
            format.background = background;
        }
        Ok(())
    }
}

impl Operation for Save {
    fn spec(&self) -> OpSpec {
        OpSpec::new("save", "Save", Category::Output, Backend::Native)
            .param(
                Param::choices("if_exists", &["skip", "overwrite", "number"], "skip")
                    .label("If the file exists"),
            )
            .param(Param::choices("metadata", &["keep", "strip"], "keep").label("Metadata"))
            .param(Param::bool("create_folders", true).label("Create folders"))
    }
    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        if ctx.string("metadata")? == "strip" {
            ctx.image.clear_metadata();
        }
        let Some(plan) = ctx.plan.clone() else {
            return Err(EngineError::new(
                ErrorCode::Setup,
                "save was not given an output path",
            ));
        };
        if ctx.write && plan.action == SaveAction::Write {
            let format = ctx
                .output
                .format
                .clone()
                .unwrap_or_else(|| crate::output::FormatState {
                    format: OutputFormat::parse(&ctx.source.format_name)
                        .unwrap_or(OutputFormat::Png),
                    quality: 82,
                    lossless: false,
                    background: ctx
                        .output
                        .backdrop
                        .unwrap_or_else(|| Rgba::new(255, 255, 255, 255)),
                });
            let bytes = io::encode(ctx.image, &format)?;
            atomic_write(&plan.path, &bytes)?;
        }
        ctx.saved = Some(SaveRecord {
            path: plan.path,
            action: plan.action,
        });
        Ok(())
    }
}

/// Fill-box scales to cover, then center-crops. It is handled here because the size is the box.
pub fn resize_fill(
    image: &Image,
    box_w: u32,
    box_h: u32,
    filter: FilterType,
    max_pixels: u64,
) -> Result<Image> {
    let box_w = box_w.max(1);
    let box_h = box_h.max(1);
    let scale = (f64::from(box_w) / f64::from(image.width().max(1)))
        .max(f64::from(box_h) / f64::from(image.height().max(1)));
    let cover_w = (f64::from(image.width()) * scale)
        .round()
        .max(f64::from(box_w)) as u32;
    let cover_h = (f64::from(image.height()) * scale)
        .round()
        .max(f64::from(box_h)) as u32;
    check_pixel_cap(cover_w, cover_h, max_pixels)?;
    let scaled = resample(image, cover_w, cover_h, filter)?;
    let x = i64::from(cover_w.saturating_sub(box_w)) / 2;
    let y = i64::from(cover_h.saturating_sub(box_h)) / 2;
    crop_pixels(
        &scaled,
        x,
        y,
        i64::from(box_w),
        i64::from(box_h),
        OobPolicy::Clamp,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let registry = builtin_registry();
        execute(
            &stack,
            &registry,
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
    fn percent_resize_rounds_and_flip_is_its_own_inverse() {
        let image = Image::from_rgba8(4, 2, [9, 0, 0, 255].repeat(8)).unwrap();
        let resized = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(50));
            params.insert("filter", json!("nearest"));
            stack.insert_below("resize_pct", params);
        });
        assert_eq!((resized.width(), resized.height()), (2, 1));
        let flipped = run(resized, |stack| {
            stack.insert_below("flip_h", Params::new());
            stack.insert_below("flip_h", Params::new());
        });
        assert_eq!(flipped.pixel(0, 0), [9, 0, 0, 255]);
    }

    #[test]
    fn fit_preserves_aspect_and_does_not_upscale_by_default() {
        assert_eq!(fit_within(100, 50, 40, 40, false), (40, 20));
        assert_eq!(fit_within(20, 10, 100, 100, false), (20, 10));
        assert_eq!(fit_within(20, 10, 100, 100, true), (100, 50));
    }

    #[test]
    fn crop_clamps_or_fails_with_the_setting() {
        let image = Image::from_rgba8(2, 2, [1, 2, 3, 255].repeat(4)).unwrap();
        let clamped = crop_pixels(&image, -1, 0, 2, 2, OobPolicy::Clamp).unwrap();
        assert_eq!((clamped.width(), clamped.height()), (1, 2));
        let err = crop_pixels(&image, -1, 0, 2, 2, OobPolicy::Fail).unwrap_err();
        assert_eq!(err.code, ErrorCode::OutOfBounds);
    }

    fn settings_with(policy: OobPolicy, max_pixels: u64) -> Settings {
        Settings {
            oob_policy: policy,
            max_pixels,
            ..Settings::default()
        }
    }

    fn try_run(image: Image, settings: &Settings, build: impl FnOnce(&mut Stack)) -> Result<Image> {
        let mut stack = Stack::new();
        build(&mut stack);
        execute(
            &stack,
            &builtin_registry(),
            &Backends::native_only(),
            image,
            &source(),
            settings,
            Vec::new(),
            false,
            None,
        )
        .map(|result| result.image)
    }

    #[test]
    fn percent_crop_that_ends_at_the_edge_does_not_fall_outside() {
        // 50 percent of 5 px rounds to 3 for both the offset and the width.
        let image = Image::from_rgba8(5, 1, [10, 20, 30, 255].repeat(5)).unwrap();
        let cropped = try_run(
            image,
            &settings_with(OobPolicy::Fail, 500_000_000),
            |stack| {
                let mut params = Params::new();
                params.insert("rect", json!([50, 0, 50, 100]));
                stack.insert_below("crop_pct", params);
            },
        )
        .unwrap();
        assert_eq!((cropped.width(), cropped.height()), (2, 1));
    }

    #[test]
    fn resize_does_not_pull_transparent_black_into_edges() {
        let mut pixels = [255, 0, 0, 255].repeat(4);
        pixels.extend([0, 0, 0, 0].repeat(4));
        let image = Image::from_rgba8(8, 1, pixels).unwrap();
        let resized = try_run(image, &Settings::default(), |stack| {
            let mut params = Params::new();
            params.insert("width", json!(4));
            params.insert("height", json!(1));
            params.insert("filter", json!("bilinear"));
            stack.insert_below("resize_px", params);
        })
        .unwrap();
        for x in 0..4 {
            let [r, g, b, a] = resized.pixel(x, 0);
            if a > 0 {
                assert!(r >= 253 && g <= 2 && b <= 2, "pixel {x} is {r},{g},{b},{a}");
            }
        }
        assert!((1..3).any(|x| {
            let a = resized.pixel(x, 0)[3];
            a > 0 && a < 255
        }));
    }

    #[test]
    fn resize_keeps_sixteen_bit_depth() {
        let image =
            Image::from_rgba16(2, 2, [40_000u16, 20_000, 10_000, 65_535].repeat(4)).unwrap();
        let resized = try_run(image, &Settings::default(), |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(50));
            params.insert("filter", json!("nearest"));
            stack.insert_below("resize_pct", params);
        })
        .unwrap();
        assert!(resized.is_rgba16());
        assert_eq!(
            resized.to_rgba16_vec(),
            vec![40_000, 20_000, 10_000, 65_535]
        );
    }

    #[test]
    fn quarter_turns_are_exact_and_four_clockwise_turns_restore_the_image() {
        // Distinct corners so the clockwise mapping is visible:
        // source (0, 0) lands at (height - 1 - y, x) = (0, 0) on a 2×1,
        // and source (1, 0) lands at (0, 1).
        let image = Image::from_rgba8(
            2,
            2,
            vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 200],
        )
        .unwrap();
        let clockwise = run(image.clone(), |stack| {
            stack.insert_below("rot_90cw", Params::new());
        });
        assert_eq!((clockwise.width(), clockwise.height()), (2, 2));
        assert_eq!(clockwise.pixel(1, 0), [1, 0, 0, 255]);
        assert_eq!(clockwise.pixel(1, 1), [2, 0, 0, 255]);
        assert_eq!(clockwise.pixel(0, 1), [4, 0, 0, 200]);
        assert_eq!(clockwise.pixel(0, 0), [3, 0, 0, 255]);

        let restored = run(image.clone(), |stack| {
            for _ in 0..4 {
                stack.insert_below("rot_90cw", Params::new());
            }
        });
        assert_eq!(restored.to_rgba8_vec(), image.to_rgba8_vec());

        let around = run(image.clone(), |stack| {
            stack.insert_below("rot_90cw", Params::new());
            stack.insert_below("rot_90ccw", Params::new());
        });
        assert_eq!(around.to_rgba8_vec(), image.to_rgba8_vec());

        let half = run(image.clone(), |stack| {
            stack.insert_below("rot_180", Params::new());
            stack.insert_below("rot_180", Params::new());
        });
        assert_eq!(half.to_rgba8_vec(), image.to_rgba8_vec());
        assert!(half.is_rgba16() == image.is_rgba16());
    }

    #[test]
    fn rotate_keeps_sixteen_bit_samples() {
        let image = Image::from_rgba16(1, 2, vec![1000, 2000, 3000, 4000, 5, 6, 7, 8]).unwrap();
        let turned = run(image, |stack| {
            stack.insert_below("rot_90cw", Params::new());
        });
        assert!(turned.is_rgba16());
        assert_eq!((turned.width(), turned.height()), (2, 1));
        assert_eq!(
            turned.to_rgba16_vec(),
            vec![5, 6, 7, 8, 1000, 2000, 3000, 4000]
        );
    }

    #[test]
    fn move_shifts_content_and_leaves_transparent_margin() {
        let image = Image::from_rgba8(2, 1, vec![9, 8, 7, 255, 1, 2, 3, 255]).unwrap();
        let shifted = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("dx", json!(1));
            params.insert("dy", json!(0));
            stack.insert_below("move_px", params);
        });
        assert_eq!((shifted.width(), shifted.height()), (2, 1));
        assert_eq!(shifted.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(shifted.pixel(1, 0), [9, 8, 7, 255]);

        let still = run(image, |stack| {
            stack.insert_below("move_px", Params::new());
        });
        assert_eq!(still.pixel(0, 0), [9, 8, 7, 255]);

        let by_percent = run(
            Image::from_rgba8(4, 2, [4, 0, 0, 255].repeat(8)).unwrap(),
            |stack| {
                let mut params = Params::new();
                params.insert("dx", json!(50));
                params.insert("dy", json!(0));
                stack.insert_below("move_pct", params);
            },
        );
        assert_eq!(by_percent.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(by_percent.pixel(2, 0), [4, 0, 0, 255]);
    }

    #[test]
    fn scale_keeps_the_canvas_and_the_anchor_pixel() {
        let registry = builtin_registry();
        for id in ["scale_tl", "scale_c", "scale_br"] {
            let spec = registry.spec(id).unwrap();
            assert!(spec.changes_geometry, "{id}");
        }
        let image = Image::from_rgba8(
            4,
            1,
            vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
        )
        .unwrap();
        let same = run(image.clone(), |stack| {
            stack.insert_below("scale_l", Params::new());
        });
        assert_eq!(same.to_rgba8_vec(), image.to_rgba8_vec());

        let shrunk = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(50));
            stack.insert_below("scale_l", params);
        });
        assert_eq!((shrunk.width(), shrunk.height()), (4, 1));
        assert_eq!(shrunk.pixel(0, 0), [1, 0, 0, 255]);
        assert_eq!(shrunk.pixel(2, 0), [0, 0, 0, 0]);

        let zoomed = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(200));
            stack.insert_below("scale_l", params);
        });
        // Every source pixel becomes two, the first one included.
        let row: Vec<u8> = (0..4).map(|x| zoomed.pixel(x, 0)[0]).collect();
        assert_eq!(row, vec![1, 1, 2, 2]);
        // An even canvas scales evenly around its exact middle.
        let centered = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(200));
            stack.insert_below("scale_c", params);
        });
        let row: Vec<u8> = (0..4).map(|x| centered.pixel(x, 0)[0]).collect();
        assert_eq!(row, vec![2, 2, 3, 3]);

        let mut wide = [0, 0, 0, 255].repeat(15);
        let at = (5 + 2) * 4;
        wide[at..at + 4].copy_from_slice(&[9, 8, 7, 255]);
        let marked = Image::from_rgba8(5, 3, wide).unwrap();
        let around_center = run(marked, |stack| {
            let mut params = Params::new();
            params.insert("percent", json!(250));
            stack.insert_below("scale_c", params);
        });
        assert_eq!((around_center.width(), around_center.height()), (5, 3));
        assert_eq!(around_center.pixel(2, 1), [9, 8, 7, 255]);
    }

    #[test]
    fn flatten_composites_onto_the_background_and_clears_alpha() {
        let image = Image::from_rgba8(1, 2, vec![0, 0, 0, 0, 0, 0, 255, 128]).unwrap();
        let flat = run(image, |stack| {
            stack.insert_below("flatten_alpha", Params::new());
        });
        assert_eq!(flat.pixel(0, 0), [255, 255, 255, 255]);
        let blended = flat.pixel(0, 1);
        assert_eq!(blended[3], 255);
        assert_eq!(blended[0], blended[1]);
        assert!(blended[0] < blended[2]);
    }

    #[test]
    fn aspect_crop_is_the_largest_box_at_the_anchor() {
        let image = Image::from_rgba8(4, 2, [5, 0, 0, 255].repeat(8)).unwrap();
        let centered = run(image.clone(), |stack| {
            stack.insert_below("crop_aspect", Params::new());
        });
        assert_eq!((centered.width(), centered.height()), (2, 2));
        let left = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("anchor", json!("left"));
            stack.insert_below("crop_aspect", params);
        });
        assert_eq!((left.width(), left.height()), (2, 2));
        let right = run(image, |stack| {
            let mut params = Params::new();
            params.insert("anchor", json!("right"));
            params.insert("ratio_w", json!(1));
            params.insert("ratio_h", json!(1));
            stack.insert_below("crop_aspect", params);
        });
        assert_eq!((right.width(), right.height()), (2, 2));
        let (x, _, width, height) = aspect_box(4, 2, 1, 1, Anchor::Center);
        assert_eq!((x, width, height), (1, 2, 2));
        assert_eq!(aspect_box(4, 2, 1, 1, Anchor::Left).0, 0);
        assert_eq!(aspect_box(4, 2, 1, 1, Anchor::Right).0, 2);
        assert_eq!(aspect_box(100, 50, 1, 1, Anchor::Center), (25, 0, 50, 50));
    }

    #[test]
    fn oversized_outputs_are_refused_before_allocating() {
        let image = Image::from_rgba8(2, 2, [1, 2, 3, 255].repeat(4)).unwrap();
        let tiny_cap = settings_with(OobPolicy::Clamp, 10_000);
        for func in ["resize_px", "resize_fill"] {
            let err = try_run(image.clone(), &tiny_cap, |stack| {
                let mut params = Params::new();
                params.insert("width", json!(100_000));
                params.insert("height", json!(100_000));
                stack.insert_below(func, params);
            })
            .unwrap_err();
            assert_eq!(err.code, ErrorCode::TooLarge, "{func}");
        }
    }
}
