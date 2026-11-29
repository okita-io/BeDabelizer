//! Geometry and the point and rect values those operations consume.

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::ops::{self, crop_pixels};
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::settings::Settings;
use crate::value::{Rgba, Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(Point));
    ops.push(Box::new(RectOp));
    ops.push(Box::new(CropRect));
    ops.push(Box::new(CropContent));
    ops.push(Box::new(Extend(ExtendMode::Pixels)));
    ops.push(Box::new(Extend(ExtendMode::Percent)));
    ops.push(Box::new(Extend(ExtendMode::Size)));
    ops.push(Box::new(Extend(ExtendMode::Aspect)));
    ops.push(Box::new(ResizeCanvas(false)));
    ops.push(Box::new(ResizeCanvas(true)));
    ops.push(Box::new(MovePoint));
    ops.push(Box::new(Mirror(true)));
    ops.push(Box::new(Mirror(false)));
    ops.push(Box::new(Tile));
}

struct Point;
struct RectOp;
struct CropRect;
struct CropContent;
struct Extend(ExtendMode);
struct MovePoint;
struct Mirror(bool);
struct Tile;

#[derive(Clone, Copy)]
enum ExtendMode {
    Pixels,
    Percent,
    Size,
    Aspect,
}

fn values(id: &'static str, name: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Values, Backend::Native)
}

fn geometry(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Geometry, Backend::Native)
        .family(family)
        .geometry()
}

fn pad_param(key: &'static str, label: &'static str) -> Param {
    Param::int(key)
        .default_int(0)
        .limit(0.0, 100_000.0)
        .pixels()
        .label(label)
}

impl Operation for Point {
    fn spec(&self) -> OpSpec {
        values("point", "Point")
            .param(Param::point("point", [0.0, 0.0]).pixels().label("Point"))
            .output(Slot::required("point", ValueKind::Point))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let pair = ctx.numbers("point", 2)?;
        ctx.produce(
            "point",
            Value::Point {
                x: pair[0],
                y: pair[1],
            },
        );
        Ok(())
    }
}

impl Operation for RectOp {
    fn spec(&self) -> OpSpec {
        values("rect", "Rect")
            .param(
                Param::rect("rect", [0.0, 0.0, 1.0, 1.0])
                    .pixels()
                    .label("Box"),
            )
            .output(Slot::required("rect", ValueKind::Rect))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let rect = ctx.numbers("rect", 4)?;
        ctx.produce(
            "rect",
            Value::Rect {
                x: rect[0],
                y: rect[1],
                width: rect[2],
                height: rect[3],
            },
        );
        Ok(())
    }
}

impl Operation for CropRect {
    fn spec(&self) -> OpSpec {
        geometry("crop_rect", "Crop (box)", "crop").input(Slot::required("rect", ValueKind::Rect))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::Rect {
            x,
            y,
            width,
            height,
        } = ctx.inputs.get("rect").ok_or_else(|| {
            EngineError::new(ErrorCode::NoProducer, "crop needs a rect from a line above")
        })?
        else {
            return Err(EngineError::new(
                ErrorCode::BindingBroken,
                "crop rect input is not a rect",
            ));
        };
        *ctx.image = crop_pixels(
            ctx.image,
            x.round() as i64,
            y.round() as i64,
            width.round() as i64,
            height.round() as i64,
            ctx.settings.oob_policy,
        )?;
        Ok(())
    }
}

impl Operation for CropContent {
    fn spec(&self) -> OpSpec {
        geometry("crop_content", "Crop (content bounds)", "crop")
            .output(Slot::required("rect", ValueKind::Rect))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (x, y, width, height) = content_box(ctx.image);
        ctx.produce(
            "rect",
            Value::Rect {
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
            },
        );
        if width == ctx.image.width() && height == ctx.image.height() && x == 0 && y == 0 {
            return Ok(());
        }
        *ctx.image = ctx.image.crop_region(x, y, width, height)?;
        Ok(())
    }
}

/// Tight box around pixels that are not a transparent or uniform margin.
/// A fully empty or uniform image keeps a 1×1 box at the top left.
fn content_box(image: &Image) -> (u32, u32, u32, u32) {
    let pixels = image.to_rgba8_vec();
    let width = image.width();
    let height = image.height();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let margin = at(0, 0);
    let content = |pixel: [u8; 4]| pixel[3] > 0 && pixel != margin;
    let mut top = 0;
    let mut bottom = height;
    let mut left = 0;
    let mut right = width;
    while top + 1 < bottom && (left..right).all(|x| !content(at(x, top))) {
        top += 1;
    }
    while bottom > top + 1 && (left..right).all(|x| !content(at(x, bottom - 1))) {
        bottom -= 1;
    }
    while left + 1 < right && (top..bottom).all(|y| !content(at(left, y))) {
        left += 1;
    }
    while right > left + 1 && (top..bottom).all(|y| !content(at(right - 1, y))) {
        right -= 1;
    }
    (left, top, right - left, bottom - top)
}

impl Operation for Extend {
    fn spec(&self) -> OpSpec {
        let mut spec = match self.0 {
            ExtendMode::Pixels => geometry("extend_px", "Extend canvas (pixels)", "extend")
                .param(pad_param("left", "Left"))
                .param(pad_param("right", "Right"))
                .param(pad_param("top", "Top"))
                .param(pad_param("bottom", "Bottom")),
            ExtendMode::Percent => geometry("extend_pct", "Extend canvas (percent)", "extend")
                .param(
                    Param::percent("left")
                        .default_num(0.0)
                        .limit(0.0, 1000.0)
                        .label("Left"),
                )
                .param(
                    Param::percent("right")
                        .default_num(0.0)
                        .limit(0.0, 1000.0)
                        .label("Right"),
                )
                .param(
                    Param::percent("top")
                        .default_num(0.0)
                        .limit(0.0, 1000.0)
                        .label("Top"),
                )
                .param(
                    Param::percent("bottom")
                        .default_num(0.0)
                        .limit(0.0, 1000.0)
                        .label("Bottom"),
                ),
            ExtendMode::Size => geometry("extend_size", "Extend canvas (to size)", "extend")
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
                )
                .param(ops::anchor_param()),
            ExtendMode::Aspect => {
                geometry("extend_aspect", "Extend canvas (aspect ratio)", "extend")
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
                    .param(ops::anchor_param())
            }
        };
        spec = spec
            .param(
                Param::color("background", [0, 0, 0, 0])
                    .label("Fill")
                    .help("Color of the new area. A color input overrides this."),
            )
            .input(Slot::optional("color", ValueKind::Color));
        spec
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let (canvas_w, canvas_h, origin_x, origin_y) = match self.0 {
            ExtendMode::Pixels => {
                let left = ctx.i64("left")?.max(0);
                let right = ctx.i64("right")?.max(0);
                let top = ctx.i64("top")?.max(0);
                let bottom = ctx.i64("bottom")?.max(0);
                (
                    add_px(width, left + right)?,
                    add_px(height, top + bottom)?,
                    left,
                    top,
                )
            }
            ExtendMode::Percent => {
                let left = percent_px(ctx.f64("left")?, width);
                let right = percent_px(ctx.f64("right")?, width);
                let top = percent_px(ctx.f64("top")?, height);
                let bottom = percent_px(ctx.f64("bottom")?, height);
                (
                    add_px(width, left + right)?,
                    add_px(height, top + bottom)?,
                    left,
                    top,
                )
            }
            ExtendMode::Size => {
                let target_w = u32::try_from(ctx.i64("width")?.max(1)).unwrap_or(u32::MAX);
                let target_h = u32::try_from(ctx.i64("height")?.max(1)).unwrap_or(u32::MAX);
                let canvas_w = target_w.max(width);
                let canvas_h = target_h.max(height);
                let anchor = ops::Anchor::parse(&ctx.string("anchor")?)?;
                let (ox, oy) = place_origin(anchor, canvas_w, canvas_h, width, height);
                (canvas_w, canvas_h, ox, oy)
            }
            ExtendMode::Aspect => {
                let (canvas_w, canvas_h) = aspect_canvas(
                    width,
                    height,
                    ctx.i64("ratio_w")?.max(1),
                    ctx.i64("ratio_h")?.max(1),
                );
                let anchor = ops::Anchor::parse(&ctx.string("anchor")?)?;
                let (ox, oy) = place_origin(anchor, canvas_w, canvas_h, width, height);
                (canvas_w, canvas_h, ox, oy)
            }
        };
        guard_pixels(canvas_w, canvas_h, ctx.settings)?;
        let fill = fill_color(ctx)?;
        *ctx.image = ctx.image.place(
            canvas_w,
            canvas_h,
            origin_x,
            origin_y,
            [fill.r, fill.g, fill.b, fill.a],
        )?;
        Ok(())
    }
}

fn fill_color(ctx: &Ctx<'_>) -> Result<Rgba> {
    if let Some(Value::Color(color)) = ctx.inputs.get("color") {
        return Ok(*color);
    }
    ctx.color("background")
}

fn percent_px(percent: f64, size: u32) -> i64 {
    (percent.max(0.0) / 100.0 * f64::from(size)).round() as i64
}

fn add_px(size: u32, extra: i64) -> Result<u32> {
    u32::try_from(i64::from(size) + extra.max(0))
        .map_err(|_| EngineError::new(ErrorCode::TooLarge, "the extended canvas is too large"))
}

/// Set the canvas to an exact size in pixels without scaling the picture. The anchor says
/// which part of the picture keeps its place: a larger canvas adds space on the other
/// sides, filled with the fill color, and a smaller one cuts the picture away on the other
/// sides. A size of 0 keeps that side as it is.
///
/// `ResizeCanvas(true)` takes the size as a percent of the current size instead.
struct ResizeCanvas(bool);

impl Operation for ResizeCanvas {
    fn spec(&self) -> OpSpec {
        let spec = if self.0 {
            geometry("canvas_pct", "Resize canvas (percent)", "canvas")
                .param(
                    Param::percent("width")
                        .default_num(100.0)
                        .limit(1.0, 1000.0)
                        .label("Width")
                        .help("New canvas width as a percent of the current width."),
                )
                .param(
                    Param::percent("height")
                        .default_num(100.0)
                        .limit(1.0, 1000.0)
                        .label("Height")
                        .help("New canvas height as a percent of the current height."),
                )
        } else {
            geometry("canvas_size", "Resize canvas (pixels)", "canvas")
                .param(
                    Param::int("width")
                        .default_int(0)
                        .limit(0.0, 100_000.0)
                        .pixels()
                        .label("Width")
                        .help("New canvas width in pixels. 0 keeps the current width."),
                )
                .param(
                    Param::int("height")
                        .default_int(0)
                        .limit(0.0, 100_000.0)
                        .pixels()
                        .label("Height")
                        .help("New canvas height in pixels. 0 keeps the current height."),
                )
        };
        spec.param(ops::anchor_param())
            .param(
                Param::color("background", [0, 0, 0, 0])
                    .label("Fill")
                    .help("Color of any new area. A color input overrides this."),
            )
            .input(Slot::optional("color", ValueKind::Color))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let pick = |value: i64, current: u32| {
            if value <= 0 {
                current
            } else {
                u32::try_from(value).unwrap_or(u32::MAX)
            }
        };
        let (canvas_w, canvas_h) = if self.0 {
            // A percent of the current size, rounded, and never below one pixel.
            let share = |percent: f64, size: u32| {
                (f64::from(size) * percent / 100.0).round().max(1.0) as u32
            };
            (
                share(ctx.f64("width")?, width),
                share(ctx.f64("height")?, height),
            )
        } else {
            (
                pick(ctx.i64("width")?, width),
                pick(ctx.i64("height")?, height),
            )
        };
        guard_pixels(canvas_w, canvas_h, ctx.settings)?;
        let anchor = ctx.string("anchor")?;
        // How far along each axis the anchor sits: 0 at the left or top, 2 at the right or
        // bottom, 1 in the middle. The picture's offset is that share of the size change,
        // which is negative when the canvas shrinks.
        let along_x = if anchor.ends_with("left") {
            0
        } else if anchor.ends_with("right") {
            2
        } else {
            1
        };
        let along_y = if anchor.starts_with("top") {
            0
        } else if anchor.starts_with("bottom") {
            2
        } else {
            1
        };
        let origin = |canvas: u32, size: u32, along: i64| {
            ((i64::from(canvas) - i64::from(size)) * along).div_euclid(2)
        };
        let fill = fill_color(ctx)?;
        *ctx.image = ctx.image.place(
            canvas_w,
            canvas_h,
            origin(canvas_w, width, along_x),
            origin(canvas_h, height, along_y),
            [fill.r, fill.g, fill.b, fill.a],
        )?;
        Ok(())
    }
}

fn place_origin(
    anchor: ops::Anchor,
    canvas_w: u32,
    canvas_h: u32,
    width: u32,
    height: u32,
) -> (i64, i64) {
    let spare_x = i64::from(canvas_w.saturating_sub(width));
    let spare_y = i64::from(canvas_h.saturating_sub(height));
    let (ax, ay) = anchor.pixel(canvas_w, canvas_h);
    let x = if canvas_w <= 1 {
        0
    } else {
        spare_x * ax / i64::from(canvas_w - 1)
    };
    let y = if canvas_h <= 1 {
        0
    } else {
        spare_y * ay / i64::from(canvas_h - 1)
    };
    (x.clamp(0, spare_x), y.clamp(0, spare_y))
}

fn aspect_canvas(width: u32, height: u32, ratio_w: i64, ratio_h: i64) -> (u32, u32) {
    let ratio_w = ratio_w.max(1);
    let ratio_h = ratio_h.max(1);
    let width = i64::from(width.max(1));
    let height = i64::from(height.max(1));
    let canvas_w = width.max(height * ratio_w / ratio_h).max(1);
    let canvas_h = height.max(canvas_w * ratio_h / ratio_w).max(1);
    let canvas_w = canvas_w.max(canvas_h * ratio_w / ratio_h);
    (
        u32::try_from(canvas_w).unwrap_or(u32::MAX),
        u32::try_from(canvas_h).unwrap_or(u32::MAX),
    )
}

fn guard_pixels(width: u32, height: u32, settings: &Settings) -> Result<()> {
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

impl Operation for MovePoint {
    fn spec(&self) -> OpSpec {
        geometry("move_point", "Move (to point)", "move")
            .input(Slot::required("point", ValueKind::Point))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let Value::Point { x, y } = ctx.inputs.get("point").ok_or_else(|| {
            EngineError::new(
                ErrorCode::NoProducer,
                "move needs a point from a line above",
            )
        })?
        else {
            return Err(EngineError::new(
                ErrorCode::BindingBroken,
                "move point input is not a point",
            ));
        };
        let dx = x.round() as i64;
        let dy = y.round() as i64;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        *ctx.image = ctx.image.remap(width, height, |px, py| {
            let sx = i64::from(px) - dx;
            let sy = i64::from(py) - dy;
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

impl Operation for Mirror {
    fn spec(&self) -> OpSpec {
        if self.0 {
            geometry("mirror_lr", "Mirror (left to right)", "mirror")
        } else {
            geometry("mirror_tb", "Mirror (top to bottom)", "mirror")
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let horizontal = self.0;
        let (width, height) = (ctx.image.width(), ctx.image.height());
        *ctx.image = ctx.image.remap(width, height, |x, y| {
            Some(if horizontal {
                let src_x = if x < width.div_ceil(2) {
                    x
                } else {
                    width - 1 - x
                };
                (src_x, y)
            } else {
                let src_y = if y < height.div_ceil(2) {
                    y
                } else {
                    height - 1 - y
                };
                (x, src_y)
            })
        });
        Ok(())
    }
}

impl Operation for Tile {
    fn spec(&self) -> OpSpec {
        geometry("tile", "Tile", "tile")
            .param(
                Param::int("columns")
                    .default_int(1)
                    .limit(1.0, 1000.0)
                    .label("Columns"),
            )
            .param(
                Param::int("rows")
                    .default_int(1)
                    .limit(1.0, 1000.0)
                    .label("Rows"),
            )
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let columns = u32::try_from(ctx.i64("columns")?.max(1)).unwrap_or(1);
        let rows = u32::try_from(ctx.i64("rows")?.max(1)).unwrap_or(1);
        let (width, height) = (ctx.image.width(), ctx.image.height());
        let canvas_w = width.saturating_mul(columns).max(1);
        let canvas_h = height.saturating_mul(rows).max(1);
        guard_pixels(canvas_w, canvas_h, ctx.settings)?;
        *ctx.image = ctx
            .image
            .remap(canvas_w, canvas_h, |x, y| Some((x % width, y % height)));
        Ok(())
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
    fn crop_rect_uses_the_rect_above_and_alerts_without_one() {
        let registry = builtin_registry();
        let mut bare = Stack::new();
        bare.insert_below("crop_rect", Params::new());
        let alerts = bare.alerts(&registry, &Backends::native_only());
        assert!(
            alerts
                .iter()
                .any(|alert| alert.code == ErrorCode::NoProducer)
        );

        let image =
            Image::from_rgba8(3, 1, vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255]).unwrap();
        let cropped = run(image, |stack| {
            let mut params = Params::new();
            params.insert("rect", json!([1, 0, 1, 1]));
            stack.insert_below("rect", params);
            stack.insert_below("crop_rect", Params::new());
        });
        assert_eq!((cropped.width(), cropped.height()), (1, 1));
        assert_eq!(cropped.pixel(0, 0), [2, 0, 0, 255]);
    }

    #[test]
    fn crop_content_drops_a_transparent_margin_and_reports_the_box() {
        let image = Image::from_rgba8(3, 1, vec![0, 0, 0, 0, 9, 0, 0, 255, 0, 0, 0, 0]).unwrap();
        let mut stack = Stack::new();
        stack.insert_below("crop_content", Params::new());
        let result = execute(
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
        .unwrap();
        assert_eq!((result.image.width(), result.image.height()), (1, 1));
        assert_eq!(result.image.pixel(0, 0), [9, 0, 0, 255]);
    }

    #[test]
    fn extend_adds_a_filled_margin_and_keeps_the_original_pixels() {
        let image = Image::from_rgba8(2, 1, vec![1, 0, 0, 255, 2, 0, 0, 255]).unwrap();
        let extended = run(image, |stack| {
            let mut params = Params::new();
            params.insert("left", json!(1));
            params.insert("background", json!("#ffffffff"));
            stack.insert_below("extend_px", params);
        });
        assert_eq!((extended.width(), extended.height()), (3, 1));
        assert_eq!(extended.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(extended.pixel(1, 0), [1, 0, 0, 255]);
        assert_eq!(extended.pixel(2, 0), [2, 0, 0, 255]);

        let square = run(
            Image::from_rgba8(2, 1, vec![4, 0, 0, 255, 5, 0, 0, 255]).unwrap(),
            |stack| {
                stack.insert_below("extend_aspect", Params::new());
            },
        );
        assert_eq!((square.width(), square.height()), (2, 2));
    }

    #[test]
    fn move_point_mirrors_and_tile_follow_their_formulas() {
        let image = Image::from_rgba8(2, 1, vec![8, 0, 0, 255, 9, 0, 0, 255]).unwrap();
        let moved = run(image.clone(), |stack| {
            let mut params = Params::new();
            params.insert("point", json!([1, 0]));
            stack.insert_below("point", params);
            stack.insert_below("move_point", Params::new());
        });
        assert_eq!(moved.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(moved.pixel(1, 0), [8, 0, 0, 255]);

        let mirrored = run(image.clone(), |stack| {
            stack.insert_below("mirror_lr", Params::new());
        });
        assert_eq!(mirrored.pixel(0, 0), [8, 0, 0, 255]);
        assert_eq!(mirrored.pixel(1, 0), [8, 0, 0, 255]);

        let tiled = run(image, |stack| {
            let mut params = Params::new();
            params.insert("columns", json!(2));
            params.insert("rows", json!(1));
            stack.insert_below("tile", params);
        });
        assert_eq!((tiled.width(), tiled.height()), (4, 1));
        assert_eq!(tiled.pixel(0, 0), [8, 0, 0, 255]);
        assert_eq!(tiled.pixel(2, 0), [8, 0, 0, 255]);
        assert_eq!(tiled.pixel(3, 0), [9, 0, 0, 255]);
    }
}
