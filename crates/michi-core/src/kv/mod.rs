use crate::toon::Value;

/// A single key-value pair for [`render_kv`].
///
/// `#[non_exhaustive]`: build it with [`KvItem::new`]; the fields stay public.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct KvItem {
    /// The field name.
    pub key: String,
    /// The field value, rendered as the TOON primitive token [`Value`] writes.
    pub value: Value,
}

impl KvItem {
    /// A key-value pair.
    #[must_use]
    pub fn new(key: impl Into<String>, value: impl Into<Value>) -> Self {
        Self { key: key.into(), value: value.into() }
    }
}

/// Error returned by [`render_kv`] when the items cannot form a valid TOON document.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KvError {
    /// An item key is a root key michi writes itself (`totalCount`, `help`, `recovery`, `truncated`, `budget`,
    /// `sections`, `provenance`, `error`, `message` or `causes`). It is rejected whether or not that key
    /// is present in this document, so validity never depends on the data, and caller data never renders as one of
    /// michi's own blocks.
    ReservedKey {
        /// The offending key.
        key: String,
    },
    /// Two items share a key; a TOON object may not repeat a key (§14.3).
    DuplicateKey {
        /// The offending key.
        key: String,
    },
}

impl std::fmt::Display for KvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReservedKey { key } => {
                write!(f, "key {key:?} is a reserved document key ({})", crate::toon::ReservedRootKeys)
            }
            Self::DuplicateKey { key } => write!(f, "key {key:?} appears more than once"),
        }
    }
}

impl std::error::Error for KvError {}

/// Check that `items` can be the fields of a TOON root object next to michi's reserved keys.
pub(crate) fn validate_keys(items: &[KvItem]) -> Result<(), KvError> {
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        if crate::toon::is_reserved_root_key(&item.key) {
            return Err(KvError::ReservedKey { key: item.key.clone() });
        }
        if !seen.insert(item.key.as_str()) {
            return Err(KvError::DuplicateKey { key: item.key.clone() });
        }
    }
    Ok(())
}

/// Append one `key: value` line (§8), preceded by a LF when `out` is non-empty and does not already end in one.
pub(crate) fn push_kv_line(out: &mut String, key: &str, value: &Value) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    crate::toon::push_escaped_key(out, key);
    out.push_str(": ");
    crate::toon::render::push_value(out, value);
}

/// Render key-value pairs as a TOON 4.4 root object (§8): one `key: value` line per item, with no trailing newline.
///
/// Keys are quoted per §7.3 and values written as TOON primitives (see [`Value`]). Exactly one space follows each
/// colon, so values are not column-aligned. Returns the empty string (the empty TOON document) for empty `items`.
/// `totalCount` and `help[]` belong to [`crate::AgentResponse`]; add hints to a standalone block with
/// [`crate::append_hints`].
///
/// # Errors
///
/// [`KvError::ReservedKey`] for an item key michi writes itself (see the variant), and [`KvError::DuplicateKey`] for a
/// repeated key: either could make the document hold a duplicate key (§14.3).
pub fn render_kv(items: &[KvItem]) -> Result<String, KvError> {
    if items.is_empty() {
        return Ok(String::new());
    }
    validate_keys(items)?;
    let capacity = items.iter().map(|i| i.key.len() + 24).sum::<usize>() + 20;
    let mut out = String::with_capacity(capacity);
    for item in items {
        push_kv_line(&mut out, &item.key, &item.value);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(v: &Value) -> String {
        let mut out = String::new();
        crate::toon::render::push_value(&mut out, v);
        out
    }

    fn render(items: &[KvItem]) -> String {
        render_kv(items).expect("valid items")
    }

    #[test]
    fn single_key_renders_one_line_without_trailing_newline() {
        let items = vec![KvItem { key: "id".into(), value: Value::Int(1) }];
        assert_eq!(render(&items), "id: 1");
    }

    #[test]
    fn text_value_with_newline_stays_on_one_line() {
        let item = KvItem { key: "msg".into(), value: Value::from("line1\nline2") };
        let out = render(&[item]);
        assert_eq!(out.lines().count(), 1, "newline in value must not break the one-line-per-key format, got:\n{out}");
    }

    // \n and \r are neither emitted raw nor dropped -- the value is quoted (TOON 4.4 §7.2) and each renders
    // as its two-character escape (§7.1).
    #[test]
    fn newline_and_cr_in_text_value_are_quoted_and_escaped() {
        let item = KvItem { key: "k".into(), value: Value::from("line1\nline2\rline3") };
        assert_eq!(render(&[item]), "k: \"line1\\nline2\\rline3\"");
    }

    // Value::Null renders as the TOON null literal (§2).
    #[test]
    fn null_renders_as_null() {
        assert_eq!(value(&Value::Null), "null");
    }

    // The NaN token is independent of the places argument.
    #[test]
    fn nan_token_is_independent_of_places() {
        assert_eq!(value(&Value::fixed(f64::NAN, 2)), "null");
        assert_eq!(value(&Value::fixed(f64::NAN, 6)), "null");
    }

    // Negative Int renders with a leading minus sign.
    #[test]
    fn negative_int_renders_with_minus_sign() {
        let items = vec![KvItem { key: "n".into(), value: Value::Int(-7) }];
        assert_eq!(render(&items), "n: -7");
    }

    // Bool renders lowercase and unquoted, both directions.
    #[test]
    fn bool_renders_lowercase_unquoted() {
        assert_eq!(value(&Value::Bool(true)), "true");
        assert_eq!(value(&Value::Bool(false)), "false");
    }

    // Fixed rounds to its places. 3.14159 is the spec's pinned fixture value -- coincidentally
    // pi-adjacent, not an actual reference to std::f64::consts::PI.
    #[test]
    #[allow(clippy::approx_constant)]
    fn fixed_renders_with_given_places() {
        assert_eq!(value(&Value::fixed(3.14159, 2)), "3.14");
        assert_eq!(value(&Value::fixed(3.14159, 0)), "3");
    }

    #[test]
    fn fixed_places_never_pad_with_trailing_zeros() {
        assert_eq!(value(&Value::fixed(1.5, 3)), "1.5");
        assert_eq!(value(&Value::fixed(2.0, 2)), "2");
        assert_eq!(value(&Value::fixed(-0.001, 2)), "0");
    }

    // `Float` never rounds: a value needing more places than a u8 can count (below about 1e-255) keeps its shortest
    // round-trip digits in TOON and the JSON companion.
    #[test]
    fn float_keeps_values_that_need_more_than_255_places() {
        for (f, expected) in [
            (1e-256, "1e-256"),
            (1e-300, "1e-300"),
            (5e-324, "5e-324"),
            (-1.234_567_890_123_456_8e-250, "-1.2345678901234568e-250"),
            (0.1, "0.1"),
            (1e300, "1e+300"),
        ] {
            let v = Value::Float(f);
            assert_eq!(value(&v), expected, "TOON for {f:e}");
            let mut json = String::new();
            crate::json::push_value(&mut json, &v);
            assert_eq!(json, expected, "JSON for {f:e}");
            let back: f64 = json.parse().expect("a JSON number");
            assert_eq!(back.to_bits(), f.to_bits(), "{json} must read back as {f:e}");
        }
    }

    // Fixed rounds as asked, whatever its places: that is the caller's precision, not a lossy default.
    #[test]
    fn fixed_still_rounds_tiny_values() {
        assert_eq!(value(&Value::fixed(1e-300, 2)), "0");
        assert_eq!(value(&Value::fixed(1e-300, 255)), "0");
    }

    // Values are no longer column-aligned; TOON 4.4 §8/§12 require exactly one space after the
    // colon whatever the key lengths.
    #[test]
    fn exactly_one_space_follows_every_colon() {
        let items = vec![
            KvItem { key: "a".into(), value: Value::from("short") },
            KvItem { key: "longer_key".into(), value: Value::from("val") },
        ];
        assert_eq!(render(&items), "a: short\nlonger_key: val");
    }

    #[test]
    fn non_finite_floats_render_as_null() {
        assert_eq!(value(&Value::fixed(f64::INFINITY, 0)), "null");
        assert_eq!(value(&Value::fixed(f64::NEG_INFINITY, 0)), "null");
        assert_eq!(value(&Value::Float(f64::INFINITY)), "null");
        assert_eq!(value(&Value::Float(f64::NEG_INFINITY)), "null");
    }

    #[test]
    fn duration_renders_with_one_decimal() {
        assert_eq!(value(&Value::Duration(std::time::Duration::from_millis(1500))), "1.5s");
    }

    #[test]
    fn render_kv_capacity_covers_the_items() {
        let items = vec![KvItem { key: "id".into(), value: Value::Int(1) }];
        let out = render_kv(&items).expect("valid");
        assert!(out.capacity() >= "id".len() + 24, "capacity {} too small", out.capacity());
    }

    // The JSON companion writes a non-finite float exactly as the TOON body does, as
    // `null` (TOON 4.4 §3; also what JSON.stringify does), so the two surfaces never disagree. It used to write the
    // Rust tokens "NaN"/"inf"/"-inf" as strings. `Value`'s own serde form, which must round-trip, uses the strings
    // "NaN", "Infinity" and "-Infinity" instead (see tests/toon_value_wire.rs).
    #[test]
    fn non_finite_floats_in_json_are_null_like_the_toon_body() {
        for v in [
            Value::fixed(f64::NAN, 2),
            Value::fixed(f64::INFINITY, 0),
            Value::fixed(f64::NEG_INFINITY, 0),
            Value::Float(f64::NAN),
        ] {
            let mut json = String::new();
            crate::json::push_value(&mut json, &v);
            assert_eq!(json, "null", "{v:?}");
            assert_eq!(json, value(&v), "JSON and TOON tokens must agree for {v:?}");
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn float_nan_in_json_is_valid_json_with_serde() {
        let mut out = String::new();
        crate::json::push_value(&mut out, &Value::fixed(f64::NAN, 2));
        let parsed: serde_json::Value = serde_json::from_str(&out).expect("must be valid JSON");
        assert!(parsed.is_null(), "NaN must be JSON null");
    }

    // Null renders as a bare JSON null, not a string or absent.
    #[test]
    fn null_renders_as_bare_json_null() {
        let mut out = String::new();
        crate::json::push_value(&mut out, &Value::Null);
        assert_eq!(out, "null");
    }

    // Duration renders as a quoted JSON string, matching the
    // text-mode token.
    #[test]
    fn duration_renders_as_quoted_json_string() {
        let mut out = String::new();
        crate::json::push_value(&mut out, &Value::Duration(std::time::Duration::from_millis(1500)));
        assert_eq!(out, "\"1.5s\"");
    }

    // Bool renders as a bare JSON boolean, not a quoted string.
    #[test]
    fn bool_renders_as_bare_json_boolean() {
        let mut out = String::new();
        crate::json::push_value(&mut out, &Value::Bool(true));
        assert_eq!(out, "true");
    }
}
