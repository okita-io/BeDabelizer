//! Operations that need OpenCV. They are always in the registry so a stack that uses one
//! opens anywhere, but they run only when the engine is built with `--features opencv`.
//! Without it, `Backends::available()` reports OpenCV missing, the catalog hides these
//! operations, and a line that uses one shows a backend alert.

use crate::error::{EngineError, ErrorCode, Result};
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::ValueKind;

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    for kind in [
        Kind::Orb,
        Kind::MatchFeatures,
        Kind::Faces,
        Kind::Inpaint,
        Kind::Clahe,
        Kind::GrabCut,
    ] {
        ops.push(Box::new(OpenCvOp(kind)));
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Orb,
    MatchFeatures,
    Faces,
    Inpaint,
    Clahe,
    GrabCut,
}

struct OpenCvOp(Kind);

fn spec(id: &'static str, name: &'static str, family: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Features, Backend::OpenCv).family(family)
}

impl Operation for OpenCvOp {
    fn spec(&self) -> OpSpec {
        match self.0 {
            Kind::Orb => spec("cv_orb_keypoints", "Find keypoints (ORB)", "cv_find")
                .output(Slot::required("points", ValueKind::PointList))
                .param(
                    Param::int("count")
                        .default_int(500)
                        .limit(1.0, 100_000.0)
                        .label("Most"),
                ),
            Kind::MatchFeatures => spec(
                "cv_match_features",
                "Find image (feature match)",
                "cv_find",
            )
            .output(Slot::required("rect", ValueKind::Rect))
            .output(Slot::required("points", ValueKind::PointList))
            .param(
                Param::path("template", "")
                    .label("Image to find")
                    .help("Found at any size or rotation, unlike template matching."),
            )
            .param(
                Param::int("min_matches")
                    .default_int(10)
                    .limit(1.0, 10_000.0)
                    .label("Fewest matches")
                    .help("Below this nothing is produced."),
            ),
            Kind::Faces => spec("cv_detect_faces", "Find faces (cascade)", "cv_find")
                .output(Slot::required("boxes", ValueKind::RectList))
                .output(Slot::required("largest", ValueKind::Rect))
                .param(
                    Param::path("cascade", "")
                        .label("Cascade file")
                        .help("An OpenCV Haar or LBP cascade XML, such as haarcascade_frontalface_default.xml."),
                )
                .param(
                    Param::float("scale_step")
                        .default_num(1.1)
                        .limit(1.01, 2.0)
                        .label("Scale step"),
                )
                .param(
                    Param::int("neighbors")
                        .default_int(4)
                        .limit(0.0, 50.0)
                        .label("Neighbors")
                        .help("Higher finds fewer, surer faces."),
                )
                .param(
                    Param::int("min_size")
                        .default_int(30)
                        .pixels()
                        .limit(1.0, 10_000.0)
                        .label("Smallest face"),
                ),
            Kind::Inpaint => spec("cv_inpaint", "Remove selected (inpaint)", "cv_repair")
                .input(Slot::required("mask", ValueKind::Mask))
                .param(
                    Param::float("radius")
                        .default_num(5.0)
                        .pixels()
                        .limit(1.0, 100.0)
                        .label("Radius"),
                )
                .param(
                    Param::choices("method", &["telea", "navier_stokes"], "telea")
                        .label("Method"),
                ),
            Kind::Clahe => spec("cv_clahe", "Local contrast (CLAHE)", "cv_tone")
                .input(Slot::optional("mask", ValueKind::Mask))
                .param(
                    Param::float("clip")
                        .default_num(2.0)
                        .limit(0.0, 40.0)
                        .label("Clip limit"),
                )
                .param(
                    Param::int("tiles")
                        .default_int(8)
                        .limit(1.0, 64.0)
                        .label("Tiles")
                        .help("The image is split into this many tiles on each side."),
                ),
            Kind::GrabCut => spec("cv_grabcut", "Select object (GrabCut)", "cv_select")
                .input(Slot::required("rect", ValueKind::Rect))
                .output(Slot::required("mask", ValueKind::Mask))
                .param(
                    Param::int("iterations")
                        .default_int(5)
                        .limit(1.0, 50.0)
                        .label("Iterations"),
                ),
        }
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        run(self.0, ctx)
    }
}

#[cfg(not(feature = "opencv"))]
fn run(_: Kind, _: &mut Ctx<'_>) -> Result<()> {
    Err(EngineError::new(
        ErrorCode::BackendMissing,
        "this engine was built without OpenCV",
    ))
}

#[cfg(feature = "opencv")]
fn run(kind: Kind, ctx: &mut Ctx<'_>) -> Result<()> {
    match kind {
        Kind::Orb => cv::orb(ctx),
        Kind::MatchFeatures => cv::match_features(ctx),
        Kind::Faces => cv::faces(ctx),
        Kind::Inpaint => cv::inpaint(ctx),
        Kind::Clahe => cv::clahe(ctx),
        Kind::GrabCut => cv::grabcut(ctx),
    }
}

#[cfg(feature = "opencv")]
mod cv {
    use opencv::core::{self as cvcore, Mat, Ptr, Rect, Size, Vec4b, Vector, no_array};
    use opencv::prelude::*;
    use opencv::{features2d, imgproc, objdetect, photo};

    use super::{EngineError, ErrorCode, Result};
    use crate::filters::{blend, optional_mask};
    use crate::image::Image;
    use crate::pipeline::Ctx;
    use crate::value::{Mask, PointF, RectF, Value};

    fn fail(error: opencv::Error) -> EngineError {
        EngineError::new(ErrorCode::BackendFailed, format!("OpenCV: {error}"))
    }

    trait Cv<T> {
        fn cv(self) -> Result<T>;
    }

    impl<T> Cv<T> for opencv::Result<T> {
        fn cv(self) -> Result<T> {
            self.map_err(fail)
        }
    }

    fn rgba(image: &Image) -> Result<Mat> {
        let bytes = image.to_rgba8_vec();
        let rows = i32::try_from(image.height()).unwrap_or(i32::MAX);
        let cols = i32::try_from(image.width()).unwrap_or(i32::MAX);
        Mat::new_rows_cols_with_bytes::<Vec4b>(rows, cols, &bytes)
            .cv()?
            .try_clone()
            .cv()
    }

    fn convert(src: &Mat, code: i32) -> Result<Mat> {
        let mut dst = Mat::default();
        imgproc::cvt_color_def(src, &mut dst, code).cv()?;
        Ok(dst)
    }

    fn gray(image: &Image) -> Result<Mat> {
        convert(&rgba(image)?, imgproc::COLOR_RGBA2GRAY)
    }

    /// Put an RGB result back, keeping the alpha of the current image and blending by mask.
    fn set_rgb(ctx: &mut Ctx<'_>, rgb: &Mat) -> Result<()> {
        let mask = optional_mask(ctx)?.cloned();
        let source = ctx.image.to_rgba8_vec();
        let bytes = rgb.data_bytes().cv()?;
        if bytes.len() != source.len() / 4 * 3 {
            return Err(EngineError::new(
                ErrorCode::BackendFailed,
                "OpenCV returned an image of a different size",
            ));
        }
        let mut next = source.clone();
        for (pixel, color) in next.chunks_exact_mut(4).zip(bytes.chunks_exact(3)) {
            pixel[..3].copy_from_slice(color);
        }
        blend(&mut next, &source, mask.as_ref());
        let mut image = Image::from_rgba8(ctx.image.width(), ctx.image.height(), next)?;
        image.metadata = ctx.image.metadata.clone();
        image.orientation = ctx.image.orientation;
        *ctx.image = image;
        Ok(())
    }

    fn rect_value(rect: RectF) -> Value {
        Value::Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }

    fn template(ctx: &Ctx<'_>) -> Result<Mat> {
        let path = ctx.string("template")?;
        let image = crate::composite::load_layer(&path, ctx)?;
        let mut mat = gray(&image)?;
        if ctx.scale < 1.0 {
            let mut small = Mat::default();
            imgproc::resize(
                &mat,
                &mut small,
                Size::new(0, 0),
                ctx.scale,
                ctx.scale,
                imgproc::INTER_AREA,
            )
            .cv()?;
            mat = small;
        }
        Ok(mat)
    }

    pub fn orb(ctx: &mut Ctx<'_>) -> Result<()> {
        let count = i32::try_from(ctx.i64("count")?.max(1)).unwrap_or(500);
        let mut detector = features2d::ORB::create_def().cv()?;
        detector.set_max_features(count).cv()?;
        let mut keypoints = Vector::new();
        detector
            .detect_def(&gray(ctx.image)?, &mut keypoints)
            .cv()?;
        let points = keypoints
            .iter()
            .map(|keypoint| {
                let pt = keypoint.pt();
                PointF {
                    x: f64::from(pt.x),
                    y: f64::from(pt.y),
                }
            })
            .collect();
        ctx.produce("points", Value::PointList(points));
        Ok(())
    }

    pub fn match_features(ctx: &mut Ctx<'_>) -> Result<()> {
        let template = template(ctx)?;
        let scene = gray(ctx.image)?;
        let mut detector = features2d::ORB::create_def().cv()?;
        let (mut kp_t, mut kp_s) = (Vector::new(), Vector::new());
        let (mut des_t, mut des_s) = (Mat::default(), Mat::default());
        detector
            .detect_and_compute_def(&template, &no_array(), &mut kp_t, &mut des_t)
            .cv()?;
        detector
            .detect_and_compute_def(&scene, &no_array(), &mut kp_s, &mut des_s)
            .cv()?;
        let min_matches = usize::try_from(ctx.i64("min_matches")?.max(1)).unwrap_or(10);
        if des_t.empty() || des_s.empty() {
            ctx.warn("Find image (feature match): no features in the image or template");
            return Ok(());
        }
        let matcher = features2d::BFMatcher::create(cvcore::NORM_HAMMING, true).cv()?;
        let mut matches = Vector::new();
        matcher
            .train_match(&des_t, &des_s, &mut matches, &no_array())
            .cv()?;
        let mut matches: Vec<_> = matches.iter().collect();
        matches.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        // Keep the closer half, which drops most wrong pairings.
        let keep = (matches.len() / 2).max(min_matches.min(matches.len()));
        matches.truncate(keep);
        if matches.len() < min_matches {
            ctx.warn(format!(
                "Find image (feature match): {} matches, fewer than {min_matches}",
                matches.len()
            ));
            return Ok(());
        }
        let mut points = Vec::new();
        for pair in &matches {
            let index = usize::try_from(pair.train_idx).unwrap_or(0);
            let pt = kp_s.get(index).cv()?.pt();
            points.push(PointF {
                x: f64::from(pt.x),
                y: f64::from(pt.y),
            });
        }
        let (mut x0, mut y0) = (f64::MAX, f64::MAX);
        let (mut x1, mut y1) = (f64::MIN, f64::MIN);
        for point in &points {
            x0 = x0.min(point.x);
            y0 = y0.min(point.y);
            x1 = x1.max(point.x);
            y1 = y1.max(point.y);
        }
        ctx.produce(
            "rect",
            rect_value(RectF {
                x: x0.floor(),
                y: y0.floor(),
                width: (x1 - x0).ceil().max(1.0),
                height: (y1 - y0).ceil().max(1.0),
            }),
        );
        ctx.produce("points", Value::PointList(points));
        Ok(())
    }

    pub fn faces(ctx: &mut Ctx<'_>) -> Result<()> {
        let path = ctx.string("cascade")?;
        if path.is_empty() || !std::path::Path::new(&path).is_file() {
            return Err(EngineError::new(
                ErrorCode::FileMissing,
                format!("cascade file \"{path}\" does not exist"),
            ));
        }
        let mut classifier = objdetect::CascadeClassifier::new(&path).cv()?;
        let min = i32::try_from(ctx.i64("min_size")?.max(1)).unwrap_or(30);
        let mut found = Vector::<Rect>::new();
        classifier
            .detect_multi_scale(
                &gray(ctx.image)?,
                &mut found,
                ctx.f64("scale_step")?,
                i32::try_from(ctx.i64("neighbors")?).unwrap_or(4),
                objdetect::CASCADE_SCALE_IMAGE,
                Size::new(min, min),
                Size::new(0, 0),
            )
            .cv()?;
        let mut boxes: Vec<RectF> = found
            .iter()
            .map(|rect| RectF {
                x: f64::from(rect.x),
                y: f64::from(rect.y),
                width: f64::from(rect.width),
                height: f64::from(rect.height),
            })
            .collect();
        boxes.sort_by(|a, b| {
            (b.width * b.height)
                .total_cmp(&(a.width * a.height))
                .then(a.y.total_cmp(&b.y))
                .then(a.x.total_cmp(&b.x))
        });
        if let Some(first) = boxes.first() {
            ctx.produce("largest", rect_value(*first));
        } else {
            ctx.warn("Find faces found no face");
        }
        ctx.produce("boxes", Value::RectList(boxes));
        Ok(())
    }

    fn mask_mat(mask: &Mask) -> Result<Mat> {
        let rows = i32::try_from(mask.height).unwrap_or(i32::MAX);
        let cols = i32::try_from(mask.width).unwrap_or(i32::MAX);
        Mat::new_rows_cols_with_bytes::<u8>(rows, cols, &mask.data)
            .cv()?
            .try_clone()
            .cv()
    }

    pub fn inpaint(ctx: &mut Ctx<'_>) -> Result<()> {
        let Some(Value::Mask(mask)) = ctx.inputs.get("mask").cloned() else {
            return Err(EngineError::new(
                ErrorCode::NoProducer,
                "inpaint needs a selection from a line above",
            ));
        };
        if mask.is_stale(ctx.image.width(), ctx.image.height()) {
            return Err(EngineError::new(
                ErrorCode::MaskStale,
                "the mask was built for a different image size",
            ));
        }
        let rgb = convert(&rgba(ctx.image)?, imgproc::COLOR_RGBA2RGB)?;
        let flags = if ctx.string("method")? == "navier_stokes" {
            photo::INPAINT_NS
        } else {
            photo::INPAINT_TELEA
        };
        let mut out = Mat::default();
        photo::inpaint(&rgb, &mask_mat(&mask)?, &mut out, ctx.f64("radius")?, flags).cv()?;
        set_rgb_unmasked(ctx, &out)
    }

    /// `set_rgb` without the optional mask: inpaint's mask is where it paints, not a blend.
    fn set_rgb_unmasked(ctx: &mut Ctx<'_>, rgb: &Mat) -> Result<()> {
        let saved = ctx.inputs.remove("mask");
        let result = set_rgb(ctx, rgb);
        if let Some(mask) = saved {
            ctx.inputs.insert("mask".to_owned(), mask);
        }
        result
    }

    pub fn clahe(ctx: &mut Ctx<'_>) -> Result<()> {
        let tiles = i32::try_from(ctx.i64("tiles")?.max(1)).unwrap_or(8);
        let rgb = convert(&rgba(ctx.image)?, imgproc::COLOR_RGBA2RGB)?;
        let lab = convert(&rgb, imgproc::COLOR_RGB2Lab)?;
        let mut channels = Vector::<Mat>::new();
        cvcore::split(&lab, &mut channels).cv()?;
        let mut equalizer: Ptr<imgproc::CLAHE> =
            imgproc::create_clahe(ctx.f64("clip")?, Size::new(tiles, tiles)).cv()?;
        let mut lightness = Mat::default();
        equalizer
            .apply(&channels.get(0).cv()?, &mut lightness)
            .cv()?;
        channels.set(0, lightness).cv()?;
        let mut merged = Mat::default();
        cvcore::merge(&channels, &mut merged).cv()?;
        let out = convert(&merged, imgproc::COLOR_Lab2RGB)?;
        set_rgb(ctx, &out)
    }

    pub fn grabcut(ctx: &mut Ctx<'_>) -> Result<()> {
        let Some(Value::Rect {
            x,
            y,
            width,
            height,
        }) = ctx.inputs.get("rect").cloned()
        else {
            return Err(EngineError::new(
                ErrorCode::NoProducer,
                "GrabCut needs a box from a line above",
            ));
        };
        let (w, h) = (ctx.image.width(), ctx.image.height());
        // Keep the box inside the picture; OpenCV asserts on one that is not.
        let (wf, hf) = (f64::from(w), f64::from(h));
        let x0 = x.clamp(0.0, wf - 1.0);
        let y0 = y.clamp(0.0, hf - 1.0);
        let rect = Rect::new(
            x0 as i32,
            y0 as i32,
            (width.min(wf - x0).max(1.0)) as i32,
            (height.min(hf - y0).max(1.0)) as i32,
        );
        let rgb = convert(&rgba(ctx.image)?, imgproc::COLOR_RGBA2RGB)?;
        let mut labels = Mat::default();
        let (mut background, mut foreground) = (Mat::default(), Mat::default());
        imgproc::grab_cut(
            &rgb,
            &mut labels,
            rect,
            &mut background,
            &mut foreground,
            i32::try_from(ctx.i64("iterations")?.max(1)).unwrap_or(5),
            imgproc::GC_INIT_WITH_RECT,
        )
        .cv()?;
        let data = labels
            .data_bytes()
            .cv()?
            .iter()
            .map(|label| {
                let label = i32::from(*label);
                if label == imgproc::GC_FGD || label == imgproc::GC_PR_FGD {
                    255
                } else {
                    0
                }
            })
            .collect();
        ctx.produce("mask", Value::Mask(Mask::new(w, h, data)?));
        Ok(())
    }
}

#[cfg(all(test, not(feature = "opencv")))]
mod tests {
    use crate::error::ErrorCode;
    use crate::ops::builtin_registry;
    use crate::params::Params;
    use crate::registry::Backends;
    use crate::stack::Stack;

    #[test]
    fn without_the_feature_opencv_lines_are_hidden_and_alert() {
        let registry = builtin_registry();
        let backends = Backends::available();
        assert!(!backends.opencv);
        assert!(
            registry
                .list(backends)
                .iter()
                .all(|spec| !spec.id.starts_with("cv_"))
        );
        assert!(
            registry.get("cv_clahe").is_some(),
            "stacks that use it still load"
        );
        let mut stack = Stack::new();
        stack.insert_below("cv_clahe", Params::new());
        let alerts = stack.alerts(&registry, &backends);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].code, ErrorCode::BackendMissing);
        assert!(
            alerts[0].message.contains("--features opencv"),
            "{}",
            alerts[0].message
        );
    }
}
