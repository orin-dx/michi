//! Memory footprint and per-surface render upper bounds for [`crate::AgentResponse`] and [`crate::toon::ToonOptions`].
//!
//! Owned by `michi-core` alongside the writers so callers (notably the NAPI boundary) enforce memory and output limits
//! from one model instead of maintaining a parallel guess of what each writer emits.

use std::mem::size_of;

use crate::budget::BudgetSummary;
use crate::error::DomainError;
use crate::hints::Hint;
use crate::kv::{KvItem, KvValue};
use crate::provenance::{ProvenanceBlock, ProvenanceEntry};
use crate::recovery::RecoveryHint;
use crate::response::AgentResponse;
use crate::section::{Section, SectionBody};
use crate::toon::{ListRef, ToonDocument, ToonOptions, Value, MAX_TRUNCATION_HINT_CHARS};

/// Maximum bytes [`crate::toon::push_f64`] can write (covers `-0.000001` with 17 sig figs and `-1.7976931348623157e+308`).
const MAX_PUSH_F64_BYTES: usize = 28;
/// Maximum bytes a formatted `Duration` (`{:.1}s`) can write as a TOON value (including optional quotes).
const MAX_DURATION_TEXT_BYTES: usize = 26;
/// Maximum bytes a formatted `Duration` (`"{:.1}s"`) can write as a JSON string.
const MAX_DURATION_JSON_BYTES: usize = 28;
/// UTF-8 byte length of the horizontal ellipsis `…` appended to cut cells.
const ELLIPSIS_BYTES: usize = '\u{2026}'.len_utf8();

/// Memory held and conservative per-surface rendered byte upper bounds for an [`AgentResponse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Footprint {
    /// Approximate heap and collection memory held by the response, in bytes.
    pub(crate) held_bytes: usize,
    /// Upper bound on `render(OutputFormat::Text).len()` (also bounds `render_hints_only()` and
    /// `render_for(Audience::Assistant)`).
    pub(crate) text_bytes: usize,
    /// Upper bound on `render(OutputFormat::Json).len()` (and `to_call_tool_result().structured_content`).
    pub(crate) json_bytes: usize,
    /// Upper bound on `render_for(Audience::User).len()`.
    pub(crate) user_bytes: usize,
    /// Upper bound on the combined rendered bytes of `to_call_tool_result()` (all content blocks plus
    /// `structured_content`).
    pub(crate) call_tool_result_bytes: usize,
}

impl Footprint {
    /// Largest single string any render method on `AgentResponse` can produce.
    #[allow(dead_code)]
    pub(crate) const fn max_string_bytes(&self) -> usize {
        let mut m = self.text_bytes;
        if self.json_bytes > m {
            m = self.json_bytes;
        }
        if self.user_bytes > m {
            m = self.user_bytes;
        }
        m
    }
}

/// Byte cost of one UTF-8 string across TOON text, JSON, and TOON-inside-JSON `"body"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct StrCost {
    /// Raw UTF-8 byte length.
    raw: usize,
    /// Exact byte length of `json::push_str(s)` and upper bound (within +2) of `toon::escape_value(s)` / `escape_key(s)`.
    escaped: usize,
    /// Upper bound on `json::push_str` of a TOON-escaped string (without the outer JSON quotes of `"body"`), and
    /// symmetrically on `toon::escape_value` of a JSON-escaped string (without the outer TOON quotes).
    double_escaped: usize,
}

impl StrCost {
    /// Compute all three byte lengths in one linear byte pass.
    fn of(s: &str) -> Self {
        let mut escaped = s.len().saturating_add(2);
        let mut double_escaped = s.len().saturating_add(4);
        for &b in s.as_bytes() {
            match b {
                b'"' | b'\\' => {
                    escaped = escaped.saturating_add(1);
                    double_escaped = double_escaped.saturating_add(3);
                }
                b'\n' | b'\r' | b'\t' => {
                    escaped = escaped.saturating_add(1);
                    double_escaped = double_escaped.saturating_add(2);
                }
                0..0x20 => {
                    escaped = escaped.saturating_add(5);
                    double_escaped = double_escaped.saturating_add(6);
                }
                _ => {}
            }
        }
        Self { raw: s.len(), escaped, double_escaped }
    }

    /// Component-wise maximum, used to dominate the worst key that could trigger a root-key collision.
    const fn max(self, other: Self) -> Self {
        Self {
            raw: if self.raw >= other.raw { self.raw } else { other.raw },
            escaped: if self.escaped >= other.escaped { self.escaped } else { other.escaped },
            double_escaped: if self.double_escaped >= other.double_escaped {
                self.double_escaped
            } else {
                other.double_escaped
            },
        }
    }
}

/// Exact decimal digit count of `n` (1..=20).
const fn u64_digits(mut n: u64) -> usize {
    let mut d = 1;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

/// Exact decimal digit count of `n`.
const fn usize_digits(n: usize) -> usize {
    u64_digits(n as u64)
}

/// Exact character length of `n` in decimal (including `-` for negatives, 1..=20).
const fn i64_digits(n: i64) -> usize {
    if n < 0 {
        1 + u64_digits(n.unsigned_abs())
    } else {
        u64_digits(n.cast_unsigned())
    }
}

/// Upper bound on bytes `json::push_kv_value` writes for `KvValue::Float(f, decimals)`.
fn json_kv_float_bound(f: f64, decimals: u8) -> usize {
    if !f.is_finite() {
        4 // "null"
    } else if decimals == KvValue::FULL_PRECISION {
        MAX_PUSH_F64_BYTES
    } else {
        let abs = f.abs();
        let int_digits = if abs < 1.0 {
            1
        } else if abs < 1e20 {
            21
        } else {
            310
        };
        // optional '-' + int_digits + optional '.' + decimals
        2usize.saturating_add(int_digits).saturating_add(usize::from(decimals))
    }
}

/// Byte bounds for one [`KvValue`] across TOON text, JSON `"body"`, and raw JSON.
fn kv_value_bounds(v: &KvValue) -> (usize, usize, usize, usize) {
    // Returns (held_extra, text, json_body, json_raw).
    match v {
        KvValue::Text(s) => {
            let c = StrCost::of(s);
            (s.len(), c.escaped, c.double_escaped, c.escaped)
        }
        KvValue::Int(n) => {
            let d = i64_digits(*n);
            (0, d, d, d)
        }
        KvValue::Float(f, decimals) => {
            let json = json_kv_float_bound(*f, *decimals);
            (0, MAX_PUSH_F64_BYTES, MAX_PUSH_F64_BYTES, json)
        }
        KvValue::Bool(b) => {
            let d = if *b { 4 } else { 5 };
            (0, d, d, d)
        }
        KvValue::Duration(_) => (0, MAX_DURATION_TEXT_BYTES, MAX_DURATION_TEXT_BYTES + 2, MAX_DURATION_JSON_BYTES),
        KvValue::Missing => (0, 4, 4, 4),
    }
}

/// Byte bounds for one [`KvValue`] inside a `recovery[].params` JSON object (both in TOON text and in JSON).
fn recovery_param_value_bounds(v: &KvValue) -> (usize, usize, usize) {
    // Returns (held_extra, in_toon_params, in_json_params).
    match v {
        KvValue::Text(s) => {
            let c = StrCost::of(s);
            (s.len(), c.double_escaped, c.escaped)
        }
        KvValue::Int(n) => {
            let d = i64_digits(*n);
            (0, d, d)
        }
        KvValue::Float(f, decimals) => {
            let d = json_kv_float_bound(*f, *decimals);
            (0, d, d)
        }
        KvValue::Bool(b) => {
            let d = if *b { 4 } else { 5 };
            (0, d, d)
        }
        // JSON writes `"1.5s"`; TOON escapes the two inner quotes as `\"`.
        KvValue::Duration(_) => (0, MAX_DURATION_JSON_BYTES + 2, MAX_DURATION_JSON_BYTES),
        KvValue::Missing => (0, 4, 4),
    }
}

/// If `s` exceeds `max_cell_len` chars, returns `(kept_byte_end, removed_chars)`.
fn cut_info(s: &str, max_cell_len: usize) -> Option<(usize, usize)> {
    if s.len() <= max_cell_len {
        return None;
    }
    let total = s.chars().count();
    if total <= max_cell_len {
        return None;
    }
    let keep = max_cell_len.saturating_sub(1);
    let end = s.char_indices().nth(keep).map_or(s.len(), |(i, _)| i);
    Some((end, total - keep))
}

/// Tracked stats for one [`RecoveryHint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct RecoveryStats {
    held: usize,
    /// Row bytes in `recovery[N]{tool,params,reason}:` (`\n  tool,params,reason`).
    text_row: usize,
    /// Object bytes in JSON `"recovery":[...]` (without comma separator).
    json_item: usize,
}

impl RecoveryStats {
    fn of(r: &RecoveryHint) -> Self {
        let tool = StrCost::of(&r.tool);
        let reason = r.reason.as_deref().map(StrCost::of);
        let mut held = size_of::<RecoveryHint>()
            .saturating_add(r.tool.len())
            .saturating_add(r.reason.as_ref().map_or(0, String::len))
            .saturating_add(r.params.len().saturating_mul(size_of::<(String, KvValue)>()));

        // `params` as compact JSON: `{` + pairs + `}`, then wrapped in TOON quotes (`"..."`).
        let mut params_toon = 4usize; // `"{}"`
        let mut params_json = 2usize; // `{}`
        for (i, (k, v)) in r.params.iter().enumerate() {
            let kc = StrCost::of(k);
            let (v_held, v_toon, v_json) = recovery_param_value_bounds(v);
            held = held.saturating_add(k.len()).saturating_add(v_held);
            let sep = usize::from(i > 0);
            params_toon = params_toon
                .saturating_add(sep)
                .saturating_add(kc.double_escaped)
                .saturating_add(1)
                .saturating_add(v_toon);
            params_json =
                params_json.saturating_add(sep).saturating_add(kc.escaped).saturating_add(1).saturating_add(v_json);
        }

        // `\n  ` (3) + tool + `,` (1) + params + `,` (1) + reason (or `null` = 4)
        let text_row = 5usize
            .saturating_add(tool.escaped)
            .saturating_add(params_toon)
            .saturating_add(reason.map_or(4, |c| c.escaped));

        // `{"tool":` (8) + tool + `,"params":` (10) + params_json + optional `,"reason":` (10) + reason + `}` (1)
        let json_item = 19usize
            .saturating_add(tool.escaped)
            .saturating_add(params_json)
            .saturating_add(reason.map_or(0, |c| 10usize.saturating_add(c.escaped)));

        Self { held, text_row, json_item }
    }
}

/// Tracked stats for a [`DomainError`] attached via `AgentResponse::error`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ErrorStats {
    held: usize,
    /// `error: <code>\nmessage: <msg>\nexit_code: 1` (without `causes` line).
    base_text: usize,
    base_json_body: usize,
    /// `{"code":"...","message":"...","causes":[` ... `],"retryable":false}` (without causes entries).
    base_json_obj: usize,
    /// Caller's own causes count and their summed escaped lengths (without commas).
    causes_count: usize,
    causes_text: usize,
    causes_json_body: usize,
    causes_json: usize,
    /// Error's own hints (which lead the response's `help[]` and JSON `"hints"`).
    hints_count: usize,
    hints_escaped: usize,
    /// Error's own recovery hint, if any (leads `recovery[]` and JSON `"recovery"`).
    recovery: Option<RecoveryStats>,
}

impl ErrorStats {
    fn of(e: &DomainError) -> Self {
        let code_len = e.code().label().len();
        let msg = StrCost::of(e.message());

        let mut held = size_of::<DomainError>()
            .saturating_add(e.message().len())
            .saturating_add(e.causes().len().saturating_mul(size_of::<String>()))
            .saturating_add(e.hints().len().saturating_mul(size_of::<Hint>()));

        // `error: ` (7) + code + `\nmessage: ` (10 / 11) + msg + `\nexit_code: 1` (13 / 14)
        let base_text = 30usize.saturating_add(code_len).saturating_add(msg.escaped);
        let base_json_body = 32usize.saturating_add(code_len).saturating_add(msg.double_escaped);
        // `{"code":"` (9) + code + `","message":` (12) + msg + `,"causes":[],"retryable":false}` (31)
        let base_json_obj = 52usize.saturating_add(code_len).saturating_add(msg.escaped);

        let mut causes_text = 0usize;
        let mut causes_json_body = 0usize;
        let mut causes_json = 0usize;
        for c in e.causes() {
            held = held.saturating_add(c.len());
            let cc = StrCost::of(c);
            causes_text = causes_text.saturating_add(cc.escaped);
            causes_json_body = causes_json_body.saturating_add(cc.double_escaped);
            causes_json = causes_json.saturating_add(cc.escaped);
        }

        let mut hints_escaped = 0usize;
        for h in e.hints() {
            held = held.saturating_add(h.as_str().len());
            hints_escaped = hints_escaped.saturating_add(StrCost::of(h.as_str()).escaped);
        }

        let recovery = e.get_recovery().map(RecoveryStats::of);
        if let Some(rec) = recovery {
            held = held.saturating_add(rec.held);
        }

        Self {
            held,
            base_text,
            base_json_body,
            base_json_obj,
            causes_count: e.causes().len(),
            causes_text,
            causes_json_body,
            causes_json,
            hints_count: e.hints().len(),
            hints_escaped,
            recovery,
        }
    }
}

/// Tracked stats for a [`BudgetSummary`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct BudgetStats {
    held: usize,
    /// `budget:` + number lines + `truncated: false` (without the optional `sections[...]` roll-up).
    base_text: usize,
    base_json_body: usize,
    json_obj: usize,
}

impl BudgetStats {
    fn of(b: &BudgetSummary) -> Self {
        let fields: [(&str, Option<u64>); 5] = [
            ("tokensUsed", b.tokens_used),
            ("bytesUsed", b.bytes_used),
            ("maxTokens", b.max_tokens),
            ("maxBytes", b.max_bytes),
            ("maxItems", b.max_items),
        ];
        // `budget:` (7) + `\n  truncated: false` (19 / 20)
        let mut base_text = 26usize;
        let mut base_json_body = 27usize;
        // `{"truncated":false}` (19)
        let mut json_obj = 19usize;
        for (key, value) in fields {
            if let Some(n) = value {
                let d = u64_digits(n);
                // `\n  {key}: {n}` -> 5 + key + d (text), 6 + key + d (json_body)
                base_text = base_text.saturating_add(5 + key.len() + d);
                base_json_body = base_json_body.saturating_add(6 + key.len() + d);
                // `"{key}":{n},` -> 4 + key + d
                json_obj = json_obj.saturating_add(4 + key.len() + d);
            }
        }
        Self { held: size_of::<BudgetSummary>(), base_text, base_json_body, json_obj }
    }
}

/// Tracked stats for a [`ProvenanceBlock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct ProvenanceStats {
    held: usize,
    text: usize,
    json_body: usize,
    json_obj: usize,
    max_label: StrCost,
}

impl ProvenanceStats {
    fn of(p: &ProvenanceBlock) -> Self {
        let mut held = size_of::<ProvenanceBlock>()
            .saturating_add(p.entries.len().saturating_mul(size_of::<ProvenanceEntry>()))
            .saturating_add(p.fingerprint.as_ref().map_or(0, String::len));
        let mut text = "provenance:".len();
        let mut json_body = "provenance:".len();
        let mut json_obj = "{\"entries\":[]}".len();
        let mut max_label = StrCost::of("fingerprint");

        for (i, e) in p.entries.iter().enumerate() {
            held = held.saturating_add(e.label.len()).saturating_add(e.value.len());
            let lc = StrCost::of(&e.label);
            let vc = StrCost::of(&e.value);
            max_label = max_label.max(lc);
            // `\n  ` (3 / 4) + label + `: ` (2) + value
            text = text.saturating_add(5).saturating_add(lc.escaped).saturating_add(vc.escaped);
            json_body = json_body.saturating_add(6).saturating_add(lc.double_escaped).saturating_add(vc.double_escaped);
            // `{"label":` (9) + label + `,"value":` (9) + value + `}` (1) + comma
            json_obj =
                json_obj.saturating_add(19 + usize::from(i > 0)).saturating_add(lc.escaped).saturating_add(vc.escaped);
        }

        if let Some(fp) = &p.fingerprint {
            let fc = StrCost::of(fp);
            // `\n  fingerprint: ` (16 / 17) + fp
            text = text.saturating_add(16).saturating_add(fc.escaped);
            json_body = json_body.saturating_add(17).saturating_add(fc.double_escaped);
            // `,"fingerprint":` (15) + fp
            json_obj = json_obj.saturating_add(15).saturating_add(fc.escaped);
        }

        Self { held, text, json_body, json_obj, max_label }
    }
}

/// Tracked stats for a section's TOON list (reused by both `SectionBody::Toon` and standalone `renderToon`).
struct ToonScan {
    held_extra: usize,
    text: usize,
    json_body: usize,
    /// Inner JSON for `fields` + `rows` (everything inside `"fields":[...],"rows":[...]`).
    json_fields_and_rows: usize,
    cut_count: usize,
    /// Sum of cut rows in single-section form (`\n  row,field,removed`).
    cut_rows_text: usize,
    cut_rows_json_body: usize,
    /// Additional bytes per cut row when two or more sections cut (`section,`).
    cut_section_text: usize,
    cut_section_json_body: usize,
    /// Validation failure cause cost if `ToonDocument::validate_list` (without truncation hint) fails.
    failure_cause: Option<StrCost>,
}

fn scan_toon(name: &str, name_cost: StrCost, fields: &[String], rows: &[Vec<Value>], max_cell_len: usize) -> ToonScan {
    let mut held_extra = fields
        .len()
        .saturating_mul(size_of::<String>())
        .saturating_add(rows.len().saturating_mul(size_of::<Vec<Value>>()));

    let mut field_costs = Vec::with_capacity(fields.len());
    let mut fields_text = 0usize;
    let mut fields_json_body = 0usize;
    let mut fields_json_raw = 0usize;
    for (i, f) in fields.iter().enumerate() {
        held_extra = held_extra.saturating_add(f.len());
        let c = StrCost::of(f);
        let sep = usize::from(i > 0);
        fields_text = fields_text.saturating_add(sep).saturating_add(c.escaped);
        fields_json_body = fields_json_body.saturating_add(sep).saturating_add(c.double_escaped);
        fields_json_raw = fields_json_raw.saturating_add(sep).saturating_add(c.escaped);
        field_costs.push(c);
    }

    let list_ref = ListRef { type_name: name, fields, rows, max_cell_len, truncation_hint: None };
    let failure_cause =
        ToonDocument::validate_list(list_ref).err().map(|e| StrCost::of(&format!("toon_validation_failed: {e}")));

    // Always scan rows for `held_extra` and JSON `"sections"`, because JSON `"sections"` renders even on validation error.
    let mut json_rows = 0usize;
    let mut text = 0usize;
    let mut json_body = 0usize;
    let mut cut_count = 0usize;
    let mut cut_rows_text = 0usize;
    let mut cut_rows_json_body = 0usize;

    let valid = failure_cause.is_none();
    if valid {
        if rows.is_empty() {
            // `name: []`
            text = name_cost.escaped.saturating_add(4);
            json_body = name_cost.double_escaped.saturating_add(4);
        } else if fields.is_empty() {
            // `name[N]:` + N * `\n  -` (4 text, 5 json_body)
            let d = usize_digits(rows.len());
            text = name_cost.escaped.saturating_add(3 + d).saturating_add(rows.len().saturating_mul(4));
            json_body = name_cost.double_escaped.saturating_add(3 + d).saturating_add(rows.len().saturating_mul(5));
        } else {
            // `name[N]{f1,f2}:` -> 5 punctuation bytes (`[`, `]`, `{`, `}`, `:`) + row count digits
            let d = usize_digits(rows.len());
            text = name_cost.escaped.saturating_add(5 + d).saturating_add(fields_text);
            json_body = name_cost.double_escaped.saturating_add(5 + d).saturating_add(fields_json_body);
        }
    }

    for (r, row) in rows.iter().enumerate() {
        held_extra = held_extra.saturating_add(row.len().saturating_mul(size_of::<Value>()));
        // `[` + cells + `]` + optional comma between rows
        json_rows = json_rows.saturating_add(2 + usize::from(r > 0));

        let write_tabular_row = valid && !fields.is_empty();
        if write_tabular_row {
            // `\n  ` (3 text, 4 json_body)
            text = text.saturating_add(3);
            json_body = json_body.saturating_add(4);
        }

        for (c, cell) in row.iter().enumerate() {
            let sep = usize::from(c > 0);
            json_rows = json_rows.saturating_add(sep);
            if write_tabular_row {
                text = text.saturating_add(sep);
                json_body = json_body.saturating_add(sep);
            }

            match cell {
                Value::Str(s) => {
                    if s.is_heap_allocated() {
                        held_extra = held_extra.saturating_add(s.len());
                    }
                    let full_cost = StrCost::of(s);
                    json_rows = json_rows.saturating_add(full_cost.escaped);

                    if write_tabular_row {
                        if let Some((kept_end, removed)) = cut_info(s, max_cell_len) {
                            let kept_cost = StrCost::of(&s[..kept_end]);
                            let ellipsis = if max_cell_len > 0 { ELLIPSIS_BYTES } else { 0 };
                            text = text.saturating_add(kept_cost.escaped).saturating_add(ellipsis);
                            json_body = json_body.saturating_add(kept_cost.double_escaped).saturating_add(ellipsis);

                            let fc = field_costs.get(c).copied().unwrap_or_default();
                            let row_d = usize_digits(r);
                            let rem_d = usize_digits(removed);
                            // `\n  ` (3 / 4) + row + `,` + field + `,` + removed
                            cut_count = cut_count.saturating_add(1);
                            cut_rows_text = cut_rows_text.saturating_add(5 + row_d + rem_d).saturating_add(fc.escaped);
                            cut_rows_json_body =
                                cut_rows_json_body.saturating_add(6 + row_d + rem_d).saturating_add(fc.double_escaped);
                        } else {
                            text = text.saturating_add(full_cost.escaped);
                            json_body = json_body.saturating_add(full_cost.double_escaped);
                        }
                    }
                }
                Value::Int(n) => {
                    let d = i64_digits(*n);
                    json_rows = json_rows.saturating_add(d);
                    if write_tabular_row {
                        text = text.saturating_add(d);
                        json_body = json_body.saturating_add(d);
                    }
                }
                Value::UInt(n) => {
                    let d = u64_digits(*n);
                    json_rows = json_rows.saturating_add(d);
                    if write_tabular_row {
                        text = text.saturating_add(d);
                        json_body = json_body.saturating_add(d);
                    }
                }
                Value::Float(_) => {
                    json_rows = json_rows.saturating_add(MAX_PUSH_F64_BYTES);
                    if write_tabular_row {
                        text = text.saturating_add(MAX_PUSH_F64_BYTES);
                        json_body = json_body.saturating_add(MAX_PUSH_F64_BYTES);
                    }
                }
                Value::Bool(b) => {
                    let d = if *b { 4 } else { 5 };
                    json_rows = json_rows.saturating_add(d);
                    if write_tabular_row {
                        text = text.saturating_add(d);
                        json_body = json_body.saturating_add(d);
                    }
                }
                Value::Null => {
                    json_rows = json_rows.saturating_add(4);
                    if write_tabular_row {
                        text = text.saturating_add(4);
                        json_body = json_body.saturating_add(4);
                    }
                }
            }
        }
    }

    let cut_section_text = cut_count.saturating_mul(name_cost.escaped.saturating_add(1));
    let cut_section_json_body = cut_count.saturating_mul(name_cost.double_escaped.saturating_add(1));

    // `,"kind":"toon","fields":[` (25) + fields + `],"rows":[` (10) + rows + `]` (1)
    let json_fields_and_rows = 36usize.saturating_add(fields_json_raw).saturating_add(json_rows);

    ToonScan {
        held_extra,
        text,
        json_body,
        json_fields_and_rows,
        cut_count,
        cut_rows_text,
        cut_rows_json_body,
        cut_section_text,
        cut_section_json_body,
        failure_cause,
    }
}

/// Incremental tracker for an [`AgentResponse`]'s [`Footprint`].
///
/// Cheap to copy (`Copy`, no heap allocations) so a caller can speculatively apply an addition, check the resulting
/// [`Footprint`] against its caps, and commit only when accepted. Produces the exact same [`Footprint`] as
/// [`AgentResponse::footprint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FootprintTracker {
    type_name: StrCost,
    type_name_is_reserved: bool,
    max_cell_len: usize,

    // Sections
    sections_count: usize,
    valid_toon_sections: usize,
    sections_held: usize,
    sections_text_body: usize,
    sections_json_body: usize,
    sections_json_raw: usize,

    // Cut cells across valid TOON sections
    cut_sections_count: usize,
    total_cut_cells: usize,
    cut_rows_text: usize,
    cut_rows_json_body: usize,
    cut_section_names_text: usize,
    cut_section_names_json_body: usize,

    // `totalCount` across valid sections with `reported_total().is_some()`
    total_count_sections: usize,
    total_count_single_digits: usize,
    total_count_table_text: usize,
    total_count_table_json_body: usize,

    // Budget roll-up rows across all sections (used only when `budget.is_some()` and `sections_count >= 2`)
    budget_rollup_text: usize,
    budget_rollup_json_body: usize,

    // Section-level validation failures (without truncation-hint-too-long)
    failure_count: usize,
    failure_causes_text: usize,
    failure_causes_json_body: usize,
    failure_causes_json: usize,

    // Dominant root key / provenance label for worst-case root collision message
    max_root_key: StrCost,

    // Response-level hints and recovery (caller/part only; error's own are in `error`)
    hints_count: usize,
    hints_held: usize,
    hints_escaped: usize,

    recovery_count: usize,
    recovery_held: usize,
    recovery_text_rows: usize,
    recovery_json_items: usize,

    // Optional single-slot components
    error: Option<ErrorStats>,
    budget: Option<BudgetStats>,
    provenance: Option<ProvenanceStats>,
    human_len: Option<usize>,
    truncation_hint: Option<StrCost>,
    truncation_hint_too_long: bool,
}

impl FootprintTracker {
    /// Tracker for a fresh `AgentResponse::new(type_name)` with `max_cell_len`.
    pub(crate) fn new(type_name: &str, max_cell_len: usize) -> Self {
        let tc = StrCost::of(type_name);
        Self {
            type_name: tc,
            type_name_is_reserved: crate::toon::is_reserved_root_key(type_name),
            max_cell_len,
            sections_count: 0,
            valid_toon_sections: 0,
            sections_held: 0,
            sections_text_body: 0,
            sections_json_body: 0,
            sections_json_raw: 0,
            cut_sections_count: 0,
            total_cut_cells: 0,
            cut_rows_text: 0,
            cut_rows_json_body: 0,
            cut_section_names_text: 0,
            cut_section_names_json_body: 0,
            total_count_sections: 0,
            total_count_single_digits: 0,
            total_count_table_text: 0,
            total_count_table_json_body: 0,
            budget_rollup_text: 0,
            budget_rollup_json_body: 0,
            failure_count: 0,
            failure_causes_text: 0,
            failure_causes_json_body: 0,
            failure_causes_json: 0,
            max_root_key: tc,
            hints_count: 0,
            hints_held: 0,
            hints_escaped: 0,
            recovery_count: 0,
            recovery_held: 0,
            recovery_text_rows: 0,
            recovery_json_items: 0,
            error: None,
            budget: None,
            provenance: None,
            human_len: None,
            truncation_hint: None,
            truncation_hint_too_long: false,
        }
    }

    /// Build a tracker reflecting an existing [`AgentResponse`].
    pub(crate) fn from_response(r: &AgentResponse) -> Self {
        let mut t = Self::new(r.name_str(), r.max_cell_len_value());
        for s in r.sections_slice() {
            t.add_section(s);
        }
        for h in r.hints_iter() {
            t.add_hint(h);
        }
        for rec in r.recovery_slice() {
            t.add_recovery(rec);
        }
        if let Some(e) = r.error_ref() {
            t.set_error(e);
        }
        if let Some(b) = r.budget_ref() {
            t.set_budget(b);
        }
        if let Some(p) = r.provenance_ref() {
            t.set_provenance(p);
        }
        if let Some(h) = r.human_content_str() {
            t.set_human_content(h);
        }
        if let Some(th) = r.truncation_hint_str() {
            t.set_truncation_hint(th);
        }
        t
    }

    /// Record an appended [`Section`].
    pub(crate) fn add_section(&mut self, section: &Section) {
        let name = section.name();
        let name_cost = StrCost::of(name);
        let mut held = size_of::<Section>().saturating_add(name.len());
        let mut section_text = 0usize;
        let mut section_json_body = 0usize;
        let mut failure_cause: Option<StrCost> = None;

        // `{"name":` (8) + name + body + `,"returnedCount":` (17) + digits + optional `,"totalCount":` + `,"truncated":false}` (19)
        let reported_total = section.reported_total();
        let count_digits = usize_digits(section.count());
        let total_json_extra = reported_total.map_or(0, |n| 14 + usize_digits(n));
        let mut json_raw = 44usize
            .saturating_add(usize::from(self.sections_count > 0))
            .saturating_add(name_cost.escaped)
            .saturating_add(count_digits)
            .saturating_add(total_json_extra);

        match section.body() {
            SectionBody::Toon { fields, rows } => {
                self.max_root_key = self.max_root_key.max(name_cost);
                let scan = scan_toon(name, name_cost, fields, rows, self.max_cell_len);
                held = held.saturating_add(scan.held_extra);
                json_raw = json_raw.saturating_add(scan.json_fields_and_rows);
                if let Some(fc) = scan.failure_cause {
                    failure_cause = Some(fc);
                } else {
                    self.valid_toon_sections = self.valid_toon_sections.saturating_add(1);
                    section_text = scan.text;
                    section_json_body = scan.json_body;
                    if scan.cut_count > 0 {
                        self.cut_sections_count = self.cut_sections_count.saturating_add(1);
                        self.total_cut_cells = self.total_cut_cells.saturating_add(scan.cut_count);
                        self.cut_rows_text = self.cut_rows_text.saturating_add(scan.cut_rows_text);
                        self.cut_rows_json_body = self.cut_rows_json_body.saturating_add(scan.cut_rows_json_body);
                        self.cut_section_names_text = self.cut_section_names_text.saturating_add(scan.cut_section_text);
                        self.cut_section_names_json_body =
                            self.cut_section_names_json_body.saturating_add(scan.cut_section_json_body);
                    }
                }
            }
            SectionBody::Kv(items) => {
                held = held.saturating_add(items.len().saturating_mul(size_of::<KvItem>()));
                // `,"kind":"kv","items":[` (22) + items + `]` (1)
                let mut kv_json = 23usize;
                let kv_err = if items.is_empty() {
                    None
                } else {
                    crate::kv::validate_keys(items).err().map(|e| StrCost::of(&format!("kv_validation_failed: {e}")))
                };
                for (i, item) in items.iter().enumerate() {
                    let kc = StrCost::of(&item.key);
                    self.max_root_key = self.max_root_key.max(kc);
                    let (v_held, v_text, v_jb, v_json) = kv_value_bounds(&item.value);
                    held = held.saturating_add(item.key.len()).saturating_add(v_held);
                    // `{"key":` (7) + key + `,"value":` (9) + value + `}` (1) + comma
                    kv_json = kv_json
                        .saturating_add(17 + usize::from(i > 0))
                        .saturating_add(kc.escaped)
                        .saturating_add(v_json);
                    if kv_err.is_none() {
                        let sep_t = usize::from(i > 0);
                        let sep_jb = usize::from(i > 0) * 2;
                        // `key: value`
                        section_text = section_text
                            .saturating_add(sep_t)
                            .saturating_add(kc.escaped)
                            .saturating_add(2)
                            .saturating_add(v_text);
                        section_json_body = section_json_body
                            .saturating_add(sep_jb)
                            .saturating_add(kc.double_escaped)
                            .saturating_add(2)
                            .saturating_add(v_jb);
                    }
                }
                json_raw = json_raw.saturating_add(kv_json);
                failure_cause = kv_err;
            }
            SectionBody::Text { text, .. } => {
                self.max_root_key = self.max_root_key.max(name_cost);
                let tc = StrCost::of(text);
                held = held.saturating_add(text.len());
                // `name: value`
                section_text = name_cost.escaped.saturating_add(2).saturating_add(tc.escaped);
                section_json_body = name_cost.double_escaped.saturating_add(2).saturating_add(tc.double_escaped);
                // `,"kind":"text","text":` (22) + text
                json_raw = json_raw.saturating_add(22).saturating_add(tc.escaped);
            }
        }

        self.sections_count = self.sections_count.saturating_add(1);
        self.sections_held = self.sections_held.saturating_add(held);
        self.sections_json_raw = self.sections_json_raw.saturating_add(json_raw);

        // Budget roll-up row: `\n  ` (3 / 4) + name + `,` + count + `,` + total_or_null + `,false` (6)
        let total_or_null = reported_total.map_or(4, usize_digits);
        self.budget_rollup_text =
            self.budget_rollup_text.saturating_add(11 + count_digits + total_or_null).saturating_add(name_cost.escaped);
        self.budget_rollup_json_body = self
            .budget_rollup_json_body
            .saturating_add(12 + count_digits + total_or_null)
            .saturating_add(name_cost.double_escaped);

        if let Some(fc) = failure_cause {
            self.failure_count = self.failure_count.saturating_add(1);
            self.failure_causes_text = self.failure_causes_text.saturating_add(fc.escaped);
            self.failure_causes_json_body = self.failure_causes_json_body.saturating_add(fc.double_escaped);
            self.failure_causes_json = self.failure_causes_json.saturating_add(fc.escaped);
        } else {
            if section_text > 0 {
                // Include 1 / 2 bytes for joining `\n` before the block.
                self.sections_text_body = self.sections_text_body.saturating_add(1).saturating_add(section_text);
                self.sections_json_body = self.sections_json_body.saturating_add(2).saturating_add(section_json_body);
            }
            if let Some(total) = reported_total {
                let td = usize_digits(total);
                self.total_count_sections = self.total_count_sections.saturating_add(1);
                self.total_count_single_digits = self.total_count_single_digits.max(td);
                // `\n  ` (3 / 4) + name + `,` (1) + total
                self.total_count_table_text =
                    self.total_count_table_text.saturating_add(4 + td).saturating_add(name_cost.escaped);
                self.total_count_table_json_body =
                    self.total_count_table_json_body.saturating_add(5 + td).saturating_add(name_cost.double_escaped);
            }
        }
    }

    /// Record an appended [`Hint`].
    pub(crate) fn add_hint(&mut self, hint: &Hint) {
        let c = StrCost::of(hint.as_str());
        self.hints_count = self.hints_count.saturating_add(1);
        // `AgentResponse::hints` stores `(Hint, HintSource)` (`Hint` + 1-byte enum + padding, at most `size_of::<Hint>() + 8`).
        self.hints_held = self.hints_held.saturating_add(size_of::<Hint>() + 8).saturating_add(c.raw);
        self.hints_escaped = self.hints_escaped.saturating_add(c.escaped);
    }

    /// Record an appended [`RecoveryHint`].
    pub(crate) fn add_recovery(&mut self, recovery: &RecoveryHint) {
        let s = RecoveryStats::of(recovery);
        self.recovery_count = self.recovery_count.saturating_add(1);
        self.recovery_held = self.recovery_held.saturating_add(s.held);
        self.recovery_text_rows = self.recovery_text_rows.saturating_add(s.text_row);
        self.recovery_json_items = self.recovery_json_items.saturating_add(s.json_item);
    }

    /// Record a replaced [`DomainError`].
    pub(crate) fn set_error(&mut self, error: &DomainError) {
        self.error = Some(ErrorStats::of(error));
    }

    /// Record a replaced [`BudgetSummary`].
    #[allow(dead_code)]
    pub(crate) fn set_budget(&mut self, budget: &BudgetSummary) {
        self.budget = Some(BudgetStats::of(budget));
    }

    /// Record a replaced [`ProvenanceBlock`].
    #[allow(dead_code)]
    pub(crate) fn set_provenance(&mut self, provenance: &ProvenanceBlock) {
        self.provenance = Some(ProvenanceStats::of(provenance));
    }

    /// Record a replaced `human_content` string.
    pub(crate) fn set_human_content(&mut self, text: &str) {
        self.human_len = Some(text.len());
    }

    /// Record a replaced `truncation_hint` string.
    pub(crate) fn set_truncation_hint(&mut self, hint: &str) {
        let too_long = hint.len() > MAX_TRUNCATION_HINT_CHARS && hint.chars().count() > MAX_TRUNCATION_HINT_CHARS;
        self.truncation_hint = Some(StrCost::of(hint));
        self.truncation_hint_too_long = too_long;
    }

    /// Current footprint for the tracked response state.
    pub(crate) fn footprint(&self) -> Footprint {
        let held_bytes = size_of::<AgentResponse>()
            .saturating_add(self.type_name.raw)
            .saturating_add(self.sections_held)
            .saturating_add(self.hints_held)
            .saturating_add(self.recovery_held)
            .saturating_add(self.error.map_or(0, |e| e.held))
            .saturating_add(self.budget.map_or(0, |b| b.held))
            .saturating_add(self.provenance.map_or(0, |p| p.held))
            .saturating_add(self.human_len.unwrap_or(0))
            .saturating_add(self.truncation_hint.map_or(0, |h| h.raw));

        // --- Body (before `help[]` and `recovery[]`) ---
        let mut body_text = 0usize;
        let mut body_json_body = 0usize;
        let mut error_json_obj = 0usize;

        let uses_default_empty =
            self.sections_count == 0 && self.budget.is_none() && self.provenance.is_none() && self.error.is_none();

        let mut total_failures = self.failure_count;
        let mut fail_text = self.failure_causes_text;
        let mut fail_json_body = self.failure_causes_json_body;
        let mut fail_json = self.failure_causes_json;

        if uses_default_empty {
            if self.type_name_is_reserved {
                // `InvalidTypeName`: fixed-length message (~175 bytes ASCII + 2 quotes).
                total_failures = total_failures.saturating_add(1);
                fail_text = fail_text.saturating_add(240);
                fail_json_body = fail_json_body.saturating_add(250);
                fail_json = fail_json.saturating_add(240);
            } else if self.truncation_hint_too_long {
                total_failures = total_failures.saturating_add(1);
                fail_text = fail_text.saturating_add(110);
                fail_json_body = fail_json_body.saturating_add(115);
                fail_json = fail_json.saturating_add(110);
            } else {
                // `name: []\ntotalCount: 0`
                body_text = body_text.saturating_add(self.type_name.escaped).saturating_add(18);
                body_json_body = body_json_body.saturating_add(self.type_name.double_escaped).saturating_add(19);
            }
        } else {
            // Normal sections body
            body_text = body_text.saturating_add(self.sections_text_body);
            body_json_body = body_json_body.saturating_add(self.sections_json_body);

            // If `truncation_hint` is over 256 chars, every structurally valid TOON section fails with a <= 110 byte message.
            if self.truncation_hint_too_long && self.valid_toon_sections > 0 {
                total_failures = total_failures.saturating_add(self.valid_toon_sections);
                fail_text = fail_text.saturating_add(self.valid_toon_sections.saturating_mul(110));
                fail_json_body = fail_json_body.saturating_add(self.valid_toon_sections.saturating_mul(115));
                fail_json = fail_json.saturating_add(self.valid_toon_sections.saturating_mul(110));
            }

            // `truncated` block (only when not invalidated by truncation_hint_too_long)
            if self.total_cut_cells > 0 && !self.truncation_hint_too_long {
                let count_d = usize_digits(self.total_cut_cells);
                if self.cut_sections_count >= 2 {
                    // `\ntruncated[C]{section,row,field,removed}:` (41 + digits text; 42 + digits json_body)
                    body_text = body_text
                        .saturating_add(41 + count_d)
                        .saturating_add(self.cut_rows_text)
                        .saturating_add(self.cut_section_names_text);
                    body_json_body = body_json_body
                        .saturating_add(42 + count_d)
                        .saturating_add(self.cut_rows_json_body)
                        .saturating_add(self.cut_section_names_json_body);
                } else {
                    // `\ntruncated[C]{row,field,removed}:` (33 + digits text; 34 + digits json_body)
                    body_text = body_text.saturating_add(33 + count_d).saturating_add(self.cut_rows_text);
                    body_json_body =
                        body_json_body.saturating_add(34 + count_d).saturating_add(self.cut_rows_json_body);
                }
            }

            // `totalCount` line or table
            if self.total_count_sections == 1 {
                // `\ntotalCount: ` (13 / 14) + digits
                body_text = body_text.saturating_add(13 + self.total_count_single_digits);
                body_json_body = body_json_body.saturating_add(14 + self.total_count_single_digits);
            } else if self.total_count_sections >= 2 {
                let d = usize_digits(self.total_count_sections);
                // `\ntotalCount[N]{section,total}:` (30 / 31 + digits)
                body_text = body_text.saturating_add(30 + d).saturating_add(self.total_count_table_text);
                body_json_body = body_json_body.saturating_add(31 + d).saturating_add(self.total_count_table_json_body);
            }

            // `budget:` block + optional per-section roll-up
            if let Some(b) = self.budget {
                body_text = body_text.saturating_add(1).saturating_add(b.base_text);
                body_json_body = body_json_body.saturating_add(2).saturating_add(b.base_json_body);
                if self.sections_count >= 2 {
                    let d = usize_digits(self.sections_count);
                    // `\nsections[N]{name,returned,total,truncated}:` (43 / 44 + digits)
                    body_text = body_text.saturating_add(43 + d).saturating_add(self.budget_rollup_text);
                    body_json_body = body_json_body.saturating_add(44 + d).saturating_add(self.budget_rollup_json_body);
                }
            }

            // `provenance:` block
            if let Some(p) = self.provenance {
                body_text = body_text.saturating_add(1).saturating_add(p.text);
                body_json_body = body_json_body.saturating_add(2).saturating_add(p.json_body);
            }
        }

        // Potential root-key or provenance-label collision adds one failure whose message embeds the offending key.
        let can_collide = self.sections_count > 0 || self.provenance.is_some();
        if can_collide {
            let dominant_key = match self.provenance {
                Some(p) => self.max_root_key.max(p.max_label),
                None => self.max_root_key,
            };
            // `toon_validation_failed: duplicate root key '{key}': give every section and KV key a distinct name`
            // (92 ASCII bytes + key).
            total_failures = total_failures.saturating_add(1);
            fail_text = fail_text.saturating_add(92).saturating_add(dominant_key.escaped);
            fail_json_body = fail_json_body.saturating_add(92).saturating_add(dominant_key.double_escaped);
            fail_json = fail_json.saturating_add(92).saturating_add(dominant_key.escaped);
        }

        // Combine caller `DomainError` and/or validation failures into body text and JSON `"error"`.
        if let Some(e) = self.error {
            let all_causes = e.causes_count.saturating_add(total_failures);
            let cause_commas = all_causes.saturating_sub(1);
            let causes_header_t = if all_causes > 0 { 11 + usize_digits(all_causes) } else { 0 };
            let causes_header_jb = if all_causes > 0 { 12 + usize_digits(all_causes) } else { 0 };

            let err_text = e
                .base_text
                .saturating_add(causes_header_t)
                .saturating_add(e.causes_text)
                .saturating_add(fail_text)
                .saturating_add(cause_commas);
            let err_jb = e
                .base_json_body
                .saturating_add(causes_header_jb)
                .saturating_add(e.causes_json_body)
                .saturating_add(fail_json_body)
                .saturating_add(cause_commas);

            body_text = body_text.saturating_add(1).saturating_add(err_text);
            body_json_body = body_json_body.saturating_add(2).saturating_add(err_jb);

            // `,"error":` (9) + base + causes + commas
            error_json_obj = 9usize
                .saturating_add(e.base_json_obj)
                .saturating_add(e.causes_json)
                .saturating_add(fail_json)
                .saturating_add(cause_commas);
        } else if total_failures > 0 {
            // `failures[0]` renders as `error: <code>\nmessage: <msg>` (+<= 25 over cause form),
            // `failures[1..]` render as `\ncauses[F-1]: ...`.
            let cause_commas = total_failures.saturating_sub(1);
            let header_t = 40 + usize_digits(total_failures);
            let header_jb = 44 + usize_digits(total_failures);
            body_text = body_text
                .saturating_add(1)
                .saturating_add(header_t)
                .saturating_add(fail_text)
                .saturating_add(cause_commas);
            body_json_body = body_json_body
                .saturating_add(2)
                .saturating_add(header_jb)
                .saturating_add(fail_json_body)
                .saturating_add(cause_commas);
            // `,"error":{"code":"toon_validation_failed","message":` (52) + lead + `,"causes":[` (11) + rest + `],"retryable":false}` (20)
            error_json_obj = 88usize.saturating_add(fail_json).saturating_add(cause_commas);
        }

        // --- Hints (`help[N]: ...` in text, `"hints":[...]` in JSON) ---
        let extra_hint_escaped = match self.truncation_hint {
            Some(th) if self.total_cut_cells > 0 && th.raw > 0 && !self.truncation_hint_too_long => {
                // `"Cut cells are listed in the truncated block; use {h} for the full value"` (68 ASCII + h)
                Some(68usize.saturating_add(th.escaped))
            }
            _ => None,
        };
        let total_hints = self
            .hints_count
            .saturating_add(self.error.map_or(0, |e| e.hints_count))
            .saturating_add(usize::from(extra_hint_escaped.is_some()));
        let hints_sum = self
            .hints_escaped
            .saturating_add(self.error.map_or(0, |e| e.hints_escaped))
            .saturating_add(extra_hint_escaped.unwrap_or(0));
        let hints_commas = total_hints.saturating_sub(1);
        let hints_text = if total_hints > 0 {
            // `\nhelp[N]: ` (9 + digits) + items + commas
            9usize.saturating_add(usize_digits(total_hints)).saturating_add(hints_sum).saturating_add(hints_commas)
        } else {
            0
        };
        let hints_json_inner = hints_sum.saturating_add(hints_commas);

        // --- Recovery (`recovery[M]{tool,params,reason}:` in text, `"recovery":[...]` in JSON) ---
        let err_rec = self.error.and_then(|e| e.recovery);
        let total_recovery = self.recovery_count.saturating_add(usize::from(err_rec.is_some()));
        let recovery_text = if total_recovery > 0 {
            // `\nrecovery[M]{tool,params,reason}:` (33 + digits) + rows
            33usize
                .saturating_add(usize_digits(total_recovery))
                .saturating_add(err_rec.map_or(0, |r| r.text_row))
                .saturating_add(self.recovery_text_rows)
        } else {
            0
        };
        let recovery_json_inner = err_rec
            .map_or(0, |r| r.json_item)
            .saturating_add(self.recovery_json_items)
            .saturating_add(total_recovery.saturating_sub(1));

        // --- Final surface bounds ---
        let text_bytes = body_text.saturating_add(hints_text).saturating_add(recovery_text);

        // JSON envelope:
        // `{"body":"` (9) + body_json_body + `"` (1)
        // + error_json_obj
        // + optional `,"sections":[` (13) + sections_json_raw + `]` (1)
        // + optional `,"budget":` (10) + budget.json_obj
        // + optional `,"provenance":` (14) + provenance.json_obj
        // + `,"hints":[` (10) + hints_json_inner + `]` (1)
        // + `,"recovery":[` (13) + recovery_json_inner + `]` (1)
        // + `,"isError":false}` (17)
        let sections_json = if self.sections_count > 0 { 14usize.saturating_add(self.sections_json_raw) } else { 0 };
        let budget_json = self.budget.map_or(0, |b| 10usize.saturating_add(b.json_obj));
        let provenance_json = self.provenance.map_or(0, |p| 14usize.saturating_add(p.json_obj));
        let json_bytes = 52usize
            .saturating_add(body_json_body)
            .saturating_add(error_json_obj)
            .saturating_add(sections_json)
            .saturating_add(budget_json)
            .saturating_add(provenance_json)
            .saturating_add(hints_json_inner)
            .saturating_add(recovery_json_inner);

        let human_bytes = self.human_len.unwrap_or(0);
        let user_bytes = if self.human_len.is_some() { human_bytes } else { text_bytes };
        let call_tool_result_bytes = text_bytes.saturating_add(human_bytes).saturating_add(json_bytes);

        Footprint { held_bytes, text_bytes, json_bytes, user_bytes, call_tool_result_bytes }
    }
}

/// Upper bound on `ToonDocument::validate(opts)?.render().len()`.
#[allow(dead_code)]
pub(crate) fn toon_text_bound(opts: &ToonOptions) -> usize {
    let name_cost = StrCost::of(&opts.type_name);
    let scan = scan_toon(&opts.type_name, name_cost, &opts.fields, &opts.rows, opts.max_cell_len);
    let truncated_block = if scan.cut_count > 0 {
        // `\ntruncated[C]{row,field,removed}:` (33 + digits) + rows
        33usize.saturating_add(usize_digits(scan.cut_count)).saturating_add(scan.cut_rows_text)
    } else {
        0
    };
    scan.text.saturating_add(truncated_block)
}

#[cfg(test)]
mod tests;
