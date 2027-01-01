//! JSON Schemas for integer fields that state the bounds serde enforces. schemars' defaults give only a `format`
//! (`int64`, `uint8`), which validators treat as a note, so the schema admitted values serde rejects (`2^63` for an
//! `i64`, `256` for a `u8`).
//!
//! Many validators read schema numbers as f64, which cannot hold `i64::MAX` or `u64::MAX`, so the upper bound of those
//! two is the exclusive power of two above them (`exclusiveMaximum: 2^63`), which f64 holds exactly.

use schemars::{json_schema, Schema, SchemaGenerator};

/// `[-2^63, 2^63)`.
pub(crate) fn i64(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "integer",
        "format": "int64",
        "minimum": -9_223_372_036_854_775_808.0,
        "exclusiveMaximum": 9_223_372_036_854_775_808.0
    })
}

/// `[0, 2^64)`.
pub(crate) fn u64(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "integer", "format": "uint64", "minimum": 0, "exclusiveMaximum": 18_446_744_073_709_551_616.0 })
}

/// `[0, 255]`.
pub(crate) fn u8(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "integer", "format": "uint8", "minimum": 0, "maximum": 255 })
}

/// A `std::time::Duration` in serde's form, `{"secs": u64, "nanos": u32}`, with both fields required and no others.
/// `nanos` is bounded to `[0, 10^9)`, the form serde writes. serde also reads a larger `nanos` and carries it into
/// `secs` (failing on overflow), so the schema is narrower than the deserializer there, never wider.
pub(crate) fn duration(generator: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "object",
        "properties": {
            "secs": u64(generator),
            "nanos": { "type": "integer", "format": "uint32", "minimum": 0, "maximum": 999_999_999 }
        },
        "required": ["secs", "nanos"],
        "additionalProperties": false
    })
}
