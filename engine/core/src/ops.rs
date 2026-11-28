//! Native operations for the first batch: geometry plus name, format, and save.

use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::io::{self, atomic_write};
use crate::output::OutputFormat;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation, SaveAction, SaveRecord};
use crate::registry::{Backend, Category, OpSpec, Registry, Slot};
use crate::settings::OobPolicy;
use crate::value::{Rgba, Value};

pub fn register(registry: &mut Registry) -> Result<()> {
    let ops: Vec<Box<dyn Operation>> = vec![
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
        Box::new(TextOp),
        Box::new(SetName),
        Box::new(SetFormat),
        Box::new(Save),
    ];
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
                            .label("Width"),
                    )
                    .param(
                        Param::int("height")
                            .default_int(1)
                            .limit(1.0, 100_000.0)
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
                        .label("Width"),
                );
            }
            ResizeMode::Height => {
                spec = spec.param(
                    Param::int("height")
                        .default_int(1)
                        .limit(1.0, 100_000.0)
                        .label("Height"),
                );
            }
            ResizeMode::Long | ResizeMode::Short => {
                spec = spec.param(
                    Param::int("length")
                        .default_int(1)
                        .limit(1.0, 100_000.0)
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
            )?;
            return Ok(());
        }
        let (width, height) = target_size(self.0, ctx)?;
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
        return Ok(image.to_rgba8_image());
    }
    let (width, height) = fit_within(image.width(), image.height(), long_edge, long_edge, false);
    resample(image, width, height, FilterType::Triangle)
}

fn resample(image: &Image, width: u32, height: u32, filter: FilterType) -> Result<Image> {
    if image.width() == width && image.height() == height {
        return Ok(image.to_rgba8_image());
    }
    let buffer = image.to_rgba8_vec();
    let rgba = RgbaImage::from_raw(image.width(), image.height(), buffer).ok_or_else(|| {
        EngineError::new(
            ErrorCode::Encode,
            "pixel buffer does not match the image size",
        )
    })?;
    let scaled = DynamicImage::ImageRgba8(rgba).resize_exact(width, height, filter);
    let mut out = Image::from_rgba8(width, height, scaled.into_rgba8().into_raw())?;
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
        geometry(id, name, "crop").param(Param::rect("rect", [0.0, 0.0, 100.0, 100.0]).label("Box"))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let rect = ctx.numbers("rect", 4)?;
        let (x, y, w, h) = if self.0 {
            (
                pct(rect[0], ctx.image.width()),
                pct(rect[1], ctx.image.height()),
                pct(rect[2], ctx.image.width()).max(1),
                pct(rect[3], ctx.image.height()).max(1),
            )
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

fn crop_pixels(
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
    let src = image.to_rgba8_vec();
    let mut dst = vec![0; (out_w * out_h * 4) as usize];
    for row in 0..out_h {
        let src_row = ((y0 as u32 + row) * image.width() + x0 as u32) as usize * 4;
        let dst_row = (row * out_w) as usize * 4;
        let bytes = (out_w * 4) as usize;
        dst[dst_row..dst_row + bytes].copy_from_slice(&src[src_row..src_row + bytes]);
    }
    let mut out = Image::from_rgba8(out_w, out_h, dst)?;
    out.metadata = image.metadata.clone();
    Ok(out)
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
        let width = ctx.image.width();
        let height = ctx.image.height();
        let src = ctx.image.to_rgba8_vec();
        let mut dst = vec![0; src.len()];
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = if self.0 {
                    (width - 1 - x, y)
                } else {
                    (x, height - 1 - y)
                };
                let from = ((y * width + x) * 4) as usize;
                let to = ((dy * width + dx) * 4) as usize;
                dst[to..to + 4].copy_from_slice(&src[from..from + 4]);
            }
        }
        let mut out = Image::from_rgba8(width, height, dst)?;
        out.metadata = ctx.image.metadata.clone();
        *ctx.image = out;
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
        ctx.output.apply_format(ctx.spec, ctx.params)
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
                    background: Rgba::new(255, 255, 255, 255),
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
pub fn resize_fill(image: &Image, box_w: u32, box_h: u32, filter: FilterType) -> Result<Image> {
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
}
