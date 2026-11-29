//! Pixel images. Cloning shares the buffer until a write.

use std::sync::Arc;

use crate::error::{EngineError, ErrorCode, Result};

/// Straight alpha is independent of color. Premultiplied color is scaled by alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlphaMode {
    #[default]
    Straight,
    Premultiplied,
}

/// Raw EXIF and ICC blocks carried beside the pixels. PNG, JPEG and WebP encoders write
/// them back. The other native encoders have no place for them and drop them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub exif: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
    /// Pixels per inch, written into the EXIF resolution tags. `None` leaves them alone.
    pub dpi: Option<(u32, u32)>,
}

#[derive(Clone, Debug)]
enum Buffer {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
}

/// An RGBA image. 8-bit is the working format for operations in this slice.
#[derive(Clone, Debug)]
pub struct Image {
    buf: Arc<Buffer>,
    width: u32,
    height: u32,
    alpha: AlphaMode,
    /// EXIF orientation that has not been applied yet. `1` means upright.
    pub orientation: u8,
    pub metadata: Metadata,
}

impl Image {
    /// Build an 8-bit straight-alpha image. `pixels` is tightly packed RGBA.
    pub fn from_rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self> {
        check_len(width, height, pixels.len(), 1)?;
        Ok(Self::from_buf(width, height, Buffer::U8(pixels)))
    }

    pub fn from_rgba16(width: u32, height: u32, pixels: Vec<u16>) -> Result<Self> {
        check_len(width, height, pixels.len(), 1)?;
        Ok(Self::from_buf(width, height, Buffer::U16(pixels)))
    }

    pub fn from_rgba_f32(width: u32, height: u32, pixels: Vec<f32>) -> Result<Self> {
        check_len(width, height, pixels.len(), 1)?;
        Ok(Self::from_buf(width, height, Buffer::F32(pixels)))
    }

    fn from_buf(width: u32, height: u32, buf: Buffer) -> Self {
        Self {
            buf: Arc::new(buf),
            width,
            height,
            alpha: AlphaMode::Straight,
            orientation: 1,
            metadata: Metadata::default(),
        }
    }

    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub fn alpha_mode(&self) -> AlphaMode {
        self.alpha
    }

    /// True when both images still point at the same pixel allocation.
    #[must_use]
    pub fn shares_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.buf, &other.buf)
    }

    #[must_use]
    pub fn is_rgba8(&self) -> bool {
        matches!(self.buf.as_ref(), Buffer::U8(_))
    }

    /// Borrow 8-bit pixels, converting this image in place when it is 16-bit or float.
    pub fn rgba8_mut(&mut self) -> &mut [u8] {
        if !self.is_rgba8() {
            let pixels = self.to_rgba8_vec();
            self.buf = Arc::new(Buffer::U8(pixels));
            self.alpha = AlphaMode::Straight;
        }
        match Arc::make_mut(&mut self.buf) {
            Buffer::U8(pixels) => pixels,
            Buffer::U16(_) | Buffer::F32(_) => unreachable!("converted to 8-bit"),
        }
    }

    #[must_use]
    pub fn to_rgba8_vec(&self) -> Vec<u8> {
        match self.buf.as_ref() {
            Buffer::U8(pixels) => pixels.clone(),
            Buffer::U16(pixels) => pixels.iter().copied().map(u16_to_u8).collect(),
            Buffer::F32(pixels) => pixels.iter().copied().map(f32_to_u8).collect(),
        }
    }

    #[must_use]
    pub fn to_rgba16(&self) -> Self {
        let pixels = match self.buf.as_ref() {
            Buffer::U16(pixels) => pixels.clone(),
            Buffer::U8(pixels) => pixels.iter().copied().map(u8_to_u16).collect(),
            Buffer::F32(pixels) => pixels
                .iter()
                .copied()
                .map(|v| u8_to_u16(f32_to_u8(v)))
                .collect(),
        };
        let mut image = Self::from_buf(self.width, self.height, Buffer::U16(pixels));
        image.orientation = self.orientation;
        image.metadata = self.metadata.clone();
        image.alpha = self.alpha;
        image
    }

    #[must_use]
    pub fn to_rgba8_image(&self) -> Self {
        let mut image = Self::from_buf(self.width, self.height, Buffer::U8(self.to_rgba8_vec()));
        image.orientation = self.orientation;
        image.metadata = self.metadata.clone();
        image
    }

    /// Premultiply straight alpha. Already-premultiplied images are cloned.
    #[must_use]
    pub fn to_premultiplied(&self) -> Self {
        if self.alpha == AlphaMode::Premultiplied {
            return self.clone();
        }
        let src = self.to_rgba8_vec();
        let mut dst = vec![0; src.len()];
        for px in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            let (s, d) = px;
            let a = s[3];
            d[0] = scale_channel(s[0], a);
            d[1] = scale_channel(s[1], a);
            d[2] = scale_channel(s[2], a);
            d[3] = a;
        }
        let mut image = Self::from_buf(self.width, self.height, Buffer::U8(dst));
        image.alpha = AlphaMode::Premultiplied;
        image.orientation = self.orientation;
        image.metadata = self.metadata.clone();
        image
    }

    /// Un-premultiply. The result matches the straight original within one level.
    #[must_use]
    pub fn to_straight(&self) -> Self {
        if self.alpha == AlphaMode::Straight {
            return self.to_rgba8_image();
        }
        let src = self.to_rgba8_vec();
        let mut dst = vec![0; src.len()];
        for px in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            let (s, d) = px;
            let a = s[3];
            d[0] = unscale_channel(s[0], a);
            d[1] = unscale_channel(s[1], a);
            d[2] = unscale_channel(s[2], a);
            d[3] = a;
        }
        let mut image = Self::from_buf(self.width, self.height, Buffer::U8(dst));
        image.alpha = AlphaMode::Straight;
        image.orientation = self.orientation;
        image.metadata = self.metadata.clone();
        image
    }

    /// Apply the stored EXIF orientation and set the tag to `1`.
    pub fn apply_orientation(&mut self) {
        if self.orientation <= 1 {
            self.orientation = 1;
            return;
        }
        let orient = self.orientation;
        let src = self.to_rgba8_vec();
        let w = self.width;
        let h = self.height;
        let (nw, nh) = if matches!(orient, 5..=8) {
            (h, w)
        } else {
            (w, h)
        };
        let mut dst = vec![0; src.len()];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = map_orientation(orient, x, y, w, h);
                let s = ((y * w + x) * 4) as usize;
                let d = ((dy * nw + dx) * 4) as usize;
                dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
        self.buf = Arc::new(Buffer::U8(dst));
        self.width = nw;
        self.height = nh;
        self.orientation = 1;
        self.alpha = AlphaMode::Straight;
        // Reset the tag in the kept EXIF too, or any viewer would turn the image again.
        if let Some(exif) = self.metadata.exif.as_mut() {
            let _ = ::image::metadata::Orientation::remove_from_exif_chunk(exif);
        }
    }

    pub fn clear_metadata(&mut self) {
        if self.metadata.exif.is_some() || self.metadata.icc.is_some() {
            self.metadata = Metadata::default();
        }
    }

    /// Bytes the pixel buffer occupies.
    #[must_use]
    pub fn byte_len(&self) -> u64 {
        match self.buf.as_ref() {
            Buffer::U8(pixels) => pixels.len() as u64,
            Buffer::U16(pixels) => pixels.len() as u64 * 2,
            Buffer::F32(pixels) => pixels.len() as u64 * 4,
        }
    }

    /// True when the pixels are stored as 16-bit channels.
    #[must_use]
    pub fn is_rgba16(&self) -> bool {
        matches!(self.buf.as_ref(), Buffer::U16(_))
    }

    /// Copy the pixels out as 16-bit channels. 8-bit values are widened exactly.
    #[must_use]
    pub fn to_rgba16_vec(&self) -> Vec<u16> {
        match self.buf.as_ref() {
            Buffer::U16(pixels) => pixels.clone(),
            Buffer::U8(pixels) => pixels.iter().copied().map(u8_to_u16).collect(),
            Buffer::F32(pixels) => pixels
                .iter()
                .copied()
                .map(|v| u8_to_u16(f32_to_u8(v)))
                .collect(),
        }
    }

    /// Copy a rectangle without changing the channel depth. The caller keeps the
    /// rectangle inside the image.
    pub fn crop_region(&self, x0: u32, y0: u32, width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 || x0 + width > self.width || y0 + height > self.height {
            return Err(EngineError::new(
                ErrorCode::OutOfBounds,
                "crop region is outside the image",
            ));
        }
        let rect = (x0 as usize, y0 as usize, width as usize, height as usize);
        let stride = self.width as usize;
        let buf = match self.buf.as_ref() {
            Buffer::U8(pixels) => Buffer::U8(crop_slice(pixels, stride, rect)),
            Buffer::U16(pixels) => Buffer::U16(crop_slice(pixels, stride, rect)),
            Buffer::F32(pixels) => Buffer::F32(crop_slice(pixels, stride, rect)),
        };
        Ok(self.derived(width, height, buf))
    }

    /// Paint this image onto a new canvas at `origin`, filling the rest with `fill`.
    pub fn place(
        &self,
        width: u32,
        height: u32,
        origin_x: i64,
        origin_y: i64,
        fill: [u8; 4],
    ) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(EngineError::new(
                ErrorCode::ParamInvalid,
                "canvas width and height must be at least 1",
            ));
        }
        let buf = match self.buf.as_ref() {
            Buffer::U8(pixels) => Buffer::U8(place_channels(
                self.placement(pixels, width, height, origin_x, origin_y, fill),
            )),
            Buffer::U16(pixels) => Buffer::U16(place_channels(self.placement(
                pixels,
                width,
                height,
                origin_x,
                origin_y,
                fill.map(|channel| u16::from(channel) * 257),
            ))),
            Buffer::F32(pixels) => Buffer::F32(place_channels(self.placement(
                pixels,
                width,
                height,
                origin_x,
                origin_y,
                fill.map(|channel| f32::from(channel) / 255.0),
            ))),
        };
        Ok(self.derived(width, height, buf))
    }

    fn placement<'a, T: Copy>(
        &'a self,
        src: &'a [T],
        width: u32,
        height: u32,
        origin_x: i64,
        origin_y: i64,
        fill: [T; 4],
    ) -> Place<'a, T> {
        Place {
            src,
            src_w: self.width,
            src_h: self.height,
            dst_w: width,
            dst_h: height,
            origin_x,
            origin_y,
            fill,
        }
    }

    /// Copy pixels to a new canvas. `src_at` maps a destination pixel to a source
    /// pixel. `None`, and any source coordinate outside the image, becomes transparent.
    #[must_use]
    pub fn remap(
        &self,
        width: u32,
        height: u32,
        src_at: impl Fn(u32, u32) -> Option<(u32, u32)>,
    ) -> Self {
        let buf = match self.buf.as_ref() {
            Buffer::U8(pixels) => Buffer::U8(remap_channels(
                pixels,
                self.width,
                self.height,
                width,
                height,
                &src_at,
            )),
            Buffer::U16(pixels) => Buffer::U16(remap_channels(
                pixels,
                self.width,
                self.height,
                width,
                height,
                &src_at,
            )),
            Buffer::F32(pixels) => Buffer::F32(remap_channels(
                pixels,
                self.width,
                self.height,
                width,
                height,
                &src_at,
            )),
        };
        self.derived(width, height, buf)
    }

    /// Multiply each pixel's alpha by `coverage` (clamped to 0..=1). Color channels stay put.
    #[must_use]
    pub fn scale_alpha(&self, coverage: impl Fn(u32, u32) -> f64) -> Self {
        let scale = |alpha: f64, factor: f64, max: f64| {
            (alpha * factor.clamp(0.0, 1.0)).round().clamp(0.0, max)
        };
        let buf = match self.buf.as_ref() {
            Buffer::U8(pixels) => Buffer::U8(scale_alpha(
                pixels,
                self.width,
                &coverage,
                |alpha, factor| scale(f64::from(alpha), factor, 255.0) as u8,
            )),
            Buffer::U16(pixels) => Buffer::U16(scale_alpha(
                pixels,
                self.width,
                &coverage,
                |alpha, factor| scale(f64::from(alpha), factor, 65535.0) as u16,
            )),
            Buffer::F32(pixels) => Buffer::F32(scale_alpha(
                pixels,
                self.width,
                &coverage,
                |alpha, factor| (alpha * (factor as f32).clamp(0.0, 1.0)).clamp(0.0, 1.0),
            )),
        };
        self.derived(self.width, self.height, buf)
    }

    /// Mirror the image without changing the channel depth.
    #[must_use]
    pub fn flipped(&self, horizontal: bool) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        let buf = match self.buf.as_ref() {
            Buffer::U8(pixels) => Buffer::U8(flip_slice(pixels, w, h, horizontal)),
            Buffer::U16(pixels) => Buffer::U16(flip_slice(pixels, w, h, horizontal)),
            Buffer::F32(pixels) => Buffer::F32(flip_slice(pixels, w, h, horizontal)),
        };
        self.derived(self.width, self.height, buf)
    }

    /// Build an image of the same kind (alpha mode, orientation, metadata) with new pixels.
    fn derived(&self, width: u32, height: u32, buf: Buffer) -> Self {
        let mut image = Self::from_buf(width, height, buf);
        image.alpha = self.alpha;
        image.orientation = self.orientation;
        image.metadata = self.metadata.clone();
        image
    }

    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let pixels = self.to_rgba8_vec();
        let i = ((y * self.width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }
}

fn scale_alpha<T: Copy>(
    src: &[T],
    width: u32,
    coverage: &impl Fn(u32, u32) -> f64,
    mix: impl Fn(T, f64) -> T,
) -> Vec<T> {
    let mut out = src.to_vec();
    let width = width as usize;
    for (index, pixel) in out.chunks_exact_mut(4).enumerate() {
        let x = (index % width) as u32;
        let y = (index / width) as u32;
        pixel[3] = mix(pixel[3], coverage(x, y));
    }
    out
}

fn crop_slice<T: Copy>(src: &[T], stride: usize, rect: (usize, usize, usize, usize)) -> Vec<T> {
    let (x0, y0, width, height) = rect;
    let mut out = Vec::with_capacity(width * height * 4);
    for row in y0..y0 + height {
        let start = (row * stride + x0) * 4;
        out.extend_from_slice(&src[start..start + width * 4]);
    }
    out
}

fn remap_channels<T: Copy + Default>(
    src: &[T],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    src_at: &impl Fn(u32, u32) -> Option<(u32, u32)>,
) -> Vec<T> {
    let mut out = vec![
        T::default();
        usize::try_from(dst_w).unwrap_or(0) * usize::try_from(dst_h).unwrap_or(0) * 4
    ];
    for y in 0..dst_h {
        for x in 0..dst_w {
            let Some((sx, sy)) = src_at(x, y) else {
                continue;
            };
            if sx >= src_w || sy >= src_h {
                continue;
            }
            let from = ((sy * src_w + sx) * 4) as usize;
            let to = ((y * dst_w + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&src[from..from + 4]);
        }
    }
    out
}

struct Place<'a, T> {
    src: &'a [T],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    origin_x: i64,
    origin_y: i64,
    fill: [T; 4],
}

fn place_channels<T: Copy>(place: Place<'_, T>) -> Vec<T> {
    let mut out = Vec::with_capacity(
        usize::try_from(place.dst_w).unwrap_or(0) * usize::try_from(place.dst_h).unwrap_or(0) * 4,
    );
    for _ in 0..u64::from(place.dst_w) * u64::from(place.dst_h) {
        out.extend_from_slice(&place.fill);
    }
    for y in 0..place.src_h {
        for x in 0..place.src_w {
            let dx = place.origin_x + i64::from(x);
            let dy = place.origin_y + i64::from(y);
            if dx < 0 || dy < 0 || dx >= i64::from(place.dst_w) || dy >= i64::from(place.dst_h) {
                continue;
            }
            let from = ((y * place.src_w + x) * 4) as usize;
            let to = ((u32::try_from(dy).unwrap_or(0) * place.dst_w
                + u32::try_from(dx).unwrap_or(0))
                * 4) as usize;
            out[to..to + 4].copy_from_slice(&place.src[from..from + 4]);
        }
    }
    out
}

fn flip_slice<T: Copy>(src: &[T], width: usize, height: usize, horizontal: bool) -> Vec<T> {
    let mut out = Vec::with_capacity(src.len());
    if horizontal {
        for row in src.chunks_exact(width * 4) {
            for pixel in row.chunks_exact(4).rev() {
                out.extend_from_slice(pixel);
            }
        }
    } else {
        for row in (0..height).rev() {
            out.extend_from_slice(&src[row * width * 4..(row + 1) * width * 4]);
        }
    }
    out
}

/// Scale color by alpha in place, 8-bit RGBA.
pub(crate) fn premultiply_u8(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let alpha = px[3];
        for channel in &mut px[..3] {
            *channel = scale_channel(*channel, alpha);
        }
    }
}

/// Undo `premultiply_u8` in place.
pub(crate) fn unpremultiply_u8(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let alpha = px[3];
        for channel in &mut px[..3] {
            *channel = unscale_channel(*channel, alpha);
        }
    }
}

/// Scale color by alpha in place, 16-bit RGBA.
pub(crate) fn premultiply_u16(pixels: &mut [u16]) {
    for px in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(px[3]);
        for channel in &mut px[..3] {
            *channel =
                u16::try_from((u32::from(*channel) * alpha + 32_767) / 65_535).unwrap_or(u16::MAX);
        }
    }
}

/// Undo `premultiply_u16` in place.
pub(crate) fn unpremultiply_u16(pixels: &mut [u16]) {
    for px in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(px[3]);
        for channel in &mut px[..3] {
            *channel = (u32::from(*channel) * 65_535 + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |value| {
                    u16::try_from(value.min(65_535)).unwrap_or(u16::MAX)
                });
        }
    }
}

fn check_len(width: u32, height: u32, len: usize, _sample: usize) -> Result<()> {
    let need = u64::from(width) * u64::from(height) * 4;
    if width == 0 || height == 0 || need != u64::try_from(len).unwrap_or(u64::MAX) {
        return Err(EngineError::new(
            ErrorCode::ParamInvalid,
            "image dimensions do not match the pixel buffer",
        ));
    }
    Ok(())
}

fn u8_to_u16(v: u8) -> u16 {
    u16::from(v) * 257
}

fn u16_to_u8(v: u16) -> u8 {
    u8::try_from((u32::from(v) + 128) / 257).unwrap_or(255)
}

fn f32_to_u8(v: f32) -> u8 {
    let scaled = v.clamp(0.0, 1.0) * 255.0;
    u8::try_from(scaled.round() as i64).unwrap_or(255)
}

fn scale_channel(color: u8, alpha: u8) -> u8 {
    u8::try_from((u16::from(color) * u16::from(alpha) + 127) / 255).unwrap_or(255)
}

fn unscale_channel(color: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let v = (u16::from(color) * 255 + u16::from(alpha) / 2) / u16::from(alpha);
    u8::try_from(v.min(255)).unwrap_or(255)
}

/// Map a source pixel to its destination under an EXIF orientation tag.
fn map_orientation(orient: u8, x: u32, y: u32, w: u32, h: u32) -> (u32, u32) {
    match orient {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (h - 1 - y, x),
        7 => (h - 1 - y, w - 1 - x),
        8 => (y, w - 1 - x),
        _ => (x, y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_to_sixteen_to_eight_is_lossless() {
        let original = Image::from_rgba8(1, 1, vec![0, 1, 128, 255]).unwrap();
        let back = original.to_rgba16().to_rgba8_image();
        assert_eq!(back.to_rgba8_vec(), original.to_rgba8_vec());
    }

    #[test]
    fn clone_shares_pixels_until_mutation() {
        let image = Image::from_rgba8(1, 1, vec![9, 8, 7, 255]).unwrap();
        let clone = image.clone();
        assert!(image.shares_allocation(&clone));
        let mut edited = image.clone();
        edited.rgba8_mut()[0] = 1;
        assert!(!image.shares_allocation(&edited));
        assert!(image.shares_allocation(&clone));
        assert_eq!(image.pixel(0, 0)[0], 9);
        assert_eq!(edited.pixel(0, 0)[0], 1);
    }

    #[test]
    fn premultiply_and_straight_round_trip_within_one_level() {
        let opaque = Image::from_rgba8(1, 1, vec![10, 20, 30, 255]).unwrap();
        assert_eq!(opaque.to_premultiplied().pixel(0, 0), [10, 20, 30, 255]);
        let clear = Image::from_rgba8(1, 1, vec![10, 20, 30, 0]).unwrap();
        assert_eq!(clear.to_premultiplied().pixel(0, 0), [0, 0, 0, 0]);
        // 8-bit premultiplication cannot preserve a color when alpha is tiny.
        // From mid alpha upward the conversion is an inverse within one level.
        for alpha in 128..=255 {
            for color in [0, 64, 128, 192, 255] {
                let image = Image::from_rgba8(1, 1, vec![color, color, color, alpha]).unwrap();
                let back = image.to_premultiplied().to_straight();
                let pixel = back.pixel(0, 0);
                assert!(
                    (i16::from(pixel[0]) - i16::from(color)).abs() <= 1,
                    "color {color} alpha {alpha} came back as {}",
                    pixel[0]
                );
                assert_eq!(pixel[3], alpha);
            }
        }
    }

    #[test]
    fn orientation_six_turns_the_top_left_pixel_to_the_top_right() {
        let mut image = Image::from_rgba8(2, 1, vec![9, 0, 0, 255, 0, 0, 0, 255]).unwrap();
        image.orientation = 6;
        image.apply_orientation();
        assert_eq!((image.width(), image.height()), (1, 2));
        // 90° clockwise: the left pixel moves to the top.
        assert_eq!(image.pixel(0, 0), [9, 0, 0, 255]);
        assert_eq!(image.pixel(0, 1), [0, 0, 0, 255]);
        assert_eq!(image.orientation, 1);
    }

    #[test]
    fn crop_and_flip_keep_sixteen_bit_depth() {
        let pixels: Vec<u16> = (0..16).map(|v| v * 1000).collect();
        let image = Image::from_rgba16(2, 2, pixels).unwrap();
        let flipped = image.flipped(true);
        assert!(flipped.is_rgba16());
        assert_eq!(
            flipped.to_rgba16_vec(),
            vec![
                4000, 5000, 6000, 7000, 0, 1000, 2000, 3000, 12000, 13000, 14000, 15000, 8000,
                9000, 10000, 11000
            ]
        );
        let cropped = image.crop_region(1, 1, 1, 1).unwrap();
        assert!(cropped.is_rgba16());
        assert_eq!(cropped.to_rgba16_vec(), vec![12000, 13000, 14000, 15000]);
        assert!(image.crop_region(1, 1, 2, 1).is_err());
    }

    #[test]
    fn vertical_flip_swaps_rows() {
        let image = Image::from_rgba8(1, 2, vec![1, 1, 1, 255, 2, 2, 2, 255]).unwrap();
        let flipped = image.flipped(false);
        assert_eq!(flipped.pixel(0, 0), [2, 2, 2, 255]);
        assert_eq!(flipped.pixel(0, 1), [1, 1, 1, 255]);
    }
}
