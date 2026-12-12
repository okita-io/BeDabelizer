//! Select subject and Remove background: BiRefNet or BEN3 through ONNX Runtime (see `ml`).
//!
//! Both need the downloaded components. Without them they are hidden from the catalog
//! and a stack that uses one shows an alert, like any missing backend.

use crate::error::Result;
use crate::params::Param;
use crate::pipeline::{Ctx, Operation};
use crate::registry::{Backend, Category, OpSpec, Slot};
use crate::value::{Value, ValueKind};

pub fn register(ops: &mut Vec<Box<dyn Operation>>) {
    ops.push(Box::new(SelectSubject));
    ops.push(Box::new(RemoveBackground));
}

struct SelectSubject;
struct RemoveBackground;

fn spec(id: &'static str, name: &'static str) -> OpSpec {
    OpSpec::new(id, name, Category::Selection, Backend::Onnx)
        .family("subject")
        .param(
            Param::choices("model", &["auto", "lite", "full", "ben3"], "auto")
                .label("Model")
                .help(
                    "Auto uses BiRefNet on a computer with 16 GB of memory or more and \
                     BiRefNet Lite otherwise, from the models that are downloaded. BEN3 is \
                     only used when you pick it.",
                ),
        )
}

impl Operation for SelectSubject {
    fn spec(&self) -> OpSpec {
        spec("select_subject", "Select subject (AI)")
            .output(Slot::required("mask", ValueKind::Mask))
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let model = crate::ml::pick_model(&ctx.string("model")?)?;
        let mask = crate::ml::subject_mask(ctx.image, &model)?;
        ctx.produce("mask", Value::Mask(mask));
        Ok(())
    }
}

impl Operation for RemoveBackground {
    fn spec(&self) -> OpSpec {
        spec("remove_background", "Remove background (AI)")
    }

    fn run(&self, ctx: &mut Ctx<'_>) -> Result<()> {
        let model = crate::ml::pick_model(&ctx.string("model")?)?;
        let mask = crate::ml::subject_mask(ctx.image, &model)?;
        let mut pixels = ctx.image.to_rgba8_vec();
        for (pixel, &keep) in pixels.chunks_exact_mut(4).zip(&mask.data) {
            pixel[3] = ((u16::from(pixel[3]) * u16::from(keep) + 127) / 255) as u8;
        }
        let mut next =
            crate::image::Image::from_rgba8(ctx.image.width(), ctx.image.height(), pixels)?;
        next.metadata = ctx.image.metadata.clone();
        next.orientation = ctx.image.orientation;
        *ctx.image = next;
        Ok(())
    }
}
