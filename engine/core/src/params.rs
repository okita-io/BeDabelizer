//! Operation parameters: sixteen types, defaults, ranges, and JSON values.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{EngineError, Result};
use crate::value::Rgba;

/// One declared parameter on an operation spec.
#[derive(Debug, Clone)]
pub struct Param {
    pub key: &'static str,
    pub label: &'static str,
    pub ty: ParamType,
    pub required: bool,
    pub help: &'static str,
    /// The value is measured in source pixels, so a proxy render scales it.
    pub pixels: bool,
    /// The value counts pixels (an area, not a length), so a proxy scales it by the square
    /// of the factor.
    pub pixel_area: bool,
}

/// The sixteen parameter types from the specification.
#[derive(Debug, Clone)]
pub enum ParamType {
    Int {
        default: i64,
        min: i64,
        max: i64,
    },
    Float {
        default: f64,
        min: f64,
        max: f64,
    },
    Percent {
        default: f64,
        min: f64,
        max: f64,
    },
    Angle {
        default: f64,
        min: f64,
        max: f64,
    },
    Bool {
        default: bool,
    },
    String {
        default: &'static str,
    },
    Enum {
        default: &'static str,
        choices: &'static [&'static str],
    },
    Color {
        default: [u8; 4],
    },
    Point {
        default: [f64; 2],
    },
    Rect {
        default: [f64; 4],
    },
    Size {
        default: [f64; 2],
    },
    Range {
        default: [f64; 2],
        min: f64,
        max: f64,
    },
    Path {
        default: &'static str,
    },
    Curve {
        default: &'static [(f64, f64)],
    },
    ColorList {
        default: &'static [[u8; 4]],
    },
    Font {
        family: &'static str,
        size: f64,
        weight: u16,
    },
}

impl Param {
    #[must_use]
    pub fn int(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Int {
                default: 0,
                min: i64::MIN / 2,
                max: i64::MAX / 2,
            },
        )
    }

    #[must_use]
    pub fn float(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Float {
                default: 0.0,
                min: -1.0e9,
                max: 1.0e9,
            },
        )
    }

    #[must_use]
    pub fn percent(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Percent {
                default: 100.0,
                min: 0.0,
                max: 100.0,
            },
        )
    }

    #[must_use]
    pub fn angle(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Angle {
                default: 0.0,
                min: -3600.0,
                max: 3600.0,
            },
        )
    }

    #[must_use]
    pub fn bool(key: &'static str, default: bool) -> Self {
        Self::bare(key, ParamType::Bool { default })
    }

    #[must_use]
    pub fn text(key: &'static str, default: &'static str) -> Self {
        Self::bare(key, ParamType::String { default })
    }

    #[must_use]
    pub fn choices(
        key: &'static str,
        choices: &'static [&'static str],
        default: &'static str,
    ) -> Self {
        Self::bare(key, ParamType::Enum { default, choices })
    }

    #[must_use]
    pub fn color(key: &'static str, default: [u8; 4]) -> Self {
        Self::bare(key, ParamType::Color { default })
    }

    #[must_use]
    pub fn point(key: &'static str, default: [f64; 2]) -> Self {
        Self::bare(key, ParamType::Point { default })
    }

    #[must_use]
    pub fn rect(key: &'static str, default: [f64; 4]) -> Self {
        Self::bare(key, ParamType::Rect { default })
    }

    #[must_use]
    pub fn size(key: &'static str, default: [f64; 2]) -> Self {
        Self::bare(key, ParamType::Size { default })
    }

    #[must_use]
    pub fn range(key: &'static str, default: [f64; 2]) -> Self {
        Self::bare(
            key,
            ParamType::Range {
                default,
                min: 0.0,
                max: 100.0,
            },
        )
    }

    #[must_use]
    pub fn path(key: &'static str, default: &'static str) -> Self {
        Self::bare(key, ParamType::Path { default })
    }

    #[must_use]
    pub fn curve(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Curve {
                default: &[(0.0, 0.0), (1.0, 1.0)],
            },
        )
    }

    #[must_use]
    pub fn color_list(key: &'static str) -> Self {
        Self::bare(key, ParamType::ColorList { default: &[] })
    }

    #[must_use]
    pub fn font(key: &'static str) -> Self {
        Self::bare(
            key,
            ParamType::Font {
                family: "sans-serif",
                size: 32.0,
                weight: 400,
            },
        )
    }

    fn bare(key: &'static str, ty: ParamType) -> Self {
        Self {
            key,
            label: key,
            ty,
            required: false,
            help: "",
            pixels: false,
            pixel_area: false,
        }
    }

    /// Mark this parameter as an area counted in pixels, such as the size of a speck.
    #[must_use]
    pub fn pixel_area(mut self) -> Self {
        self.pixel_area = true;
        self
    }

    /// Mark this parameter as a pixel measurement. Proxy previews scale it by the same
    /// factor as the image, so a 500 px crop on a half-size proxy becomes 250 px.
    #[must_use]
    pub fn pixels(mut self) -> Self {
        self.pixels = true;
        self
    }

    #[must_use]
    pub fn label(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    #[must_use]
    pub fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    #[must_use]
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    #[must_use]
    pub fn default_int(mut self, value: i64) -> Self {
        if let ParamType::Int { default, .. } = &mut self.ty {
            *default = value;
        }
        self
    }

    #[must_use]
    pub fn default_num(mut self, value: f64) -> Self {
        match &mut self.ty {
            ParamType::Float { default, .. }
            | ParamType::Percent { default, .. }
            | ParamType::Angle { default, .. } => *default = value,
            ParamType::Int { default, .. } => *default = value as i64,
            _ => {}
        }
        self
    }

    #[must_use]
    pub fn limit(mut self, min: f64, max: f64) -> Self {
        match &mut self.ty {
            ParamType::Float { min: a, max: b, .. }
            | ParamType::Percent { min: a, max: b, .. }
            | ParamType::Angle { min: a, max: b, .. }
            | ParamType::Range { min: a, max: b, .. } => {
                *a = min;
                *b = max;
            }
            ParamType::Int { min: a, max: b, .. } => {
                *a = min as i64;
                *b = max as i64;
            }
            _ => {}
        }
        self
    }

    #[must_use]
    pub fn default_json(&self) -> Value {
        match &self.ty {
            ParamType::Int { default, .. } => json!(default),
            ParamType::Float { default, .. }
            | ParamType::Percent { default, .. }
            | ParamType::Angle { default, .. } => json!(default),
            ParamType::Bool { default } => json!(default),
            ParamType::String { default }
            | ParamType::Enum { default, .. }
            | ParamType::Path { default } => {
                json!(default)
            }
            ParamType::Color { default } => {
                json!(Rgba::new(default[0], default[1], default[2], default[3]).to_hex())
            }
            ParamType::Point { default } => json!(default),
            ParamType::Rect { default } => json!(default),
            ParamType::Size { default } => json!(default),
            ParamType::Range { default, .. } => json!(default),
            ParamType::Curve { default } => {
                json!(default.iter().map(|(x, y)| [x, y]).collect::<Vec<_>>())
            }
            ParamType::ColorList { default } => {
                json!(
                    default
                        .iter()
                        .map(|c| Rgba::new(c[0], c[1], c[2], c[3]).to_hex())
                        .collect::<Vec<_>>()
                )
            }
            ParamType::Font {
                family,
                size,
                weight,
            } => json!({"family": family, "size": size, "weight": weight}),
        }
    }
}

/// Copy `values` with every pixel parameter multiplied by `scale`. Integers round and
/// stay at least 1. Rect and Size keep a width and height of at least 1.
#[must_use]
pub fn scale_pixel_params(params: &[Param], values: &Params, scale: f64) -> Params {
    let mut out = values.clone();
    if (scale - 1.0).abs() < f64::EPSILON {
        return out;
    }
    for param in params
        .iter()
        .filter(|param| param.pixels || param.pixel_area)
    {
        let Some(value) = values.get(param.key) else {
            continue;
        };
        let factor = if param.pixel_area {
            scale * scale
        } else {
            scale
        };
        let scaled = match (&param.ty, value) {
            (ParamType::Int { .. }, Value::Number(number)) => number.as_f64().map(|v| {
                // A positive size never rounds down to nothing. Zero and negative values
                // (an offset to the left, a padding of none) keep their meaning.
                let scaled = (v * factor).round() as i64;
                Value::from(if v >= 1.0 { scaled.max(1) } else { scaled })
            }),
            (ParamType::Float { .. }, Value::Number(number)) => {
                number.as_f64().map(|v| Value::from(v * factor))
            }
            (ParamType::Font { .. }, Value::Object(map)) => {
                let mut map = map.clone();
                if let Some(size) = map.get("size").and_then(Value::as_f64) {
                    map.insert("size".to_owned(), Value::from(size * factor));
                }
                Some(Value::Object(map))
            }
            (
                ParamType::Rect { .. } | ParamType::Size { .. } | ParamType::Point { .. },
                Value::Array(items),
            ) => {
                let scaled: Vec<Value> = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let v = item.as_f64().unwrap_or(0.0) * factor;
                        let extent = match param.ty {
                            ParamType::Rect { .. } => index >= 2,
                            ParamType::Size { .. } => true,
                            _ => false,
                        };
                        let rounded = v.round();
                        Value::from(if extent { rounded.max(1.0) } else { rounded })
                    })
                    .collect();
                Some(Value::Array(scaled))
            }
            _ => None,
        };
        if let Some(scaled) = scaled {
            out.insert(param.key, scaled);
        }
    }
    out
}

/// Parameter values as stored on a stack line. JSON object, stable key order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Params {
    map: BTreeMap<String, Value>,
}

impl Params {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        self.map.insert(key.into(), value);
    }

    pub fn remove(&mut self, key: &str) {
        self.map.remove(key);
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(key)
    }

    /// Value for `param`, or its default when the key is absent.
    pub fn resolve<'a>(&'a self, param: &'a Param) -> Result<&'a Value> {
        if let Some(value) = self.map.get(param.key) {
            validate(param, value)?;
            Ok(value)
        } else {
            Err(EngineError::param(param.key, "is missing"))
        }
    }
}

/// Validate one stored value against its declaration.
pub fn validate(param: &Param, value: &Value) -> Result<()> {
    match &param.ty {
        ParamType::Int { min, max, .. } => {
            let number = expect_i64(param.key, value)?;
            if number < *min || number > *max {
                return Err(EngineError::param(
                    param.key,
                    format!("is outside {min}..={max}"),
                ));
            }
        }
        ParamType::Float { min, max, .. }
        | ParamType::Percent { min, max, .. }
        | ParamType::Angle { min, max, .. } => {
            let number = expect_f64(param.key, value)?;
            if number < *min || number > *max {
                return Err(EngineError::param(
                    param.key,
                    format!("is outside {min}..={max}"),
                ));
            }
        }
        ParamType::Bool { .. } => {
            if !value.is_boolean() {
                return Err(EngineError::param(param.key, "must be true or false"));
            }
        }
        ParamType::String { .. } | ParamType::Path { .. } => {
            expect_str(param.key, value)?;
        }
        ParamType::Enum { choices, .. } => {
            let text = expect_str(param.key, value)?;
            if !choices.contains(&text) {
                return Err(EngineError::param(
                    param.key,
                    format!("must be one of {choices:?}"),
                ));
            }
        }
        ParamType::Color { .. } => {
            parse_color(param.key, value)?;
        }
        ParamType::Point { .. } => {
            let pair = expect_numbers(param.key, value, 2)?;
            if !pair.iter().all(|n| n.is_finite()) {
                return Err(EngineError::param(param.key, "must be finite"));
            }
        }
        ParamType::Rect { .. } => {
            let n = expect_numbers(param.key, value, 4)?;
            if n[2] < 0.0 || n[3] < 0.0 {
                return Err(EngineError::param(
                    param.key,
                    "rejects a negative width or height",
                ));
            }
        }
        ParamType::Size { .. } => {
            let n = expect_numbers(param.key, value, 2)?;
            if n[0] < 0.0 || n[1] < 0.0 {
                return Err(EngineError::param(param.key, "rejects a negative size"));
            }
        }
        ParamType::Range { min, max, .. } => {
            let n = expect_numbers(param.key, value, 2)?;
            if n[0] > n[1] {
                return Err(EngineError::param(
                    param.key,
                    "rejects a low value greater than high",
                ));
            }
            if n[0] < *min || n[1] > *max {
                return Err(EngineError::param(
                    param.key,
                    format!("is outside {min}..={max}"),
                ));
            }
        }
        ParamType::Curve { .. } => {
            let Value::Array(points) = value else {
                return Err(EngineError::param(param.key, "must be a list of points"));
            };
            let mut previous = f64::NEG_INFINITY;
            for point in points {
                let pair = expect_numbers(param.key, point, 2)?;
                if pair[0] < previous {
                    return Err(EngineError::param(param.key, "must be monotone in x"));
                }
                previous = pair[0];
            }
        }
        ParamType::ColorList { .. } => {
            let Value::Array(colors) = value else {
                return Err(EngineError::param(param.key, "must be a list of colors"));
            };
            for color in colors {
                parse_color(param.key, color)?;
            }
        }
        ParamType::Font { .. } => {
            let Value::Object(map) = value else {
                return Err(EngineError::param(param.key, "must be a font object"));
            };
            let Some(Value::String(_)) = map.get("family") else {
                return Err(EngineError::param(param.key, "needs a family"));
            };
            let Some(size) = map.get("size") else {
                return Err(EngineError::param(param.key, "needs a size"));
            };
            if expect_f64(param.key, size)? <= 0.0 {
                return Err(EngineError::param(param.key, "needs a positive size"));
            }
        }
    }
    Ok(())
}

pub fn read_i64(param: &Param, params: &Params) -> Result<i64> {
    match params.get(param.key) {
        Some(value) => expect_i64(param.key, value).and_then(|n| {
            validate(param, value)?;
            Ok(n)
        }),
        None => match &param.ty {
            ParamType::Int { default, .. } => Ok(*default),
            _ => Err(EngineError::param(param.key, "is not an integer parameter")),
        },
    }
}

pub fn read_f64(param: &Param, params: &Params) -> Result<f64> {
    match params.get(param.key) {
        Some(value) => {
            validate(param, value)?;
            expect_f64(param.key, value)
        }
        None => match &param.ty {
            ParamType::Float { default, .. }
            | ParamType::Percent { default, .. }
            | ParamType::Angle { default, .. } => Ok(*default),
            ParamType::Int { default, .. } => Ok(*default as f64),
            _ => Err(EngineError::param(param.key, "is not a number parameter")),
        },
    }
}

pub fn read_bool(param: &Param, params: &Params) -> Result<bool> {
    match params.get(param.key) {
        Some(value) => {
            validate(param, value)?;
            value
                .as_bool()
                .ok_or_else(|| EngineError::param(param.key, "must be true or false"))
        }
        None => match &param.ty {
            ParamType::Bool { default } => Ok(*default),
            _ => Err(EngineError::param(param.key, "is not a boolean parameter")),
        },
    }
}

pub fn read_string(param: &Param, params: &Params) -> Result<String> {
    match params.get(param.key) {
        Some(value) => {
            validate(param, value)?;
            Ok(expect_str(param.key, value)?.to_owned())
        }
        None => match &param.ty {
            ParamType::String { default }
            | ParamType::Enum { default, .. }
            | ParamType::Path { default } => Ok((*default).to_owned()),
            ParamType::Color { default } => {
                Ok(Rgba::new(default[0], default[1], default[2], default[3]).to_hex())
            }
            _ => Err(EngineError::param(param.key, "is not a string parameter")),
        },
    }
}

pub fn read_numbers(param: &Param, params: &Params, len: usize) -> Result<Vec<f64>> {
    match params.get(param.key) {
        Some(value) => {
            validate(param, value)?;
            expect_numbers(param.key, value, len)
        }
        None => Ok(match &param.ty {
            ParamType::Point { default } => default.to_vec(),
            ParamType::Rect { default } => default.to_vec(),
            ParamType::Size { default } => default.to_vec(),
            ParamType::Range { default, .. } => default.to_vec(),
            _ => vec![0.0; len],
        }),
    }
}

pub fn read_color(param: &Param, params: &Params) -> Result<Rgba> {
    match params.get(param.key) {
        Some(value) => parse_color(param.key, value),
        None => match &param.ty {
            ParamType::Color { default } => {
                Ok(Rgba::new(default[0], default[1], default[2], default[3]))
            }
            _ => Err(EngineError::param(param.key, "is not a color parameter")),
        },
    }
}

fn expect_i64(key: &str, value: &Value) -> Result<i64> {
    value
        .as_i64()
        .ok_or_else(|| EngineError::param(key, "must be an integer"))
}

fn expect_f64(key: &str, value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| EngineError::param(key, "must be a finite number"))
}

fn expect_str<'a>(key: &str, value: &'a Value) -> Result<&'a str> {
    value
        .as_str()
        .ok_or_else(|| EngineError::param(key, "must be text"))
}

fn expect_numbers(key: &str, value: &Value, len: usize) -> Result<Vec<f64>> {
    let Value::Array(items) = value else {
        return Err(EngineError::param(key, format!("must be {len} numbers")));
    };
    if items.len() != len {
        return Err(EngineError::param(key, format!("must be {len} numbers")));
    }
    items.iter().map(|item| expect_f64(key, item)).collect()
}

fn parse_color(key: &str, value: &Value) -> Result<Rgba> {
    if let Some(text) = value.as_str() {
        return Rgba::parse_hex(text).map_err(|_| EngineError::param(key, "is not a hex color"));
    }
    let nums = expect_numbers(
        key,
        value,
        if value.as_array().is_some_and(|a| a.len() == 3) {
            3
        } else {
            4
        },
    )?;
    let channel = |n: f64| -> Result<u8> {
        if (0.0..=255.0).contains(&n) {
            Ok(n.round() as u8)
        } else {
            Err(EngineError::param(key, "channels must be 0..=255"))
        }
    };
    Ok(Rgba::new(
        channel(nums[0])?,
        channel(nums[1])?,
        channel(nums[2])?,
        nums.get(3)
            .copied()
            .map(channel)
            .transpose()?
            .unwrap_or(255),
    ))
}

/// Validate every present key that the spec declares. Unknown keys are kept and ignored.
pub fn validate_params(spec: &[Param], params: &Params) -> Result<()> {
    for param in spec {
        if let Some(value) = params.get(param.key) {
            validate(param, value)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(param: &Param, value: Value) {
        validate(param, &value).unwrap();
        let mut params = Params::new();
        params.insert(param.key, value.clone());
        let text = serde_json::to_string(&params).unwrap();
        let back: Params = serde_json::from_str(&text).unwrap();
        assert_eq!(back, params);
        let again = serde_json::to_string(&back).unwrap();
        assert_eq!(again, text);
    }

    #[test]
    fn each_type_rejects_a_bad_value_and_round_trips_a_good_one() {
        let cases = [
            (Param::int("n").limit(0.0, 10.0), json!(3), json!(11)),
            (Param::float("n").limit(0.0, 1.0), json!(0.5), json!(2.0)),
            (Param::percent("n").limit(1.0, 100.0), json!(50), json!(0)),
            (
                Param::angle("n").limit(-180.0, 180.0),
                json!(90),
                json!(181),
            ),
            (Param::bool("n", false), json!(true), json!("yes")),
            (Param::text("n", ""), json!("photo"), json!(1)),
            (
                Param::choices("n", &["a", "b"], "a"),
                json!("b"),
                json!("c"),
            ),
            (
                Param::color("n", [0, 0, 0, 255]),
                json!("#fff"),
                json!("nope"),
            ),
            (
                Param::point("n", [0.0, 0.0]),
                json!([1.0, 2.0]),
                json!([1.0]),
            ),
            (
                Param::rect("n", [0.0, 0.0, 1.0, 1.0]),
                json!([1, 2, 3, 4]),
                json!([0, 0, -1, 4]),
            ),
            (
                Param::size("n", [1.0, 1.0]),
                json!([10, 20]),
                json!([-1, 2]),
            ),
            (
                Param::range("n", [0.0, 1.0]).limit(0.0, 10.0),
                json!([1, 2]),
                json!([3, 1]),
            ),
            (Param::path("n", ""), json!("wm.png"), json!(1)),
            (
                Param::curve("n"),
                json!([[0, 0], [1, 1]]),
                json!([[1, 0], [0, 1]]),
            ),
            (
                Param::color_list("n"),
                json!(["#fff", "#000"]),
                json!(["nope"]),
            ),
            (
                Param::font("n"),
                json!({"family": "serif", "size": 12, "weight": 700}),
                json!({"family": "serif", "size": 0}),
            ),
        ];
        for (param, good, bad) in cases {
            round_trip(&param, good);
            let err = validate(&param, &bad).unwrap_err();
            assert_eq!(err.code, crate::error::ErrorCode::ParamInvalid);
            assert!(err.message.contains(param.key), "{}", err.message);
        }
    }

    #[test]
    fn pixel_params_scale_with_a_proxy_and_other_params_do_not() {
        let params = vec![
            Param::int("width")
                .default_int(1)
                .limit(1.0, 1.0e5)
                .pixels(),
            Param::int("height")
                .default_int(1)
                .limit(1.0, 1.0e5)
                .pixels(),
            Param::rect("rect", [0.0, 0.0, 100.0, 100.0]).pixels(),
            Param::percent("percent")
                .default_num(100.0)
                .limit(1.0, 1000.0),
            Param::int("dx")
                .default_int(0)
                .limit(-100_000.0, 100_000.0)
                .pixels(),
        ];
        let mut values = Params::new();
        values.insert("width", serde_json::json!(800));
        values.insert("height", serde_json::json!(1));
        values.insert("rect", serde_json::json!([10, 20, 0, 5]));
        values.insert("percent", serde_json::json!(50));
        values.insert("dx", serde_json::json!(-10));
        let scaled = scale_pixel_params(&params, &values, 0.5);
        assert_eq!(scaled.get("width"), Some(&serde_json::json!(400)));
        assert_eq!(
            scaled.get("height"),
            Some(&serde_json::json!(1)),
            "never below 1"
        );
        assert_eq!(
            scaled.get("dx"),
            Some(&serde_json::json!(-5)),
            "offsets keep their sign"
        );
        assert_eq!(
            scaled.get("rect"),
            Some(&serde_json::json!([5.0, 10.0, 1.0, 3.0]))
        );
        assert_eq!(scaled.get("percent"), Some(&serde_json::json!(50)));
        assert_eq!(scale_pixel_params(&params, &values, 1.0), values);
    }

    #[test]
    fn scaling_keeps_zero_and_negative_values_and_scales_areas_and_fonts() {
        let params = vec![
            Param::int("pad").default_int(0).pixels(),
            Param::int("dx").default_int(0).pixels(),
            Param::int("speck").default_int(0).pixel_area(),
            Param::font("font").pixels(),
        ];
        let mut values = Params::new();
        values.insert("pad", serde_json::json!(0));
        values.insert("dx", serde_json::json!(-10));
        values.insert("speck", serde_json::json!(400));
        values.insert(
            "font",
            serde_json::json!({"family": "sans-serif", "size": 40.0, "weight": 400}),
        );
        let scaled = scale_pixel_params(&params, &values, 0.5);
        assert_eq!(
            scaled.get("pad"),
            Some(&serde_json::json!(0)),
            "zero stays zero"
        );
        assert_eq!(
            scaled.get("dx"),
            Some(&serde_json::json!(-5)),
            "offsets keep their sign"
        );
        assert_eq!(
            scaled.get("speck"),
            Some(&serde_json::json!(100)),
            "areas scale by the square"
        );
        assert_eq!(scaled.get("font").unwrap()["size"], 20.0);
        assert_eq!(scaled.get("font").unwrap()["family"], "sans-serif");
    }
}
