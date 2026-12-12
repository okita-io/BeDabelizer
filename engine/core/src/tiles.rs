//! Tiled inference for models that upscale a picture: split into tiles with context,
//! run a closure on each, and write the results at the larger size.
//!
//! Pure Rust and model-free, so it is tested with closures. The model runner in
//! `restore.rs` supplies the closure.
//!
//! Each tile is a *core* rectangle plus `overlap` pixels of context on every side (reflected
//! at the picture's edge, then at the bottom and right until the tile is a multiple of
//! `multiple`). The model sees the context, and only the core of its output is written.
//! This is how Real-CUGAN and Real-ESRGAN tile in their own code. It keeps the memory at
//! one output buffer plus one tile, and a closure that depends only on a pixel's own
//! neighbourhood gives exactly the single-pass result.
//!
//! shortcut: cores are cropped, not feather-blended. A model whose output depends on far
//! context can show a faint seam; upgrade to a blend ramp across the overlap if one shows.

use crate::error::{EngineError, ErrorCode, Result};

/// Share of the available memory a restoration job may plan to use. The rest is for the
/// operating system, the window and the other pictures of a batch.
const USABLE_SHARE: f64 = 0.7;
/// Resident bytes per output pixel once the picture is done: the RGB result, the RGBA
/// image made from it, and the copy the preview or the encoder makes.
pub const BYTES_PER_OUTPUT_PIXEL: u64 = 16;
/// Resident bytes per input pixel: the decoded RGBA and the RGB plane given to the tiler.
pub const BYTES_PER_INPUT_PIXEL: u64 = 8;
/// ONNX Runtime's working memory for one tile, per output pixel of the tile. Measured
/// peaks (Python, ONNX Runtime 1.32, M4): Real-CUGAN 2x at 512 px 2.0 KB, 4x at 512 px
/// 0.9 KB, Real-ESRGAN 4x at 256 px 1.5 KB. Rounded up.
pub const TILE_BYTES_PER_OUTPUT_PIXEL: u64 = 2048;
/// Tile sizes tried for `auto`, largest first (input pixels per side, context included).
const TILE_SIZES: [u32; 7] = [512, 384, 256, 192, 128, 96, 64];

/// Bytes the job may plan around, from the memory available right now.
#[must_use]
pub fn usable_bytes(available: u64) -> u64 {
    (available as f64 * USABLE_SHARE) as u64
}

/// Memory the tile in flight needs.
#[must_use]
pub fn tile_bytes(tile: u32, scale: u32) -> u64 {
    let side = u64::from(tile) * u64::from(scale);
    side * side * TILE_BYTES_PER_OUTPUT_PIXEL
}

/// The tile size `auto` uses: the largest not above `preferred` whose working memory fits
/// in a third of the usable memory. `None` when even the smallest does not fit.
#[must_use]
pub fn auto_tile(available: u64, scale: u32, preferred: u32) -> Option<u32> {
    let room = usable_bytes(available) / 3;
    TILE_SIZES
        .into_iter()
        .filter(|&tile| tile <= preferred)
        .find(|&tile| tile_bytes(tile, scale) <= room)
}

/// The largest result, in pixels, that fits in the memory available now with this tile
/// size and scale. The Settings panel shows it; `check_output` enforces it.
#[must_use]
pub fn max_output_pixels(available: u64, scale: u32, tile: u32) -> u64 {
    usable_bytes(available).saturating_sub(tile_bytes(tile, scale)) / BYTES_PER_OUTPUT_PIXEL
}

/// Refuse a job whose result would not fit in memory, before any tile runs.
pub fn check_output(width: u32, height: u32, scale: u32, tile: u32, available: u64) -> Result<()> {
    let (out_w, out_h) = (
        u64::from(width) * u64::from(scale),
        u64::from(height) * u64::from(scale),
    );
    let output = out_w * out_h;
    if tile_bytes(tile, scale) > usable_bytes(available) / 2 {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            format!(
                "a {tile} px tile at {scale}x needs about {:.1} GB of memory and only {:.1} GB is available. Choose a smaller Tile size, or Auto.",
                tile_bytes(tile, scale) as f64 / f64::from(1u32 << 30),
                available as f64 / f64::from(1u32 << 30),
            ),
        ));
    }
    let need = output * BYTES_PER_OUTPUT_PIXEL
        + u64::from(width) * u64::from(height) * BYTES_PER_INPUT_PIXEL
        + tile_bytes(tile, scale);
    if need <= usable_bytes(available) {
        return Ok(());
    }
    let cap = max_output_pixels(available, scale, tile);
    Err(EngineError::new(
        ErrorCode::TooLarge,
        format!(
            "the result would be {out_w} × {out_h} ({} megapixels), but this computer has room for about {} megapixels at {scale}x right now ({:.1} GB of memory available). Use a smaller scale, crop or shrink the picture first, or close other programs.",
            output.div_ceil(1_000_000),
            cap / 1_000_000,
            available as f64 / f64::from(1u32 << 30),
        ),
    ))
}

/// How to cut a picture up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Input pixels per tile side, context included.
    pub tile: u32,
    /// Context pixels on each side of a tile's core.
    pub overlap: u32,
    /// How much larger the model's output is.
    pub scale: u32,
    /// Tiles are padded up to a multiple of this (1 for none).
    pub multiple: u32,
}

impl Plan {
    fn core(self) -> u32 {
        self.tile.saturating_sub(2 * self.overlap).max(16)
    }
}

/// Mirror `i` into `0..n` without repeating the edge pixel (reflect 101), for any `i`.
fn reflect(i: i64, n: u32) -> u32 {
    if n <= 1 {
        return 0;
    }
    let period = 2 * i64::from(n - 1);
    let m = i.rem_euclid(period);
    (if m >= i64::from(n) { period - m } else { m }) as u32
}

/// Number of tiles `plan` makes for a picture.
#[must_use]
pub fn tile_count(width: u32, height: u32, plan: Plan) -> u32 {
    width.div_ceil(plan.core()) * height.div_ceil(plan.core())
}

/// Upscale the RGB8 picture `rgb` (`width` × `height`) tile by tile.
///
/// `run(tile_rgb, tile_w, tile_h)` must return RGB8 of `tile_w * scale` × `tile_h * scale`.
/// `progress(done, total)` is called before every tile and may stop the job by failing
/// (the cancel check goes there). The output size is the caller's business; see
/// `check_output`.
pub fn upscale(
    rgb: &[u8],
    width: u32,
    height: u32,
    plan: Plan,
    mut run: impl FnMut(&[u8], u32, u32) -> Result<Vec<u8>>,
    mut progress: impl FnMut(u32, u32) -> Result<()>,
) -> Result<Vec<u8>> {
    let usable = width as usize * height as usize * 3;
    if width == 0 || height == 0 || rgb.len() != usable || plan.scale == 0 {
        return Err(EngineError::new(
            ErrorCode::BackendFailed,
            "the picture given to the tiler is empty or its buffer has the wrong size",
        ));
    }
    let scale = plan.scale as usize;
    let out_w = width as usize * scale;
    let mut out = vec![0u8; out_w * height as usize * scale * 3];
    let core = plan.core();
    let total = tile_count(width, height, plan);
    let mut done = 0;
    let multiple = plan.multiple.max(1);
    for y0 in (0..height).step_by(core as usize) {
        let core_h = core.min(height - y0);
        for x0 in (0..width).step_by(core as usize) {
            let core_w = core.min(width - x0);
            progress(done, total)?;
            done += 1;
            let in_w = (core_w + 2 * plan.overlap).next_multiple_of(multiple);
            let in_h = (core_h + 2 * plan.overlap).next_multiple_of(multiple);
            let mut tile = Vec::with_capacity(in_w as usize * in_h as usize * 3);
            for ty in 0..in_h {
                let sy = reflect(
                    i64::from(y0) + i64::from(ty) - i64::from(plan.overlap),
                    height,
                );
                for tx in 0..in_w {
                    let sx = reflect(
                        i64::from(x0) + i64::from(tx) - i64::from(plan.overlap),
                        width,
                    );
                    let at = (sy as usize * width as usize + sx as usize) * 3;
                    tile.extend_from_slice(&rgb[at..at + 3]);
                }
            }
            let result = run(&tile, in_w, in_h)?;
            let result_w = in_w as usize * scale;
            if result.len() != result_w * in_h as usize * scale * 3 {
                return Err(EngineError::new(
                    ErrorCode::BackendFailed,
                    format!(
                        "the model returned {} bytes for a {in_w} × {in_h} tile at {}x",
                        result.len(),
                        plan.scale
                    ),
                ));
            }
            let skip = plan.overlap as usize * scale;
            let row_bytes = core_w as usize * scale * 3;
            for row in 0..core_h as usize * scale {
                let from = ((skip + row) * result_w + skip) * 3;
                let to = ((y0 as usize * scale + row) * out_w + x0 as usize * scale) * 3;
                out[to..to + row_bytes].copy_from_slice(&result[from..from + row_bytes]);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflect_mirrors_without_repeating_the_edge() {
        let got: Vec<u32> = (-3..8).map(|i| reflect(i, 4)).collect();
        assert_eq!(got, [3, 2, 1, 0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(reflect(-5, 1), 0);
        assert_eq!(reflect(9, 2), 1);
    }

    #[test]
    fn auto_tile_shrinks_with_memory_and_scale() {
        let gb = 1u64 << 30;
        assert_eq!(auto_tile(32 * gb, 2, 512), Some(512));
        assert_eq!(auto_tile(32 * gb, 2, 256), Some(256));
        let small = auto_tile(2 * gb, 4, 512).unwrap();
        assert!(small < 512);
        assert!(tile_bytes(small, 4) <= usable_bytes(2 * gb) / 3);
        assert_eq!(auto_tile(1 << 20, 4, 512), None);
    }

    #[test]
    fn the_cap_follows_memory_and_scale() {
        let gb = 1u64 << 30;
        let few = max_output_pixels(8 * gb, 4, 256);
        let more = max_output_pixels(16 * gb, 4, 256);
        assert!(more > few && few > 0);
        // Same memory and tile: a larger scale leaves less for the picture.
        assert!(max_output_pixels(8 * gb, 2, 256) > few);
        assert_eq!(max_output_pixels(1, 4, 256), 0);
    }

    #[test]
    fn an_over_cap_job_is_refused_with_the_sizes_named() {
        let gb = 1u64 << 30;
        assert!(check_output(1000, 1000, 2, 256, 8 * gb).is_ok());
        let err = check_output(12_000, 9_000, 4, 256, 8 * gb).unwrap_err();
        assert!(err.message.contains("48000 × 36000"), "{}", err.message);
        assert!(err.message.contains("8.0 GB"), "{}", err.message);
    }

    fn picture(width: u32, height: u32) -> Vec<u8> {
        (0..width * height * 3)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    fn nearest(tile: &[u8], w: u32, h: u32, scale: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h * scale {
            for x in 0..w * scale {
                let at = ((y / scale * w + x / scale) * 3) as usize;
                out.extend_from_slice(&tile[at..at + 3]);
            }
        }
        out
    }

    #[test]
    fn identity_at_scale_one_returns_the_input_for_awkward_sizes() {
        for (w, h) in [
            (1, 1),
            (5, 3),
            (37, 29),
            (64, 64),
            (200, 1),
            (1, 130),
            (101, 77),
        ] {
            let rgb = picture(w, h);
            for (tile, overlap, multiple) in [(32, 4, 1), (20, 8, 4), (512, 18, 1)] {
                let plan = Plan {
                    tile,
                    overlap,
                    scale: 1,
                    multiple,
                };
                let out =
                    upscale(&rgb, w, h, plan, |t, _, _| Ok(t.to_vec()), |_, _| Ok(())).unwrap();
                assert_eq!(out, rgb, "{w}x{h} tile {tile}");
            }
        }
    }

    #[test]
    fn nearest_at_scale_two_has_no_seam() {
        let (w, h) = (83, 61);
        let rgb = picture(w, h);
        let plan = Plan {
            tile: 32,
            overlap: 6,
            scale: 2,
            multiple: 8,
        };
        let tiled = upscale(
            &rgb,
            w,
            h,
            plan,
            |t, tw, th| Ok(nearest(t, tw, th, 2)),
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(tiled, nearest(&rgb, w, h, 2));
    }

    #[test]
    fn a_failing_progress_call_stops_before_the_next_tile() {
        let (w, h) = (100, 100);
        let rgb = picture(w, h);
        let plan = Plan {
            tile: 40,
            overlap: 4,
            scale: 1,
            multiple: 1,
        };
        let mut ran = 0;
        let err = upscale(
            &rgb,
            w,
            h,
            plan,
            |t, _, _| {
                ran += 1;
                Ok(t.to_vec())
            },
            |done, total| {
                assert_eq!(total, tile_count(w, h, plan));
                if done == 2 {
                    Err(EngineError::new(ErrorCode::Cancelled, "stop"))
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert_eq!(ran, 2);
    }

    #[test]
    fn a_wrong_sized_model_result_is_an_error_not_a_panic() {
        let rgb = picture(10, 10);
        let plan = Plan {
            tile: 32,
            overlap: 2,
            scale: 2,
            multiple: 1,
        };
        assert!(upscale(&rgb, 10, 10, plan, |t, _, _| Ok(t.to_vec()), |_, _| Ok(())).is_err());
    }
}
