//! The `ToonValue` cell shared by every export that takes a value, and its one conversion into michi-core values.

use napi_derive::napi;

use super::num::{JsDecimals, JsFloat, JsInt};

/// Value type for a TOON row cell (JavaScript-friendly).
///
/// Use the `type` field to discriminate: `"str"`, `"int"`, `"float"`, `"bool"`, `"null"`.
#[napi(object, js_name = "ToonValue")]
#[derive(Debug, Clone, Default)]
pub struct JsToonValue {
    /// Discriminant: `"str"`, `"int"`, `"float"`, `"bool"`, or `"null"`.
    #[napi(js_name = "type")]
    pub r#type: String,
    /// The value when `type` is `"str"`.
    #[napi(js_name = "strVal")]
    pub str_val: Option<String>,
    /// The value when `type` is `"int"`.
    #[napi(js_name = "intVal", ts_type = "number")]
    pub int_val: Option<JsInt>,
    /// The value when `type` is `"float"`.
    #[napi(js_name = "floatVal", ts_type = "number")]
    pub float_val: Option<JsFloat>,
    /// The value when `type` is `"bool"`.
    #[napi(js_name = "boolVal")]
    pub bool_val: Option<bool>,
    /// Decimal places when `type` is `"float"`, in a list cell, a KV value or a status value alike. Rejected if
    /// outside [0, 20]. Omitted, the value keeps every digit it needs, so `1e-7` renders `1e-7` and `5e-324` renders
    /// `5e-324`. Given, it rounds as asked and never pads: `3.14159` with `decimalsVal: 2` renders `3.14`, `1e-7` with
    /// `decimalsVal: 2` renders `0`. An exact tie rounds to the even digit, unlike `Number.prototype.toFixed`: `0.125`
    /// with `decimalsVal: 2` renders `0.12` and `2.5` with `decimalsVal: 0` renders `2`.
    #[napi(js_name = "decimalsVal", ts_type = "number")]
    pub decimals_val: Option<JsDecimals>,
}

/// A key-value item for `AgentResponse.kvItems` and `renderKv` (JavaScript-friendly).
#[napi(object, js_name = "KvItem")]
#[derive(Debug, Clone)]
pub struct JsKvItem {
    /// The field name.
    pub key: String,
    /// The field value.
    pub value: JsToonValue,
}

/// A [`JsToonValue`] checked against its `type` tag: the payload that tag names is present, and no other is read.
/// Every value (TOON table cells, KV lines, status items) is built from this, so a tag is validated in one place.
pub(crate) enum Cell {
    Str(String),
    Int(JsInt),
    Float(JsFloat, Option<JsDecimals>),
    Bool(bool),
    Null,
}

impl JsToonValue {
    /// The checked cell. A payload without its tag, an unknown tag, or a tag without its payload is an error, so a
    /// misspelled `type` cannot silently drop a value.
    pub(crate) fn into_cell(self) -> napi::Result<Cell> {
        let missing = |tag: &str, field: &str| {
            napi::Error::from_reason(format!("ToonValue: type is \"{tag}\" but {field} is missing"))
        };
        match self.r#type.as_str() {
            "str" => self.str_val.map(Cell::Str).ok_or_else(|| missing("str", "strVal")),
            "int" => self.int_val.map(Cell::Int).ok_or_else(|| missing("int", "intVal")),
            "float" => {
                self.float_val.map(|f| Cell::Float(f, self.decimals_val)).ok_or_else(|| missing("float", "floatVal"))
            }
            "bool" => self.bool_val.map(Cell::Bool).ok_or_else(|| missing("bool", "boolVal")),
            "null" => Ok(Cell::Null),
            other => Err(napi::Error::from_reason(format!(
                "ToonValue: unknown type {other:?}: expected \"str\", \"int\", \"float\", \"bool\", or \"null\""
            ))),
        }
    }
}

impl From<Cell> for crate::toon::Value {
    /// The one michi value for a cell, in a list, a KV line or a status item alike. Without `decimalsVal` a float keeps
    /// its shortest round-trip digits ([`Value::Float`](crate::toon::Value::Float)); with it, it rounds to that many
    /// places ([`Value::Fixed`](crate::toon::Value::Fixed)).
    fn from(cell: Cell) -> Self {
        match cell {
            Cell::Str(s) => Self::Str(s.into()),
            Cell::Int(n) => Self::Int(n.get()),
            Cell::Float(f, None) => Self::Float(f.get()),
            Cell::Float(f, Some(places)) => Self::fixed(f.get(), places.get_u8()),
            Cell::Bool(b) => Self::Bool(b),
            Cell::Null => Self::Null,
        }
    }
}

/// UTF-8 bytes of the string in one cell (0 for other types).
#[cfg(test)]
pub(crate) fn cell_bytes(v: &JsToonValue) -> usize {
    v.str_val.as_ref().map_or(0, String::len)
}
