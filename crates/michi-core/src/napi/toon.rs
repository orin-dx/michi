//! The one-shot list renders `renderToon` and `renderKv`, and the status item `AgentResponse.status` takes.

use napi::bindgen_prelude::Unknown;
use napi_derive::napi;

use super::input::{self, Budget, List, MAX_FIELDS, MAX_NAME_BYTES, MAX_ROWS};
use super::value::{JsKvItem, JsToonValue};

/// Options for rendering a TOON document (JavaScript-friendly).
#[napi(object, js_name = "ToonOptions")]
#[derive(Debug, Clone)]
pub struct JsToonOptions {
    /// Snake_case type name, e.g. `"issue"`, `"component"`.
    #[napi(js_name = "typeName")]
    pub type_name: String,
    /// Ordered field names for the header.
    pub fields: Vec<String>,
    /// Rows, each a Vec of values parallel to `fields`. Capped at `MAX_ROWS`
    /// rows and `MAX_FIELDS` values per row.
    // Named explicitly: napi-derive resolves a field's type name only for modules it has already expanded.
    #[napi(ts_type = "Array<Array<ToonValue>>")]
    pub rows: Vec<Vec<JsToonValue>>,
}

/// Render one TOON list from options: the entry and the `truncated` block for any cut cell. `totalCount` and `help[]`
/// belong to `AgentResponse`.
///
/// # Errors
///
/// Returns an error if `rows`, `fields`, or any row's value count
/// exceeds this module's hard size limits (`MAX_ROWS`, `MAX_FIELDS`)
/// — an unbounded caller-supplied collection here would let a
/// single JS call force unbounded synchronous allocation on Node's event
/// loop, which `#[napi(catch_unwind)]` alone does not guard against. The
/// limits are checked on the JS arrays before anything is converted, and
/// the call's cells (at most 1,000,000) and string bytes (at most 16 MiB in
/// all, 1 MiB per cell, 4 KiB for `typeName` or a field name) are counted as they are read. Also
/// returns an error if `ToonOptions::validate()` rejects the input — a row
/// whose value count differs from `fields.len()`, a field name repeated in
/// `fields`, a reserved `type_name` (a root key michi writes itself, such as `help` or `error`), or a
/// document over michi-core's shape caps. Any other type
/// or field name is valid and is quoted when TOON 4.4 §7.3 requires.
/// The error `reason` is `toon_validation_failed: ` followed by the `ToonError` Display text.
#[napi(catch_unwind, js_name = "renderToon", ts_args_type = "opts: ToonOptions")]
pub fn render_toon(opts: Unknown<'_>) -> napi::Result<String> {
    let mut budget = Budget::new();
    let obj = input::object(opts, "opts")?;
    let rows = input::list_prop(&obj, "rows")?;
    let fields = input::list_prop(&obj, "fields")?;
    input::check_len("rows", rows.len(), MAX_ROWS)?;
    input::check_len("fields", fields.len(), MAX_FIELDS)?;
    let opts = JsToonOptions {
        type_name: budget.string_prop(&obj, "typeName", "typeName", MAX_NAME_BYTES)?,
        fields: budget.strings(&fields, "fields", MAX_FIELDS, "field name", MAX_NAME_BYTES)?,
        rows: budget.rows(&rows, MAX_ROWS, MAX_FIELDS, "maximum fields per row")?,
    };
    toon_document(opts)
}

/// The document for options whose collection sizes the caller has already bounded (see [`render_toon`]).
fn toon_document(opts: JsToonOptions) -> napi::Result<String> {
    let rows = opts
        .rows
        .into_iter()
        .map(|row| row.into_iter().map(|v| Ok(v.into_cell()?.into())).collect::<napi::Result<Vec<_>>>())
        .collect::<napi::Result<Vec<_>>>()?;
    let toon_opts = crate::toon::ToonOptions::new(opts.type_name, opts.fields, rows);
    let doc = crate::toon::ToonDocument::validate(&toon_opts)
        .map_err(|e| napi::Error::from_reason(format!("toon_validation_failed: {e}")))?;
    let render_bound = crate::footprint::toon_text_bound(&toon_opts);
    if render_bound > input::MAX_RENDER_BYTES {
        return Err(napi::Error::from_reason(format!(
            "output would render up to {render_bound} bytes, maximum {}",
            input::MAX_RENDER_BYTES
        )));
    }
    Ok(doc.render())
}

/// Render key-value pairs as a TOON 4.4 root object: `key: value` lines.
///
/// # Errors
///
/// Rejects a duplicate key or a reserved root key such as `help` or `message` (`kv_validation_failed: …`),
/// and inputs over the caps: 1,000 items, 4 KiB per key, 1 MiB per value, 16 MiB of strings per call.
#[napi(catch_unwind, js_name = "renderKv", ts_args_type = "items: Array<KvItem>")]
pub fn render_kv(items: Unknown<'_>) -> napi::Result<String> {
    let mut budget = Budget::new();
    let items = List::new(items, "items")?;
    input::check_len("items", items.len(), MAX_FIELDS)?;
    let items = budget.kv_items(&items, MAX_FIELDS)?;
    kv_document(items)
}

fn kv_document(items: Vec<JsKvItem>) -> napi::Result<String> {
    let converted = items
        .into_iter()
        .map(|i| Ok(crate::kv::KvItem::new(i.key, crate::toon::Value::from(i.value.into_cell()?))))
        .collect::<napi::Result<Vec<_>>>()?;
    crate::kv::render_kv(&converted).map_err(|e| napi::Error::from_reason(format!("kv_validation_failed: {e}")))
}

/// A component status item for `AgentResponse.status`.
#[napi(object, js_name = "StatusItem")]
#[derive(Debug, Clone)]
pub struct JsStatusItem {
    /// Component key.
    pub key: String,
    /// Component value.
    #[napi(ts_type = "ToonValue")]
    pub value: JsToonValue,
    /// Health state: `"ok"`, `"degraded: <reason>"`, or `"error: <reason>"`; omitted renders `null`.
    pub health: Option<String>,
}

/// A `health` string as the status table's optional [`crate::status::Health`].
fn parse_health(health: Option<&str>) -> napi::Result<Option<crate::status::Health>> {
    use crate::status::Health;
    match health {
        None => Ok(None),
        Some("ok") => Ok(Some(Health::Ok)),
        Some(h) => {
            if let Some(reason) = h.strip_prefix("degraded:") {
                Ok(Some(Health::Degraded(reason.trim().to_string())))
            } else if let Some(reason) = h.strip_prefix("error:") {
                Ok(Some(Health::Error(reason.trim().to_string())))
            } else {
                Err(napi::Error::from_reason(format!(
                    "unknown health value {h:?}: expected \"ok\", \"degraded: <reason>\", or \"error: <reason>\""
                )))
            }
        }
    }
}

/// A `StatusResponse` for `AgentResponse.status`, each item's `health` parsed.
pub(super) fn build_status(
    tool_name: String,
    description: String,
    items: Vec<JsStatusItem>,
) -> napi::Result<crate::status::StatusResponse> {
    let status_items = items
        .into_iter()
        .map(|i| {
            let mut item = crate::status::StatusItem::new(i.key, crate::toon::Value::from(i.value.into_cell()?));
            if let Some(health) = parse_health(i.health.as_deref())? {
                item = item.health(health);
            }
            Ok(item)
        })
        .collect::<napi::Result<Vec<_>>>()?;
    Ok(crate::status::StatusResponse::new(tool_name, description, status_items))
}

#[cfg(test)]
mod tests {
    use super::super::num::{JsDecimals, JsFloat, JsInt};
    use super::*;

    pub(crate) fn value(t: &str) -> JsToonValue {
        JsToonValue { r#type: t.to_string(), ..JsToonValue::default() }
    }

    fn opts(type_name: &str, fields: &[&str], rows: Vec<Vec<JsToonValue>>) -> JsToonOptions {
        JsToonOptions {
            type_name: type_name.to_string(),
            fields: fields.iter().map(|f| (*f).to_string()).collect(),
            rows,
        }
    }

    fn str_cell(s: &str) -> JsToonValue {
        JsToonValue { str_val: Some(s.to_string()), ..value("str") }
    }

    fn int_cell(n: f64) -> JsToonValue {
        JsToonValue { int_val: Some(JsInt::try_from(n).expect("a valid int")), ..value("int") }
    }

    #[test]
    fn render_toon_basic() {
        let o = opts("issue", &["id"], vec![vec![int_cell(1.0)]]);
        let out = toon_document(o).expect("valid input renders");
        assert!(out.starts_with("issue[1]{id}:"));
    }

    #[test]
    fn render_toon_renders_int_beyond_i32_range() {
        let o = opts("t", &["a"], vec![vec![int_cell(1_755_000_000_000.0)]]);
        assert_eq!(toon_document(o).expect("valid input renders"), "t[1]{a}:\n  1755000000000");
    }

    #[test]
    fn render_toon_rejects_row_length_mismatch() {
        let err = toon_document(opts("t", &["a", "b"], vec![vec![str_cell("x")]])).expect_err("mismatched row");
        assert_eq!(err.reason, "toon_validation_failed: row 0 has 1 values but 2 fields declared");
    }

    #[test]
    fn render_toon_quotes_structural_char_in_type_name() {
        let out = toon_document(opts("a[b]", &["x"], vec![vec![str_cell("v")]])).expect("quoted per TOON 4.4 §7.3");
        assert_eq!(out, "\"a[b]\"[1]{x}:\n  v");
    }

    #[test]
    fn render_toon_rejects_reserved_type_name() {
        let err = toon_document(opts("help", &["x"], vec![])).expect_err("reserved type_name must be rejected");
        assert_eq!(
            err.reason,
            "toon_validation_failed: type_name \"help\" is a reserved document key (totalCount, help, recovery, \
             truncated, budget, sections, provenance, error, message, causes)"
        );
    }

    #[test]
    fn render_toon_quotes_structural_char_in_field_name() {
        let out = toon_document(opts("t", &["a,b"], vec![vec![str_cell("v")]])).expect("quoted per TOON 4.4 §7.3");
        assert_eq!(out, "t[1]{\"a,b\"}:\n  v");
    }

    #[test]
    fn render_toon_rejects_duplicate_field_name() {
        let err = toon_document(opts("t", &["a", "a"], vec![])).expect_err("duplicate field name");
        assert_eq!(err.reason, "toon_validation_failed: field \"a\" appears more than once");
    }

    #[test]
    fn render_toon_rejects_int_with_missing_int_val() {
        let err = toon_document(opts("t", &["a"], vec![vec![value("int")]])).expect_err("missing intVal");
        assert!(err.reason.contains("intVal"), "error should name the missing field, got: {}", err.reason);
    }

    #[test]
    fn render_toon_rejects_unknown_type_even_with_a_present_payload() {
        let mut v = value("integer");
        v.int_val = Some(JsInt::try_from(42.0).expect("42 is valid"));
        let err = toon_document(opts("t", &["a"], vec![vec![v]])).expect_err("unrecognized type must error");
        assert!(err.reason.contains("integer"), "error should name the offending type, got: {}", err.reason);
    }

    #[test]
    fn render_toon_accepts_explicit_null_with_no_payload() {
        assert!(toon_document(opts("t", &["a"], vec![vec![value("null")]])).is_ok());
    }

    fn kv_item(k: &str) -> JsKvItem {
        JsKvItem { key: k.to_string(), value: value("null") }
    }

    #[test]
    fn render_kv_rejects_bool_with_missing_bool_val() {
        let items = vec![JsKvItem { key: "k".to_string(), value: value("bool") }];
        let err = kv_document(items).expect_err("missing boolVal must error, not default to false");
        assert!(err.reason.contains("boolVal"), "error should name the missing field, got: {}", err.reason);
    }

    #[test]
    fn render_kv_rejects_duplicate_and_reserved_keys() {
        let err = kv_document(vec![kv_item("a"), kv_item("a")]).expect_err("duplicate key");
        assert_eq!(err.reason, "kv_validation_failed: key \"a\" appears more than once");
        let err = kv_document(vec![kv_item("help")]).expect_err("reserved key");
        assert_eq!(
            err.reason,
            "kv_validation_failed: key \"help\" is a reserved document key (totalCount, help, recovery, truncated, \
             budget, sections, provenance, error, message, causes)"
        );
    }

    // An unrecognized type must reject, not silently discard a possibly-present payload (PROOF-NAPI-001).
    // `"null"` remains the sole legitimate no-payload discriminant.
    #[test]
    fn kv_rejects_unrecognized_value_type_instead_of_defaulting_to_missing() {
        let item = JsKvItem { key: "id".into(), value: value("unrecognized-type") };
        let err = kv_document(vec![item]).expect_err("unrecognized type must error");
        assert!(err.reason.contains("unrecognized-type"), "error should name the offending type, got: {}", err.reason);
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn render_kv_napi_float_default_decimals() {
        let item = JsKvItem {
            key: "score".into(),
            value: JsToonValue {
                float_val: Some(JsFloat::try_from(3.14159).expect("3.14159 is finite")),
                ..value("float")
            },
        };
        let out = kv_document(vec![item]).unwrap();
        assert_eq!(out, "score: 3.14159", "the shortest exact decimals by default, then canonical (no padding)");
    }

    #[test]
    fn render_kv_napi_float_without_decimals_keeps_small_and_long_values_exact() {
        let float = |f: f64| JsToonValue { float_val: Some(JsFloat::try_from(f).expect("finite")), ..value("float") };
        for (f, expected) in [
            (1e-7, "x: 1e-7"),
            (0.000_000_123_4, "x: 1.234e-7"),
            (0.123_456_789, "x: 0.123456789"),
            (2.0, "x: 2"),
            (1e21, "x: 1e+21"),
            // Need more than 255 decimal places: these rendered `x: 0`.
            (1e-256, "x: 1e-256"),
            (1e-300, "x: 1e-300"),
            (5e-324, "x: 5e-324"),
            (-1.234_567_890_123_456_8e-250, "x: -1.2345678901234568e-250"),
        ] {
            let out = kv_document(vec![JsKvItem { key: "x".into(), value: float(f) }]).unwrap();
            assert_eq!(out, expected, "{f}");
        }
        let status = build_status(
            "tool".into(),
            "desc".into(),
            vec![JsStatusItem { key: "lag".into(), value: float(1e-7), health: None }],
        )
        .unwrap()
        .render();
        assert!(status.contains("lag,1e-7,null,null"), "status items use the same rule: {status}");
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn render_kv_napi_float_custom_decimals() {
        let item = JsKvItem {
            key: "score".into(),
            value: JsToonValue {
                float_val: Some(JsFloat::try_from(3.14159).expect("3.14159 is finite")),
                decimals_val: Some(JsDecimals::try_from(2.0).expect("2 is a valid decimals value")),
                ..value("float")
            },
        };
        let out = kv_document(vec![item]).unwrap();
        assert!(out.contains("3.14"), "expected 2 decimal places, got: {out}");
        assert!(!out.contains("3.141"), "must not have more than 2 decimal places, got: {out}");
    }

    fn status(health: &str) -> Vec<JsStatusItem> {
        vec![JsStatusItem { key: "k".into(), value: str_cell("v"), health: Some(health.into()) }]
    }

    #[test]
    fn render_status_health_forms() {
        for (health, tail) in [
            ("ok", "\n  k,v,ok,null"),
            ("degraded: high latency", "\n  k,v,degraded,high latency"),
            ("error: connection refused", "\n  k,v,error,connection refused"),
        ] {
            let out = build_status("my-tool".into(), "desc".into(), status(health)).unwrap().render();
            assert!(out.contains("tool:"), "got: {out}");
            assert!(out.ends_with(tail), "got: {out}");
        }
    }

    #[test]
    fn render_status_omitted_health_renders_null_and_prefix_strips_once() {
        let omitted = build_status(
            "t".into(),
            "d".into(),
            vec![JsStatusItem { key: "k".into(), value: str_cell("v"), health: None }],
        )
        .unwrap()
        .render();
        assert!(omitted.ends_with("\n  k,v,null,null"), "omitted health must render null, got: {omitted}");

        let nested_degraded =
            build_status("t".into(), "d".into(), status("degraded: degraded: slow")).unwrap().render();
        assert!(
            nested_degraded.ends_with("\n  k,v,degraded,\"degraded: slow\""),
            "degraded prefix must strip once, got: {nested_degraded}"
        );

        let nested_error = build_status("t".into(), "d".into(), status("error: error: boom")).unwrap().render();
        assert!(
            nested_error.ends_with("\n  k,v,error,\"error: boom\""),
            "error prefix must strip once, got: {nested_error}"
        );
    }

    #[test]
    fn render_status_napi_unknown_health_returns_error() {
        // Missing the colon and reason.
        let err = build_status("t".into(), "d".into(), status("degraded")).expect_err("unrecognized health");
        assert_eq!(
            err.reason,
            "unknown health value \"degraded\": expected \"ok\", \"degraded: <reason>\", or \"error: <reason>\""
        );
    }
}
