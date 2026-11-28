//! Decode and encode the native formats, and write files atomically.

use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, Limits, RgbaImage};

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::Image;
use crate::output::{FormatState, OutputFormat};
use crate::settings::Settings;
use crate::value::Rgba;

pub fn decode(path: &Path, settings: &Settings) -> Result<(Image, String)> {
    let bytes = std::fs::read(path).map_err(|err| io_err(path, &err))?;
    let orientation = jpeg_orientation(&bytes).unwrap_or(1);
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|err| EngineError::new(ErrorCode::Decode, err.to_string()))?;
    let format_name = reader
        .format()
        .map(format_name)
        .unwrap_or_else(|| "png".to_owned());
    let mut decoder = reader.into_decoder().map_err(decode_err)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > settings.max_pixels {
        return Err(EngineError::new(
            ErrorCode::TooLarge,
            format!(
                "{width}x{height} exceeds the {px} pixel cap",
                px = settings.max_pixels
            ),
        ));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(100_000);
    limits.max_image_height = Some(100_000);
    limits.max_alloc = Some(settings.max_pixels.saturating_mul(16));
    decoder.set_limits(limits).map_err(decode_err)?;
    let dynamic = DynamicImage::from_decoder(decoder).map_err(decode_err)?;
    let mut image = from_dynamic(dynamic)?;
    image.orientation = orientation;
    if settings.auto_orient {
        image.apply_orientation();
    }
    Ok((image, format_name))
}

/// Header sniff. `None` means the file is not a format the native decoder knows.
pub fn sniff_format(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let reader = image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    reader.format().map(format_name)
}

pub fn encode(image: &Image, format: &FormatState) -> Result<Vec<u8>> {
    let working = if format.format.needs_flatten() {
        flatten(image, format.background)
    } else {
        image.to_rgba8_image()
    };
    let width = working.width();
    let height = working.height();
    let pixels = working.to_rgba8_vec();
    let mut cursor = Cursor::new(Vec::new());
    match format.format {
        OutputFormat::Jpeg => {
            let rgb = rgba_to_rgb(&pixels);
            JpegEncoder::new_with_quality(&mut cursor, format.quality)
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(encode_err)?;
        }
        OutputFormat::Webp => {
            // image 0.25's built-in WebP encoder is lossless only. Quality is kept on the
            // format state for later lossy encoding.
            let _ = format.quality;
            WebPEncoder::new_lossless(&mut cursor)
                .encode(&pixels, width, height, ExtendedColorType::Rgba8)
                .map_err(encode_err)?;
        }
        other => {
            let buffer = RgbaImage::from_raw(width, height, pixels).ok_or_else(|| {
                EngineError::new(
                    ErrorCode::Encode,
                    "pixel buffer does not match the image size",
                )
            })?;
            DynamicImage::ImageRgba8(buffer)
                .write_to(&mut cursor, image_format(other))
                .map_err(encode_err)?;
        }
    }
    Ok(cursor.into_inner())
}

pub fn flatten(image: &Image, background: Rgba) -> Image {
    let src = image.to_rgba8_vec();
    let mut dst = vec![0; src.len()];
    for (source, dest) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        let alpha = u16::from(source[3]);
        let blend = |color: u8, back: u8| -> u8 {
            u8::try_from((u16::from(color) * alpha + u16::from(back) * (255 - alpha) + 127) / 255)
                .unwrap_or(255)
        };
        dest[0] = blend(source[0], background.r);
        dest[1] = blend(source[1], background.g);
        dest[2] = blend(source[2], background.b);
        dest[3] = 255;
    }
    let mut out = Image::from_rgba8(image.width(), image.height(), dst)
        .unwrap_or_else(|_| image.to_rgba8_image());
    out.metadata = image.metadata.clone();
    out
}

/// Write `bytes` to a temporary name in the same directory, then rename it into place.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|err| io_err(parent, &err))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("image");
    let tmp = parent.join(format!(
        ".bedabelizer-{pid}-{file_name}.partial",
        pid = std::process::id()
    ));
    let write_result = std::fs::write(&tmp, bytes).map_err(|err| io_err(&tmp, &err));
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    if path.exists() {
        if let Err(err) = std::fs::remove_file(path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(io_err(path, &err));
        }
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err(path, &err));
    }
    Ok(())
}

fn from_dynamic(dynamic: DynamicImage) -> Result<Image> {
    let image = match dynamic.color() {
        image::ColorType::L16
        | image::ColorType::La16
        | image::ColorType::Rgb16
        | image::ColorType::Rgba16 => {
            let buffer = dynamic.to_rgba16();
            Image::from_rgba16(buffer.width(), buffer.height(), buffer.into_raw())?
        }
        _ => {
            let buffer = dynamic.to_rgba8();
            Image::from_rgba8(buffer.width(), buffer.height(), buffer.into_raw())?
        }
    };
    Ok(image)
}

fn rgba_to_rgb(pixels: &[u8]) -> Vec<u8> {
    pixels
        .chunks_exact(4)
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect()
}

fn image_format(format: OutputFormat) -> ImageFormat {
    match format {
        OutputFormat::Png => ImageFormat::Png,
        OutputFormat::Jpeg => ImageFormat::Jpeg,
        OutputFormat::Webp => ImageFormat::WebP,
        OutputFormat::Gif => ImageFormat::Gif,
        OutputFormat::Bmp => ImageFormat::Bmp,
        OutputFormat::Tiff => ImageFormat::Tiff,
        OutputFormat::Tga => ImageFormat::Tga,
        OutputFormat::Ico => ImageFormat::Ico,
        OutputFormat::Qoi => ImageFormat::Qoi,
        OutputFormat::Pnm => ImageFormat::Pnm,
        OutputFormat::Exr => ImageFormat::OpenExr,
        OutputFormat::Hdr => ImageFormat::Hdr,
    }
}

fn format_name(format: ImageFormat) -> String {
    match format {
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Png => "png",
        ImageFormat::WebP => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Tga => "tga",
        ImageFormat::Ico => "ico",
        ImageFormat::Qoi => "qoi",
        ImageFormat::Pnm => "pnm",
        ImageFormat::OpenExr => "exr",
        ImageFormat::Hdr => "hdr",
        _ => "png",
    }
    .to_owned()
}

fn decode_err(err: image::ImageError) -> EngineError {
    EngineError::new(ErrorCode::Decode, err.to_string())
}

fn encode_err(err: image::ImageError) -> EngineError {
    EngineError::new(ErrorCode::Encode, err.to_string())
}

fn io_err(path: &Path, err: &std::io::Error) -> EngineError {
    EngineError::new(ErrorCode::Io, format!("{}: {err}", path.display()))
}

/// Read the EXIF orientation tag from a JPEG, if the file has one.
fn jpeg_orientation(data: &[u8]) -> Option<u8> {
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return None;
    }
    let mut index = 2;
    while index + 4 < data.len() {
        if data[index] != 0xff {
            return None;
        }
        let marker = data[index + 1];
        if marker == 0xd8 {
            index += 2;
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        let len = u16::from_be_bytes([data[index + 2], data[index + 3]]) as usize;
        if len < 2 || index + 2 + len > data.len() {
            return None;
        }
        if marker == 0xe1 {
            let segment = &data[index + 4..index + 2 + len];
            if let Some(orientation) = exif_orientation(segment) {
                return Some(orientation);
            }
        }
        index += 2 + len;
    }
    None
}

fn exif_orientation(segment: &[u8]) -> Option<u8> {
    let rest = segment.strip_prefix(b"Exif\0\0")?;
    if rest.len() < 8 {
        return None;
    }
    let le = match &rest[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |offset: usize| -> Option<u16> {
        let bytes = rest.get(offset..offset + 2)?;
        Some(if le {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        })
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let bytes = rest.get(offset..offset + 4)?;
        Some(if le {
            u32::from_le_bytes(bytes.try_into().ok()?)
        } else {
            u32::from_be_bytes(bytes.try_into().ok()?)
        })
    };
    if read_u16(2)? != 42 {
        return None;
    }
    let mut offset = usize::try_from(read_u32(4)?).ok()?;
    for _ in 0..8 {
        let count = read_u16(offset)? as usize;
        for entry in 0..count {
            let at = offset + 2 + entry * 12;
            if read_u16(at)? == 0x0112 {
                let value = read_u16(at + 8)?;
                if (1..=8).contains(&value) {
                    return u8::try_from(value).ok();
                }
            }
        }
        offset = usize::try_from(read_u32(offset + 2 + count * 12)?).ok()?;
        if offset == 0 {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Rgba;

    #[test]
    fn png_round_trip_is_exact() {
        let image = Image::from_rgba8(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 128]).unwrap();
        let format = FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        };
        let bytes = encode(&image, &format).unwrap();
        let dir = std::env::temp_dir().join(format!("bedabelizer-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pixel.png");
        atomic_write(&path, &bytes).unwrap();
        let (decoded, name) = decode(&path, &Settings::default()).unwrap();
        assert_eq!(name, "png");
        assert_eq!(decoded.to_rgba8_vec(), image.to_rgba8_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
