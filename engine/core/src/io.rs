//! Decode and encode the native formats, and write files atomically.

use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, Limits, RgbaImage,
};

use crate::error::{EngineError, ErrorCode, Result};
use crate::image::{Image, Metadata};
use crate::output::{FormatState, OutputFormat};
use crate::settings::Settings;
use crate::value::Rgba;

pub fn decode(path: &Path, settings: &Settings) -> Result<(Image, String)> {
    let bytes = std::fs::read(path).map_err(|err| io_err(path, &err))?;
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
    // Every format reports orientation, EXIF and ICC the same way, so PNG, WebP and TIFF
    // are oriented like JPEG. A damaged tag is ignored, not fatal.
    let orientation = decoder
        .orientation()
        .map_or(1, |orientation| orientation.to_exif());
    let exif = decoder.exif_metadata().ok().flatten();
    let metadata = Metadata {
        dpi: exif.as_deref().and_then(crate::exif::dpi),
        exif,
        icc: decoder.icc_profile().ok().flatten(),
    };
    let dynamic = DynamicImage::from_decoder(decoder).map_err(decode_err)?;
    let mut image = from_dynamic(dynamic)?;
    image.metadata = metadata;
    image.orientation = orientation;
    if settings.auto_orient {
        image.apply_orientation();
    }
    Ok((image, format_name))
}

/// Read the pixel size from the file header without decoding the image.
pub fn probe_dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = std::fs::File::open(path).ok()?;
    image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// The EXIF block of an image file, read from its header without decoding the pixels.
pub fn read_exif(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    decoder.exif_metadata().ok().flatten()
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
    // PNG and TIFF can hold 16-bit channels, so a 16-bit image keeps its depth.
    if image.is_rgba16() && matches!(format.format, OutputFormat::Png | OutputFormat::Tiff) {
        let samples = image.to_rgba16_vec();
        let mut cursor = Cursor::new(Vec::new());
        if format.format == OutputFormat::Png {
            let mut encoder = PngEncoder::new(&mut cursor);
            attach_metadata(&mut encoder, image);
            let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_ne_bytes()).collect();
            encoder
                .write_image(
                    &bytes,
                    image.width(),
                    image.height(),
                    ExtendedColorType::Rgba16,
                )
                .map_err(encode_err)?;
        } else {
            let buffer = image::ImageBuffer::<image::Rgba<u16>, _>::from_raw(
                image.width(),
                image.height(),
                samples,
            )
            .ok_or_else(size_mismatch)?;
            DynamicImage::ImageRgba16(buffer)
                .write_to(&mut cursor, ImageFormat::Tiff)
                .map_err(encode_err)?;
        }
        return Ok(cursor.into_inner());
    }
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
            let mut encoder = JpegEncoder::new_with_quality(&mut cursor, format.quality);
            attach_metadata(&mut encoder, image);
            encoder
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(encode_err)?;
        }
        OutputFormat::Webp => {
            // image 0.25's built-in WebP encoder is lossless only. Quality is kept on the
            // format state for later lossy encoding.
            let _ = format.quality;
            let mut encoder = WebPEncoder::new_lossless(&mut cursor);
            attach_metadata(&mut encoder, image);
            encoder
                .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
                .map_err(encode_err)?;
        }
        OutputFormat::Png => {
            let mut encoder = PngEncoder::new(&mut cursor);
            attach_metadata(&mut encoder, image);
            encoder
                .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
                .map_err(encode_err)?;
        }
        other => {
            // These encoders have no place for EXIF or ICC, so metadata is dropped.
            let buffer = RgbaImage::from_raw(width, height, pixels).ok_or_else(size_mismatch)?;
            DynamicImage::ImageRgba8(buffer)
                .write_to(&mut cursor, image_format(other))
                .map_err(encode_err)?;
        }
    }
    Ok(cursor.into_inner())
}

/// Hand ICC and EXIF to encoders that can store them. Encoders that cannot refuse, and
/// the metadata is dropped for that format.
fn attach_metadata<E: ImageEncoder>(encoder: &mut E, image: &Image) {
    if let Some(icc) = &image.metadata.icc {
        let _ = encoder.set_icc_profile(icc.clone());
    }
    if let Some(exif) = crate::exif::for_save(&image.metadata) {
        let _ = encoder.set_exif_metadata(exif);
    }
}

fn size_mismatch() -> EngineError {
    EngineError::new(
        ErrorCode::Encode,
        "pixel buffer does not match the image size",
    )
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
    static TEMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = parent.join(format!(
        ".bedabelizer-{pid}-{n}-{file_name}.partial",
        pid = std::process::id(),
        n = TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    ));
    let write_result = std::fs::write(&tmp, bytes).map_err(|err| io_err(&tmp, &err));
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    // `rename` replaces an existing file in one step on macOS, Linux and Windows, so the
    // old file is never missing. Deleting it first would lose it if the process died.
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

    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bedabelizer-io-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png_format() -> FormatState {
        FormatState {
            format: OutputFormat::Png,
            quality: 80,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        }
    }

    #[test]
    fn sixteen_bit_png_keeps_its_depth() {
        let values: Vec<u16> = vec![
            0, 0, 0, 65535, 257, 257, 257, 65535, 1000, 1000, 1000, 65535,
        ];
        let image = Image::from_rgba16(3, 1, values.clone()).unwrap();
        let dir = scratch_dir("deep");
        let path = dir.join("deep.png");
        atomic_write(&path, &encode(&image, &png_format()).unwrap()).unwrap();
        let (decoded, _) = decode(&path, &Settings::default()).unwrap();
        assert!(decoded.is_rgba16(), "decoded image lost its 16-bit depth");
        assert_eq!(decoded.to_rgba16_vec(), values);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overwrite_replaces_the_file_and_leaves_no_temp_files() {
        let dir = scratch_dir("replace");
        let path = dir.join("out.bin");
        atomic_write(&path, b"first").unwrap();
        atomic_write(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["out.bin".to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A minimal big-endian EXIF block whose only tag is the orientation.
    fn exif_with_orientation(orientation: u8) -> Vec<u8> {
        let mut exif = b"MM\0*\0\0\0\x08\0\x01".to_vec();
        exif.extend([0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1, 0, orientation, 0, 0]);
        exif.extend([0, 0, 0, 0]);
        exif
    }

    fn format_for(format: OutputFormat) -> FormatState {
        FormatState {
            format,
            quality: 90,
            lossless: false,
            background: Rgba::new(255, 255, 255, 255),
        }
    }

    fn tagged_image(orientation: u8) -> Image {
        let mut image = Image::from_rgba8(2, 1, vec![9, 0, 0, 255, 0, 0, 9, 255]).unwrap();
        image.metadata.exif = Some(exif_with_orientation(orientation));
        image.metadata.icc = Some(b"not-a-real-profile".to_vec());
        image
    }

    #[test]
    fn exif_orientation_is_applied_for_png_webp_and_jpeg_and_reset_in_kept_exif() {
        for (format, ext) in [
            (OutputFormat::Png, "png"),
            (OutputFormat::Webp, "webp"),
            (OutputFormat::Jpeg, "jpg"),
        ] {
            let dir = scratch_dir(&format!("orient-{ext}"));
            let path = dir.join(format!("tagged.{ext}"));
            atomic_write(
                &path,
                &encode(&tagged_image(6), &format_for(format)).unwrap(),
            )
            .unwrap();
            let (decoded, _) = decode(&path, &Settings::default()).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (1, 2),
                "{ext}: orientation 6 turns a 2x1 image into 1x2"
            );
            let exif = decoded.metadata.exif.as_ref().expect("EXIF kept");
            assert_eq!(
                image::metadata::Orientation::from_exif_chunk(exif),
                Some(image::metadata::Orientation::NoTransforms),
                "{ext}: kept EXIF must say upright"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn orientation_is_left_alone_when_auto_orient_is_off() {
        let dir = scratch_dir("no-orient");
        let path = dir.join("tagged.png");
        atomic_write(&path, &encode(&tagged_image(6), &png_format()).unwrap()).unwrap();
        let settings = Settings {
            auto_orient: false,
            ..Settings::default()
        };
        let (decoded, _) = decode(&path, &settings).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (2, 1));
        assert_eq!(decoded.orientation, 6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn icc_and_exif_survive_png_and_jpeg_round_trips_and_strip_removes_them() {
        for (format, ext) in [(OutputFormat::Png, "png"), (OutputFormat::Jpeg, "jpg")] {
            let dir = scratch_dir(&format!("meta-{ext}"));
            let path = dir.join(format!("meta.{ext}"));
            atomic_write(
                &path,
                &encode(&tagged_image(1), &format_for(format)).unwrap(),
            )
            .unwrap();
            let (decoded, _) = decode(&path, &Settings::default()).unwrap();
            assert_eq!(
                decoded.metadata.icc.as_deref(),
                Some(&b"not-a-real-profile"[..]),
                "{ext}: ICC profile lost"
            );
            assert!(decoded.metadata.exif.is_some(), "{ext}: EXIF lost");

            let mut stripped = decoded;
            stripped.clear_metadata();
            let path = dir.join(format!("stripped.{ext}"));
            atomic_write(&path, &encode(&stripped, &format_for(format)).unwrap()).unwrap();
            let (again, _) = decode(&path, &Settings::default()).unwrap();
            assert!(
                again.metadata.icc.is_none() && again.metadata.exif.is_none(),
                "{ext}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
