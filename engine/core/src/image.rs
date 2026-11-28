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

/// Optional metadata carried beside the pixels. Encoders in this slice do not write it back yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub exif: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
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
    }

    pub fn clear_metadata(&mut self) {
        if self.metadata.exif.is_some() || self.metadata.icc.is_some() {
            self.metadata = Metadata::default();
        }
    }

    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let pixels = self.to_rgba8_vec();
        let i = ((y * self.width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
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
}
