//! Acceptance and output-bound regressions for [`JsAgentResponse`].
//!
//! `michi-core::footprint` owns the general invariant (`actual <= bound` across arbitrary responses, checked by
//! property tests in `footprint::tests`). These tests verify the NAPI acceptance rule specifically:
//! - Every single call that passes its own per-call input caps fits a fresh builder and renders within its footprint
//!   and under V8's string limit, even for worst-case control characters.
//! - Hostile name-amplification tables (4 KiB field names or 4 KiB section names repeated across thousands of cut
//!   cells) are rejected by the render bound before rendering.
//! - Incremental tracking stays fast over 10,000 hint/recovery calls on top of a large table and agrees byte-for-byte
//!   with full recomputation.

use super::super::input::{self, MAX_FIELDS, MAX_HINTS, MAX_NAME_BYTES, MAX_ROWS, MAX_STEPS, MAX_STRING_BYTES};
use super::super::num::JsCount;
use super::super::outcome::{JsCompletedOp, JsFailedOp, JsPipelineStep, JsSkippedOp};
use super::super::toon::JsStatusItem;
use super::super::value::{cell_bytes, JsKvItem, JsToonValue};
use super::JsAgentResponse;
use super::JsCallToolResultOptions;

fn tag(t: &str) -> JsToonValue {
    JsToonValue { r#type: t.into(), ..JsToonValue::default() }
}

fn str_cell(s: String) -> JsToonValue {
    JsToonValue { str_val: Some(s), ..tag("str") }
}

fn count(n: u32) -> JsCount {
    JsCount::try_from(f64::from(n)).expect("valid count")
}

/// A string of `bytes` UTF-8 bytes repeating `unit`.
fn text(unit: char, bytes: usize) -> String {
    unit.to_string().repeat(bytes / unit.len_utf8())
}

/// A unique name of `bytes` UTF-8 bytes repeating `unit`, distinguished by `tag`.
fn name(unit: char, bytes: usize, tag: char) -> String {
    let mut s = text(unit, bytes.saturating_sub(1));
    s.push(tag);
    s
}

/// `rows` rows of `width` cells, each a 201-char string that triggers cell truncation.
fn cut_rows(unit: char, rows: usize, width: usize) -> Vec<Vec<JsToonValue>> {
    vec![vec![str_cell(unit.to_string().repeat(201)); width]; rows]
}

fn fresh() -> JsAgentResponse {
    JsAgentResponse::from_name(text('t', MAX_NAME_BYTES)).expect("a valid type name")
}

fn passes_the_call_checks(charged: usize) {
    assert!(charged <= input::MAX_INPUT_BYTES, "{charged} bytes: exceeds per-call cap");
    assert!(charged > input::MAX_INPUT_BYTES - 64 * 1024, "{charged} bytes: not near per-call cap");
}

fn assert_within_footprint_and_v8(r: &JsAgentResponse) {
    let fp = r.tracker.footprint();
    assert_eq!(fp, r.inner.footprint(), "tracker drifted from AgentResponse::footprint");
    assert!(fp.held_bytes <= input::MAX_HELD_BYTES);
    assert!(fp.max_string_bytes() <= input::MAX_RENDER_BYTES);

    let text_out = r.render_text();
    let json_out = r.render_json();
    let tool = r
        .to_call_tool_result(Some(JsCallToolResultOptions { structured_content: Some(true) }))
        .expect("builds CallToolResult");
    assert!(text_out.len() <= fp.text_bytes, "text {} > bound {}", text_out.len(), fp.text_bytes);
    assert!(json_out.len() <= fp.json_bytes, "json {} > bound {}", json_out.len(), fp.json_bytes);
    assert!(text_out.len() < input::V8_MAX_STRING_LEN);
    assert!(json_out.len() < input::V8_MAX_STRING_LEN);
    for c in &tool.content {
        assert!(c.text.len() < input::V8_MAX_STRING_LEN);
    }
    let tool_total = tool.content.iter().map(|c| c.text.len()).sum::<usize>()
        + tool.structured_content.as_ref().map_or(0, |v| v.to_string().len());
    assert!(tool_total <= fp.call_tool_result_bytes, "tool {} > bound {}", tool_total, fp.call_tool_result_bytes);
}

// --- Historical review-finding regressions ---

/// Regression: a 4 KiB control-character field name repeated across 60,000 cut rows used to pass the input cap and
/// fail to convert to a V8 string. The render bound rejects it up front before rendering.
#[test]
fn long_field_name_over_many_cut_rows_is_rejected_by_render_bound() {
    let mut r = JsAgentResponse::from_name("t".into()).expect("valid");
    let field = text('\u{1}', MAX_NAME_BYTES);
    let err = r.add_items(cut_rows('a', 60_000, 1), vec![field], None).expect_err("over render cap");
    assert!(err.reason.starts_with("response would render up to "), "{}", err.reason);
    assert!(err.reason.ends_with(&format!(", maximum {}", input::MAX_RENDER_BYTES)), "{}", err.reason);
}

/// Regression (previously open gap): a 4 KiB control-character section name repeated across thousands of cut cells in
/// a second cut section (so `truncated` gains the `section` column) is rejected by the render bound before rendering,
/// leaving the builder unchanged.
#[test]
fn long_section_name_over_many_cut_cells_beside_another_cut_section_is_rejected_by_render_bound() {
    let mut r = JsAgentResponse::from_name("first".into()).expect("valid");
    r.add_items(cut_rows('a', 1, 1), vec!["f".into()], None).expect("first cut section fits");
    let before = r.render_text();

    let steps: Vec<_> = (0..MAX_STEPS)
        .map(|_| JsPipelineStep { id: "a".repeat(201), name: "n".into(), status: "completed".into(), reason: None })
        .collect();
    let err = r
        .add_pipeline(text('\u{1}', MAX_NAME_BYTES), steps)
        .expect_err("10,000 cut rows x 4 KiB control section name exceeds render cap");
    assert!(err.reason.starts_with("response would render up to "), "{}", err.reason);
    assert_eq!(r.render_text(), before, "builder unchanged on rejection");
}

/// Regression: a full 10,000-cause error report under the per-call 16 MiB cap fits a fresh builder.
#[test]
fn a_full_error_report_fits_a_fresh_builder() {
    let mut r = JsAgentResponse::from_name("t".into()).expect("valid");
    let causes: Vec<String> = (0..MAX_HINTS).map(|_| text('a', 1_660)).collect();
    r.set_error("external_failure", text('a', 100), causes, None).expect("one call's worth of causes fits");
    assert_within_footprint_and_v8(&r);
}

/// Regression: exactly 16 MiB of pipeline step strings fits beside its section name on a fresh builder.
#[test]
fn a_full_16_mib_pipeline_fits_beside_its_section_name() {
    let steps: Vec<_> = (0..16)
        .map(|i| JsPipelineStep {
            id: format!("s{i:04}"),
            name: text('a', 1_048_564),
            status: "pending".into(),
            reason: None,
        })
        .collect();
    let strings: usize = steps.iter().map(|s| s.id.len() + s.name.len() + s.status.len()).sum();
    assert_eq!(strings, input::MAX_INPUT_BYTES);
    fresh().add_pipeline("step".into(), steps).expect("fits beside section name");
}

/// Regression: exactly 16 MiB of partialSuccess entry strings fits beside its section name on a fresh builder.
#[test]
fn a_full_16_mib_partial_success_fits_beside_its_section_name() {
    let failed: Vec<_> = (0..16u32)
        .map(|i| JsFailedOp {
            index: count(i),
            operation: format!("o{i:04}"),
            reason: text('a', 1_048_571),
            recovery: None,
        })
        .collect();
    let strings: usize = failed.iter().map(|f| f.operation.len() + f.reason.len()).sum();
    assert_eq!(strings, input::MAX_INPUT_BYTES);
    fresh()
        .add_partial_success("partial_success".into(), Vec::new(), failed, Vec::new())
        .expect("fits beside section name");
}

// --- Full per-call cap acceptance on a fresh builder ---

fn full_pipeline(unit: char) -> napi::Result<JsAgentResponse> {
    let steps: Vec<_> = (0..MAX_STEPS)
        .map(|i| JsPipelineStep {
            id: format!("s{i:04}"),
            name: text(unit, 1_660),
            status: "pending".into(),
            reason: None,
        })
        .collect();
    let strings: usize = steps.iter().map(|s| s.id.len() + s.name.len() + s.status.len()).sum();
    passes_the_call_checks(strings);
    let mut r = fresh();
    r.add_pipeline("step".into(), steps)?;
    Ok(r)
}

fn full_cut_pipeline(unit: char) -> napi::Result<JsAgentResponse> {
    let steps: Vec<_> = (0..MAX_STEPS)
        .map(|i| JsPipelineStep {
            id: format!("{}{i:05}", text(unit, 196)),
            name: text(unit, 1_467),
            status: "completed".into(),
            reason: None,
        })
        .collect();
    let section = name(unit, 100, 's');
    let strings: usize = steps.iter().map(|s| s.id.len() + s.name.len() + s.status.len()).sum();
    passes_the_call_checks(strings);
    let mut r = fresh();
    r.add_pipeline(section, steps)?;
    Ok(r)
}

fn full_partial_success(unit: char) -> napi::Result<JsAgentResponse> {
    let n = u32::try_from(MAX_STEPS).expect("fits");
    let cut = || text(unit, 201);
    let completed: Vec<_> = (0..n).map(|i| JsCompletedOp { index: count(i), operation: cut() }).collect();
    let failed: Vec<_> = (0..n)
        .map(|i| JsFailedOp {
            index: count(n + i),
            operation: cut(),
            reason: text(unit, 871),
            recovery: Some(super::super::hints::JsRecoveryHint { tool: "t".into(), reason: None }),
        })
        .collect();
    let skipped: Vec<_> =
        (0..n).map(|i| JsSkippedOp { index: count(2 * n + i), operation: cut(), reason: Some(cut()) }).collect();
    let section = name(unit, 100, 'p');
    let per_entry = 201 + (201 + 871 + 1) + (201 + 201);
    passes_the_call_checks(section.len() + MAX_STEPS * per_entry);
    let mut r = fresh();
    r.add_partial_success(section, completed, failed, skipped)?;
    Ok(r)
}

fn full_status(unit: char) -> napi::Result<JsAgentResponse> {
    let items: Vec<_> = (0..MAX_FIELDS)
        .map(|i| JsStatusItem {
            key: format!("{}{i:04}", text(unit, MAX_NAME_BYTES - 4)),
            value: str_cell(text(unit, 11_600)),
            health: None,
        })
        .collect();
    let strings: usize = items.iter().map(|i| i.key.len() + "str".len() + cell_bytes(&i.value)).sum();
    passes_the_call_checks(MAX_NAME_BYTES + MAX_STRING_BYTES + strings);
    let mut r = fresh();
    r.add_status(text(unit, MAX_NAME_BYTES), text(unit, MAX_STRING_BYTES), items)?;
    Ok(r)
}

fn full_kv(unit: char) -> napi::Result<JsAgentResponse> {
    let items: Vec<_> = (0..MAX_FIELDS)
        .map(|i| JsKvItem {
            key: format!("{}{i:04}", text(unit, MAX_NAME_BYTES - 4)),
            value: str_cell(text(unit, 12_670)),
        })
        .collect();
    passes_the_call_checks(items.iter().map(|i| i.key.len() + "str".len() + cell_bytes(&i.value)).sum());
    let mut r = fresh();
    r.add_kv_items(items, Some(count(2_000)))?;
    Ok(r)
}

fn full_items(unit: char) -> napi::Result<JsAgentResponse> {
    let mut rows = vec![vec![str_cell(text(unit, 164))]; MAX_ROWS];
    for row in rows.iter_mut().take(77_000) {
        row[0] = str_cell(text(unit, 165));
    }
    passes_the_call_checks(1 + rows.iter().flatten().map(|c| "str".len() + cell_bytes(c)).sum::<usize>());
    let mut r = fresh();
    r.add_items(rows, vec!["a".into()], Some(count(200_000)))?;
    Ok(r)
}

fn full_error(unit: char) -> napi::Result<JsAgentResponse> {
    let causes: Vec<String> = (0..MAX_HINTS).map(|_| text(unit, 1_572)).collect();
    let msg = text(unit, MAX_STRING_BYTES);
    passes_the_call_checks("external_failure".len() + msg.len() + causes.iter().map(String::len).sum::<usize>());
    let mut r = fresh();
    r.set_error("external_failure", msg, causes, None)?;
    Ok(r)
}

fn million_cells() -> napi::Result<JsAgentResponse> {
    let fields: Vec<String> = (0..MAX_FIELDS).map(|i| format!("f{i}")).collect();
    let rows = vec![vec![tag("null"); MAX_FIELDS]; input::MAX_CELLS / MAX_FIELDS];
    let mut r = fresh();
    r.add_items(rows, fields, None)?;
    Ok(r)
}

fn check_full_call(r: JsAgentResponse) {
    assert_within_footprint_and_v8(&r);
}

macro_rules! full_call_test {
    ($($name:ident: $build:expr),* $(,)?) => {$(
        #[test]
        fn $name() {
            check_full_call($build.expect("one call at its caps fits a fresh builder"));
        }
    )*};
}

full_call_test! {
    a_full_pipeline_fits_a_fresh_builder: full_pipeline('a'),
    a_full_cut_pipeline_fits_a_fresh_builder: full_cut_pipeline('a'),
    a_full_partial_success_fits_a_fresh_builder: full_partial_success('a'),
    a_full_status_fits_a_fresh_builder: full_status('a'),
    a_full_kv_fits_a_fresh_builder: full_kv('a'),
    a_full_items_fits_a_fresh_builder: full_items('a'),
    a_full_error_fits_a_fresh_builder: full_error('a'),
    a_million_cells_fit_a_fresh_builder: million_cells(),
    a_full_control_pipeline_stays_within_the_bound: full_pipeline('\u{1}'),
    a_full_control_cut_pipeline_stays_within_the_bound: full_cut_pipeline('\u{1}'),
    a_full_control_partial_success_stays_within_the_bound: full_partial_success('\u{1}'),
    a_full_control_status_stays_within_the_bound: full_status('\u{1}'),
    a_full_control_kv_stays_within_the_bound: full_kv('\u{1}'),
    a_full_control_items_stays_within_the_bound: full_items('\u{1}'),
    a_full_control_error_stays_within_the_bound: full_error('\u{1}'),
}

/// Incremental tracking keeps 10,000 hint and recovery calls on top of a 100,000-row table linear (not O(N*H)),
/// and matches full recomputation at the end.
#[test]
fn ten_thousand_hints_on_a_large_table_stay_linear_and_exact() {
    let mut r = JsAgentResponse::from_name("rows".into()).expect("valid");
    r.add_items(vec![vec![tag("null")]; MAX_ROWS], vec!["a".into()], None).expect("fits");
    for i in 0..MAX_HINTS {
        r.add_hint(format!("hint {i}")).expect("hint fits");
    }
    for i in 0..MAX_HINTS {
        r.add_recovery_hint(format!("tool_{i}"), Some("why".into())).expect("recovery fits");
    }
    assert_eq!(r.tracker.footprint(), r.inner.footprint());
}
