//! The hand-built JSON writers behind every structured companion (`AgentResponse`'s JSON and `structuredContent`,
//! `DomainError`'s `render(OutputFormat::Json)`, the `params` cell of a recovery table). One copy of each writer, so a
//! shape fixed here is fixed everywhere. Hand-built so the default build needs no `serde_json`; the `serde` feature's derives are
//! checked against these writers in tests.

use std::fmt::Write as _;

use crate::recovery::RecoveryHint;
use crate::toon::Value;

/// Append `s` as a JSON string: quoted, with `"`, `\` and every control character below U+0020 escaped.
pub(crate) fn push_str(out: &mut String, s: &str) {
    crate::toon::push_escaped_quoted(out, s);
}

/// Append `true` or `false`.
pub(crate) fn push_bool(out: &mut String, b: bool) {
    out.push_str(if b { "true" } else { "false" });
}

/// Append an unsigned integer.
pub(crate) fn push_uint(out: &mut String, n: impl Into<u64>) {
    let _ = write!(out, "{}", n.into());
}

/// Append a JSON array: `[`, each item written by `item` with a comma between, `]`.
pub(crate) fn push_array<T>(
    out: &mut String,
    items: impl IntoIterator<Item = T>,
    mut item: impl FnMut(&mut String, T),
) {
    out.push('[');
    for (i, x) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        item(out, x);
    }
    out.push(']');
}

/// Append a JSON array of strings.
pub(crate) fn push_str_array<'a>(out: &mut String, items: impl IntoIterator<Item = &'a str>) {
    push_array(out, items, push_str);
}

/// Append a value: the JSON value matching the TOON token. Non-finite floats are `null`, the token the TOON body uses
/// (§3), so the surfaces agree; a `Fixed` is the rounded number and a duration the string `"1.5s"`.
pub(crate) fn push_value(out: &mut String, v: &Value) {
    match v {
        Value::Str(s) => push_str(out, s),
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::UInt(n) => push_uint(out, *n),
        Value::Float(f) => crate::toon::push_f64(out, *f),
        Value::Fixed { value, places } => {
            crate::toon::push_f64(out, crate::toon::render::round_to_places(*value, *places));
        }
        Value::Duration(d) => {
            out.push('"');
            crate::toon::render::push_duration(out, *d);
            out.push('"');
        }
        Value::Bool(b) => push_bool(out, *b),
        Value::Null => out.push_str("null"),
    }
}

/// Append recovery parameters as a JSON object. [`RecoveryHint::param`] and deserialization guarantee unique keys in
/// insertion order, so this writes them directly with no intermediate map.
pub(crate) fn push_params(out: &mut String, params: &[(String, Value)]) {
    out.push('{');
    for (i, (k, v)) in params.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_str(out, k);
        out.push(':');
        push_value(out, v);
    }
    out.push('}');
}

/// Append one recovery hint as `{"tool":…,"params":{…}}`, plus `"reason":…` only when it has one.
pub(crate) fn push_recovery(out: &mut String, r: &RecoveryHint) {
    out.push_str("{\"tool\":");
    push_str(out, r.tool());
    out.push_str(",\"params\":");
    push_params(out, r.params());
    if let Some(reason) = r.get_reason() {
        out.push_str(",\"reason\":");
        push_str(out, reason);
    }
    out.push('}');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn str_json(s: &str) -> String {
        let mut out = String::new();
        push_str(&mut out, s);
        out
    }

    #[test]
    fn strings_escape_quotes_backslashes_and_control_characters() {
        assert_eq!(str_json("a\"b\\c\nd\re\tf\u{1}g\u{1f}"), r#""a\"b\\c\nd\re\tf\u0001g\u001f""#);
        assert_eq!(str_json("é\u{2028}"), "\"é\u{2028}\"");
    }

    #[test]
    fn arrays_separate_items_with_one_comma() {
        let mut out = String::new();
        push_str_array(&mut out, ["a", "b", "c"]);
        assert_eq!(out, r#"["a","b","c"]"#);
        let mut empty = String::new();
        push_str_array(&mut empty, []);
        assert_eq!(empty, "[]");
    }

    #[test]
    fn recovery_omits_an_absent_reason() {
        let mut out = String::new();
        push_recovery(&mut out, &RecoveryHint::new("t").param("n", 1));
        assert_eq!(out, r#"{"tool":"t","params":{"n":1}}"#);
        out.clear();
        push_recovery(&mut out, &RecoveryHint::new("t").reason("why"));
        assert_eq!(out, r#"{"tool":"t","params":{},"reason":"why"}"#);
    }

    #[test]
    fn fixed_floats_match_toon_canonical_form() {
        for (f, places, expected) in
            [(1.5, 3u8, "1.5"), (-0.001, 2, "0"), (1e300, 0, "1e+300"), (2.0, 2, "2"), (1e-7, 10, "1e-7")]
        {
            let v = Value::fixed(f, places);
            let mut json_out = String::new();
            push_value(&mut json_out, &v);
            let mut toon_out = String::new();
            crate::toon::render::push_value(&mut toon_out, &v);
            assert_eq!(json_out, expected, "JSON for fixed({f}, {places})");
            assert_eq!(json_out, toon_out, "JSON and TOON must agree for fixed({f}, {places})");
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn recovery_matches_the_serde_wire_form() {
        let r = RecoveryHint::new("q\"t").param("k", Value::fixed(f64::NAN, 2)).reason("r\n");
        let mut out = String::new();
        push_recovery(&mut out, &r);
        let hand: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(hand["tool"], "q\"t");
        assert_eq!(hand["reason"], "r\n");
        assert!(hand["params"]["k"].is_null());
    }
}
