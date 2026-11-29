//! A small EXIF reader and writer for the ASCII tags, DPI, and GPS pointer.
//!
//! Rewritten files are big-endian TIFF. Stripping GPS clears the IFD0 pointer in
//! place, so every other tag stays at its original offset.

use crate::image::Metadata;

const TEXT_TAGS: &[(&str, u16, u16)] = &[
    ("ImageDescription", 0x010E, 2),
    ("Make", 0x010F, 2),
    ("Model", 0x0110, 2),
    ("DateTime", 0x0132, 2),
    ("Artist", 0x013B, 2),
    ("Copyright", 0x8298, 2),
    ("DateTimeOriginal", 0x9003, 2),
    ("DateTimeDigitized", 0x9004, 2),
    ("XMP", 0x02BC, 1),
    ("IPTC", 0x83BB, 1),
];

/// The text of one named field, from IFD0 or the Exif sub-IFD.
#[must_use]
pub(crate) fn text(data: &[u8], name: &str) -> Option<String> {
    let (_, tag, _) = TEXT_TAGS.iter().find(|(field, _, _)| *field == name)?;
    let (be, ifd0) = header(data)?;
    if let Some(value) = ifd_text(data, ifd0, be, *tag) {
        return Some(value);
    }
    let sub = ifd_long(data, ifd0, be, 0x8769)?;
    ifd_text(data, sub as usize, be, *tag)
}

/// Horizontal and vertical density in pixels per inch, when both rationals are present.
#[must_use]
pub(crate) fn dpi(data: &[u8]) -> Option<(u32, u32)> {
    let (be, ifd0) = header(data)?;
    let x = ifd_rational(data, ifd0, be, 0x011A)?;
    let y = ifd_rational(data, ifd0, be, 0x011B).unwrap_or(x);
    Some((x, y))
}

/// Clear the GPS IFD pointer. The rest of the block is unchanged.
#[must_use]
pub(crate) fn strip_gps(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    let Some((be, ifd0)) = header(&out) else {
        return out;
    };
    let Some(count) = read_u16(&out, ifd0, be) else {
        return out;
    };
    for index in 0..count as usize {
        let entry = ifd0 + 2 + index * 12;
        if read_u16(&out, entry, be) == Some(0x8825) {
            write_u16(&mut out, entry, be, 0);
        }
    }
    out
}

/// Write one text field into a new or existing IFD0. Unknown names return `None`.
#[must_use]
pub(crate) fn with_text(data: Option<&[u8]>, name: &str, value: &str) -> Option<Vec<u8>> {
    let (tag, kind) = TEXT_TAGS
        .iter()
        .find(|(field, _, _)| *field == name)
        .map(|(_, tag, kind)| (*tag, *kind))?;
    let mut items = load(data.unwrap_or(&[]));
    items.retain(|item| item.tag != tag);
    let bytes = if kind == 2 {
        let mut bytes = value.as_bytes().to_vec();
        bytes.push(0);
        bytes
    } else {
        value.as_bytes().to_vec()
    };
    items.push(Item {
        tag,
        kind,
        count: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        payload: bytes,
    });
    Some(store(&items))
}

/// Write X and Y resolution (inches) without dropping the other IFD0 values.
#[must_use]
pub(crate) fn with_dpi(data: &[u8], x: u32, y: u32) -> Vec<u8> {
    let mut items = load(data);
    items.retain(|item| item.tag != 0x011A && item.tag != 0x011B && item.tag != 0x0128);
    items.push(rational(0x011A, x));
    items.push(rational(0x011B, y));
    items.push(Item {
        tag: 0x0128,
        kind: 3,
        count: 1,
        payload: 2u16.to_be_bytes().to_vec(),
    });
    store(&items)
}

/// The EXIF block a file should store, with a density merged in when one was set.
#[must_use]
pub(crate) fn for_save(metadata: &Metadata) -> Option<Vec<u8>> {
    match (&metadata.exif, metadata.dpi) {
        (_, Some((x, y))) => Some(with_dpi(metadata.exif.as_deref().unwrap_or(&[]), x, y)),
        (Some(exif), None) => Some(exif.clone()),
        (None, None) => None,
    }
}

struct Item {
    tag: u16,
    kind: u16,
    count: u32,
    payload: Vec<u8>,
}

fn rational(tag: u16, value: u32) -> Item {
    let mut payload = value.to_be_bytes().to_vec();
    payload.extend(1u32.to_be_bytes());
    Item {
        tag,
        kind: 5,
        count: 1,
        payload,
    }
}

fn load(data: &[u8]) -> Vec<Item> {
    let Some((be, ifd0)) = header(data) else {
        return Vec::new();
    };
    let Some(count) = read_u16(data, ifd0, be) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for index in 0..count as usize {
        let entry = ifd0 + 2 + index * 12;
        let Some(tag) = read_u16(data, entry, be) else {
            continue;
        };
        // Sub-IFD pointers stay valid only while the original bytes stay put.
        // A rewritten IFD0 drops them rather than pointing at the wrong offset.
        if tag == 0 || tag == 0x8769 || tag == 0x8825 || tag == 0x014A {
            continue;
        }
        let Some(kind) = read_u16(data, entry + 2, be) else {
            continue;
        };
        let Some(count) = read_u32(data, entry + 4, be) else {
            continue;
        };
        let size = type_size(kind).saturating_mul(count as usize);
        let raw = if size <= 4 {
            data.get(entry + 8..entry + 8 + size).unwrap_or(&[])
        } else {
            let Some(offset) = read_u32(data, entry + 8, be) else {
                continue;
            };
            data.get(offset as usize..offset as usize + size)
                .unwrap_or(&[])
        };
        if raw.len() != size {
            continue;
        }
        items.push(Item {
            tag,
            kind,
            count,
            payload: to_be(raw, kind, be),
        });
    }
    items
}

fn store(items: &[Item]) -> Vec<u8> {
    let mut out = vec![b'M', b'M', 0, 42, 0, 0, 0, 8];
    let count = u16::try_from(items.len()).unwrap_or(u16::MAX);
    out.extend(count.to_be_bytes());
    let table = out.len();
    out.resize(table + items.len() * 12 + 4, 0);
    let mut payload_at = out.len();
    for (index, item) in items.iter().enumerate().take(count as usize) {
        let entry = table + index * 12;
        write_u16(&mut out, entry, true, item.tag);
        write_u16(&mut out, entry + 2, true, item.kind);
        write_u32(&mut out, entry + 4, true, item.count);
        if item.payload.len() <= 4 {
            for (offset, byte) in item.payload.iter().enumerate() {
                out[entry + 8 + offset] = *byte;
            }
        } else {
            write_u32(&mut out, entry + 8, true, payload_at as u32);
            out.extend_from_slice(&item.payload);
            payload_at += item.payload.len();
        }
    }
    out
}

fn to_be(raw: &[u8], kind: u16, be: bool) -> Vec<u8> {
    if be {
        return raw.to_vec();
    }
    let width = match kind {
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 4,
        _ => return raw.to_vec(),
    };
    let mut out = raw.to_vec();
    for chunk in out.chunks_exact_mut(width) {
        chunk.reverse();
    }
    out
}

fn type_size(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 1,
    }
}

fn header(data: &[u8]) -> Option<(bool, usize)> {
    let be = match data.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    if read_u16(data, 2, be)? != 42 {
        return None;
    }
    Some((be, read_u32(data, 4, be)? as usize))
}

fn ifd_text(data: &[u8], offset: usize, be: bool, tag: u16) -> Option<String> {
    let count = read_u16(data, offset, be)? as usize;
    for index in 0..count {
        let entry = offset + 2 + index * 12;
        if read_u16(data, entry, be)? != tag {
            continue;
        }
        let kind = read_u16(data, entry + 2, be)?;
        if kind != 1 && kind != 2 && kind != 7 {
            continue;
        }
        let length = read_u32(data, entry + 4, be)? as usize;
        let start = if length <= 4 {
            entry + 8
        } else {
            read_u32(data, entry + 8, be)? as usize
        };
        let bytes = data.get(start..start + length)?;
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        return Some(String::from_utf8_lossy(&bytes[..end]).trim().to_owned());
    }
    None
}

fn ifd_long(data: &[u8], offset: usize, be: bool, tag: u16) -> Option<u32> {
    let count = read_u16(data, offset, be)? as usize;
    for index in 0..count {
        let entry = offset + 2 + index * 12;
        if read_u16(data, entry, be)? == tag {
            return read_u32(data, entry + 8, be);
        }
    }
    None
}

fn ifd_rational(data: &[u8], offset: usize, be: bool, tag: u16) -> Option<u32> {
    let count = read_u16(data, offset, be)? as usize;
    for index in 0..count {
        let entry = offset + 2 + index * 12;
        if read_u16(data, entry, be)? != tag || read_u16(data, entry + 2, be)? != 5 {
            continue;
        }
        let start = read_u32(data, entry + 8, be)? as usize;
        let bytes = data.get(start..start + 8)?;
        let num = read_u32(bytes, 0, be)?;
        let den = read_u32(bytes, 4, be)?;
        if den == 0 {
            return None;
        }
        return Some(num / den);
    }
    None
}

fn read_u16(data: &[u8], at: usize, be: bool) -> Option<u16> {
    let bytes = data.get(at..at + 2)?;
    Some(if be {
        u16::from_be_bytes([bytes[0], bytes[1]])
    } else {
        u16::from_le_bytes([bytes[0], bytes[1]])
    })
}

fn read_u32(data: &[u8], at: usize, be: bool) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(if be {
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    } else {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    })
}

fn write_u16(data: &mut [u8], at: usize, be: bool, value: u16) {
    let bytes = if be {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    };
    data[at..at + 2].copy_from_slice(&bytes);
}

fn write_u32(data: &mut [u8], at: usize, be: bool, value: u32) {
    let bytes = if be {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    };
    data[at..at + 4].copy_from_slice(&bytes);
}
