//! Typed values passed between stack lines.

use crate::error::{EngineError, ErrorCode, Result};

/// The kind of value a slot produces or consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Color,
    Point,
    Rect,
    Number,
    String,
    Mask,
    ColorList,
    PointList,
    RectList,
    LineList,
}

impl ValueKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Point => "point",
            Self::Rect => "rect",
            Self::Number => "number",
            Self::String => "string",
            Self::Mask => "mask",
            Self::ColorList => "colorlist",
            Self::PointList => "pointlist",
            Self::RectList => "rectlist",
            Self::LineList => "linelist",
        }
    }
}

/// An 8-bit RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
    }

    pub fn parse_hex(text: &str) -> Result<Self> {
        let hex = text.trim().trim_start_matches('#');
        let expanded: String;
        let digits = match hex.len() {
            3 | 4 => {
                expanded = hex.chars().flat_map(|ch| [ch, ch]).collect();
                expanded.as_str()
            }
            6 | 8 => hex,
            _ => {
                return Err(EngineError::param("color", "is not a hex color"));
            }
        };
        if !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(EngineError::param("color", "is not a hex color"));
        }
        let mut bytes = [255; 4];
        let nibble_pairs = digits.len() / 2;
        for (i, pair) in digits.as_bytes().chunks(2).take(nibble_pairs).enumerate() {
            let text = std::str::from_utf8(pair).unwrap_or("00");
            bytes[i] = u8::from_str_radix(text, 16).unwrap_or(0);
        }
        Ok(Self::new(bytes[0], bytes[1], bytes[2], bytes[3]))
    }
}

/// A selection mask and the image size it was built for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Self> {
        let need = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || need != u64::try_from(data.len()).unwrap_or(u64::MAX) {
            return Err(EngineError::new(
                ErrorCode::ParamInvalid,
                "mask dimensions do not match its buffer",
            ));
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// A mask is stale when a later geometry change resized or moved the image.
    #[must_use]
    pub fn is_stale(&self, width: u32, height: u32) -> bool {
        self.width != width || self.height != height
    }
}

/// A point in image pixels, used by point lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

/// A box in image pixels, used by box lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A line segment in image pixels, used by line lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineF {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// A value produced by a line.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Color(Rgba),
    Point {
        x: f64,
        y: f64,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Number(f64),
    String(String),
    Mask(Mask),
    ColorList(Vec<Rgba>),
    PointList(Vec<PointF>),
    RectList(Vec<RectF>),
    LineList(Vec<LineF>),
}

impl Value {
    #[must_use]
    pub fn kind(&self) -> ValueKind {
        match self {
            Self::Color(_) => ValueKind::Color,
            Self::Point { .. } => ValueKind::Point,
            Self::Rect { .. } => ValueKind::Rect,
            Self::Number(_) => ValueKind::Number,
            Self::String(_) => ValueKind::String,
            Self::Mask(_) => ValueKind::Mask,
            Self::ColorList(_) => ValueKind::ColorList,
            Self::PointList(_) => ValueKind::PointList,
            Self::RectList(_) => ValueKind::RectList,
            Self::LineList(_) => ValueKind::LineList,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_round_trip() {
        let color = Rgba::parse_hex("#abc").unwrap();
        assert_eq!(color, Rgba::new(0xaa, 0xbb, 0xcc, 0xff));
        let full = Rgba::parse_hex("#11223344").unwrap();
        assert_eq!(full.to_hex(), "#11223344");
        assert!(Rgba::parse_hex("nope").is_err());
    }

    #[test]
    fn mask_records_the_size_it_was_built_at() {
        let mask = Mask::new(2, 2, vec![0, 255, 255, 0]).unwrap();
        assert!(!mask.is_stale(2, 2));
        assert!(mask.is_stale(3, 2));
    }
}
