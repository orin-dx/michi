use std::time::Duration;

use proptest::prelude::*;

use super::*;
use crate::audience::Audience;
use crate::budget::BudgetSummary;
use crate::error::{DomainError, ErrorCode};
use crate::hints::Hint;
use crate::kv::KvItem;
use crate::provenance::ProvenanceBlock;
use crate::recovery::RecoveryHint;
use crate::response::{AgentResponse, OutputFormat, DEFAULT_TRUNCATE_CELLS};
use crate::section::Section;
use crate::toon::{ToonDocument, ToonOptions, Value};

/// Assert every surface of `r` stays within `r.footprint()`.
fn assert_response_within_footprint(r: &AgentResponse, label: &str) {
    let fp = r.footprint();
    let text = r.render(OutputFormat::Text);
    let json = r.render(OutputFormat::Json);
    let hints_only = r.render_hints_only();
    let assistant = r.render_for(Audience::Assistant);
    let user = r.render_for(Audience::User);
    let tool = r.to_call_tool_result(crate::mcp::StructuredContent::Include);
    let tool_json = tool.structured_content.as_ref().map_or(0, |j| j.as_str().len());
    let tool_content: usize = tool.content.iter().map(|c| c.text.len()).sum();
    let tool_total = tool_content + tool_json;

    assert!(text.len() <= fp.text_bytes, "{label}: text {} > bound {}", text.len(), fp.text_bytes);
    assert!(json.len() <= fp.json_bytes, "{label}: json {} > bound {}", json.len(), fp.json_bytes);
    assert!(
        hints_only.len() <= fp.text_bytes,
        "{label}: hints_only {} > text bound {}",
        hints_only.len(),
        fp.text_bytes
    );
    assert!(assistant.len() <= fp.text_bytes, "{label}: assistant {} > text bound {}", assistant.len(), fp.text_bytes);
    assert!(user.len() <= fp.user_bytes, "{label}: user {} > user bound {}", user.len(), fp.user_bytes);
    assert!(
        tool_total <= fp.call_tool_result_bytes,
        "{label}: call_tool_result {} > bound {}",
        tool_total,
        fp.call_tool_result_bytes
    );
    for c in &tool.content {
        assert!(
            c.text.len() <= fp.max_string_bytes(),
            "{label}: content block {} > max_string_bytes {}",
            c.text.len(),
            fp.max_string_bytes()
        );
    }
    assert!(
        tool_json <= fp.max_string_bytes(),
        "{label}: structured_content {} > max_string_bytes {}",
        tool_json,
        fp.max_string_bytes()
    );
}

#[test]
fn empty_response_and_reserved_name_stay_within_footprint() {
    assert_response_within_footprint(&AgentResponse::new("items"), "empty items");
    assert_response_within_footprint(&AgentResponse::new("help"), "reserved name");
    assert_response_within_footprint(&AgentResponse::new(""), "empty name");
    assert_response_within_footprint(&AgentResponse::new("\u{0001}\"\n\\"), "hostile name");
}

#[test]
fn extreme_floats_and_durations_stay_within_footprint() {
    let kv = vec![
        KvItem::new("max_254", Value::fixed(f64::MAX, 254)),
        KvItem::new("neg_max_254", Value::fixed(-f64::MAX, 254)),
        KvItem::new("full_subnormal", Value::Float(-5e-324)),
        KvItem::new("near_e6", Value::Float(-1.000_000_000_000_000_2e-6)),
        KvItem::new("nan", Value::fixed(f64::NAN, 10)),
        KvItem::new("inf", Value::fixed(f64::INFINITY, 0)),
        KvItem::new("dur", Value::Duration(Duration::MAX)),
    ];
    let rec = RecoveryHint::new("retry")
        .param("f", Value::fixed(-f64::MAX, 254))
        .param("d", Value::Duration(Duration::MAX))
        .param("s", Value::from("\u{0001}\"\n\\"))
        .reason("because \u{0001}\"\n\\");
    let cells = vec![
        Value::fixed(f64::MAX, 254),
        Value::fixed(-f64::MAX, 255),
        Value::fixed(-1.000_000_000_000_000_2e-6, 20),
        Value::Float(-5e-324),
        Value::Duration(Duration::MAX),
    ];
    let fields: Vec<String> = (0..cells.len()).map(|i| format!("f{i}")).collect();
    let r = AgentResponse::new("nums").kv_items(kv).recovery_hint(rec);
    assert_response_within_footprint(&r, "extreme floats and durations");
    // List cells write the same tokens, and are never cut: a cap of 1 must not shrink the bound below them.
    for cap in [1, DEFAULT_TRUNCATE_CELLS] {
        let list = AgentResponse::new("nums").truncate_cells_at(cap).section(Section::toon(
            "cells",
            fields.clone(),
            vec![cells.clone(); 3],
        ));
        assert_response_within_footprint(&list, "extreme floats and durations in a list");
    }
}

#[test]
fn validation_failures_and_root_collisions_stay_within_footprint() {
    // Duplicate non-ASCII / control field name (Debug-escaped in ToonError::InvalidFieldName).
    let bad_field = "\u{0001}\u{0080}\u{200b}\u{10ffff}\"\\".repeat(8);
    let r_dup_field = AgentResponse::new("t").section(Section::toon("s", vec![bad_field.clone(), bad_field], vec![]));
    assert_response_within_footprint(&r_dup_field, "duplicate hostile field");

    // Duplicate root key collision with hostile name.
    let hostile = "\u{0001}\"\n\\".repeat(32);
    let r_collision =
        AgentResponse::new("t").section(Section::text(hostile.clone(), "a")).section(Section::text(hostile, "b"));
    assert_response_within_footprint(&r_collision, "duplicate hostile root key");

    // Truncation hint over 256 chars forces toon_validation_failed on every TOON section.
    let r_long_hint = AgentResponse::new("t")
        .section(Section::toon("a", vec!["x".into()], vec![vec![Value::Int(1)]]))
        .section(Section::toon("b", vec!["x".into()], vec![vec![Value::Int(2)]]))
        .truncation_hint("h".repeat(300));
    assert_response_within_footprint(&r_long_hint, "truncation hint too long");

    // Caller error combined with multiple section validation failures and a root collision.
    let r_combined = AgentResponse::new("t")
        .error(DomainError::new(ErrorCode::ExternalFailure, "top \u{0001}").cause("c1").hint("eh"))
        .section(Section::toon("a", vec!["x".into(), "x".into()], vec![]))
        .section(Section::kv("b", vec![KvItem::new("k", Value::Int(1)), KvItem::new("k", Value::Int(2))]))
        .section(Section::text("dup", "1"))
        .section(Section::text("dup", "2"));
    assert_response_within_footprint(&r_combined, "caller error + failures + collision");
}

#[test]
fn multi_section_cut_repeats_section_name_in_bound() {
    let long_sec = "\u{0001}".repeat(512);
    let cut_row = vec![Value::from("a".repeat(201))];
    let mut one_cut =
        AgentResponse::new("t").section(Section::toon(long_sec.clone(), vec!["f".into()], vec![cut_row.clone(); 50]));
    let fp_one = one_cut.footprint();
    assert_response_within_footprint(&one_cut, "single cut section");

    one_cut = one_cut.section(Section::toon("other", vec!["f".into()], vec![cut_row]));
    let fp_two = one_cut.footprint();
    assert_response_within_footprint(&one_cut, "two cut sections");
    assert!(
        fp_two.text_bytes > fp_one.text_bytes + 50 * 512 * 5,
        "second cut section must activate section-name repeat cost: one={} two={}",
        fp_one.text_bytes,
        fp_two.text_bytes
    );
}

#[test]
fn standalone_toon_text_bound_covers_cuts_and_long_field_names() {
    let field = "\u{0001}".repeat(512);
    let opts = ToonOptions::new("t", vec![field], vec![vec![Value::from("a".repeat(201))]; 20]);
    let doc = ToonDocument::validate(&opts).expect("valid");
    let rendered = doc.render();
    let bound = toon_text_bound(&opts);
    assert!(rendered.len() <= bound, "rendered {} > bound {}", rendered.len(), bound);
    // Bound should stay tight (within 1.2x of actual for this uniform case).
    assert!(bound <= rendered.len() * 12 / 10 + 128, "bound {bound} too loose for rendered {}", rendered.len());
}

// --- Property tests ---

fn hostile_string() -> impl Strategy<Value = String> {
    prop_oneof![
        // ASCII + control chars + TOON/JSON triggers
        proptest::collection::vec(
            prop_oneof![
                Just('\u{0000}'),
                Just('\u{0001}'),
                Just('\u{001f}'),
                Just('\n'),
                Just('\r'),
                Just('\t'),
                Just('"'),
                Just('\\'),
                Just(','),
                Just(':'),
                Just(' '),
                Just('-'),
                Just('a'),
                Just('0'),
                Just('\u{0080}'),
                Just('\u{00e9}'),
                Just('\u{200b}'),
                Just('\u{1f600}'),
            ],
            0..32
        )
        .prop_map(|cs| cs.into_iter().collect::<String>()),
        // Reserved root keys & special literals
        prop_oneof![
            Just(String::new()),
            Just("help".to_string()),
            Just("totalCount".to_string()),
            Just("truncated".to_string()),
            Just("fingerprint".to_string()),
            Just("true".to_string()),
            Just("null".to_string()),
            Just("42".to_string()),
            Just("a".repeat(210)),
        ],
    ]
}

fn float_strategy() -> impl Strategy<Value = f64> {
    prop_oneof![
        Just(0.0),
        Just(-0.0),
        Just(f64::NAN),
        Just(f64::INFINITY),
        Just(f64::NEG_INFINITY),
        Just(f64::MAX),
        Just(-f64::MAX),
        Just(5e-324),
        Just(1e-300),
        any::<f64>(),
    ]
}

/// Every `Value` variant, for list cells, KV values and recovery parameters alike.
fn value_strategy() -> impl Strategy<Value = Value> {
    prop_oneof![
        hostile_string().prop_map(Value::from),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        float_strategy().prop_map(Value::Float),
        (float_strategy(), prop_oneof![0u8..=20, Just(254u8), Just(u8::MAX)])
            .prop_map(|(f, places)| Value::fixed(f, places)),
        prop_oneof![Just(Duration::ZERO), Just(Duration::from_millis(1500)), Just(Duration::MAX), any::<Duration>()]
            .prop_map(Value::Duration),
        any::<bool>().prop_map(Value::Bool),
        Just(Value::Null),
    ]
}

fn recovery_strategy() -> impl Strategy<Value = RecoveryHint> {
    (
        hostile_string(),
        proptest::collection::vec((hostile_string(), value_strategy()), 0..4),
        proptest::option::of(hostile_string()),
    )
        .prop_map(|(tool, params, reason)| {
            let mut r = RecoveryHint::new(tool);
            for (k, v) in params {
                r = r.param(k, v);
            }
            if let Some(reason) = reason {
                r = r.reason(reason);
            }
            r
        })
}

fn section_strategy() -> impl Strategy<Value = Section> {
    // Well-formed TOON section (unique non-reserved name, unique fields, rectangular rows) so proptest heavily
    // exercises valid single- and multi-section `truncated` and `totalCount` tables.
    let valid_toon = (
        hostile_string(),
        0u8..8,
        proptest::collection::vec(hostile_string(), 1..4),
        proptest::collection::vec(value_strategy(), 1..16),
        0usize..5,
        proptest::option::of(0usize..1000),
    )
        .prop_map(|(raw_name, tag, raw_fields, cells, row_count, total)| {
            let name = format!("s{tag}_{raw_name}");
            let fields: Vec<String> = raw_fields.into_iter().enumerate().map(|(i, f)| format!("f{i}_{f}")).collect();
            let mut rows = Vec::with_capacity(row_count);
            let mut idx = 0usize;
            for _ in 0..row_count {
                let mut row = Vec::with_capacity(fields.len());
                for _ in 0..fields.len() {
                    row.push(cells[idx % cells.len()].clone());
                    idx += 1;
                }
                rows.push(row);
            }
            Section::toon(name, fields, rows).total_count(total)
        });

    let arbitrary_toon = (
        hostile_string(),
        proptest::collection::vec(hostile_string(), 0..4),
        proptest::collection::vec(proptest::collection::vec(value_strategy(), 0..4), 0..4),
        proptest::option::of(0usize..1000),
    )
        .prop_map(|(name, fields, rows, total)| Section::toon(name, fields, rows).total_count(total));

    let kv = (
        hostile_string(),
        proptest::collection::vec((hostile_string(), value_strategy()), 0..4),
        proptest::option::of(0usize..1000),
    )
        .prop_map(|(name, items, total)| {
            Section::kv(name, items.into_iter().map(|(k, v)| KvItem::new(k, v)).collect()).total_count(total)
        });

    let text = (hostile_string(), hostile_string(), 0usize..10, proptest::option::of(0usize..1000))
        .prop_map(|(name, body, count, total)| Section::text_with_count(name, body, count).total_count(total));

    prop_oneof![
        3 => valid_toon,
        1 => arbitrary_toon,
        2 => kv,
        1 => text,
    ]
}

fn error_strategy() -> impl Strategy<Value = DomainError> {
    (
        0usize..ErrorCode::ALL.len(),
        hostile_string(),
        proptest::collection::vec(hostile_string(), 0..4),
        proptest::collection::vec(hostile_string(), 0..3),
        proptest::option::of(recovery_strategy()),
        any::<bool>(),
    )
        .prop_map(|(code_idx, msg, causes, hints, rec, retryable)| {
            let mut e = DomainError::new(ErrorCode::ALL[code_idx], msg).retryable(retryable);
            for c in causes {
                e = e.cause(c);
            }
            for h in hints {
                e = e.hint(h);
            }
            if let Some(r) = rec {
                e = e.recovery(r);
            }
            e
        })
}

fn budget_strategy() -> impl Strategy<Value = BudgetSummary> {
    (
        proptest::option::of(any::<u64>()),
        proptest::option::of(any::<u64>()),
        proptest::option::of(any::<u64>()),
        proptest::option::of(any::<u64>()),
        proptest::option::of(any::<u64>()),
        any::<bool>(),
    )
        .prop_map(|(mt, mb, mi, tu, bu, tr)| {
            let mut b = BudgetSummary::new().truncated(tr);
            if let Some(n) = mt {
                b = b.max_tokens(n);
            }
            if let Some(n) = mb {
                b = b.max_bytes(n);
            }
            if let Some(n) = mi {
                b = b.max_items(n);
            }
            if let Some(n) = tu {
                b = b.tokens_used(n);
            }
            if let Some(n) = bu {
                b = b.bytes_used(n);
            }
            b
        })
}

fn provenance_strategy() -> impl Strategy<Value = ProvenanceBlock> {
    (proptest::collection::vec((hostile_string(), hostile_string()), 0..4), proptest::option::of(hostile_string()))
        .prop_map(|(entries, fp)| {
            let mut p = ProvenanceBlock::new();
            for (k, v) in entries {
                p = p.entry(k, v);
            }
            if let Some(f) = fp {
                p = p.fingerprint(f);
            }
            p
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn footprint_bounds_every_render_surface_and_matches_tracker(
        type_name in hostile_string(),
        max_cell_len in prop_oneof![Just(0usize), Just(1usize), Just(5usize), Just(DEFAULT_TRUNCATE_CELLS)],
        sections in proptest::collection::vec(section_strategy(), 0..5),
        hints in proptest::collection::vec(hostile_string(), 0..4),
        recoveries in proptest::collection::vec(recovery_strategy(), 0..3),
        error in proptest::option::of(error_strategy()),
        budget in proptest::option::of(budget_strategy()),
        provenance in proptest::option::of(provenance_strategy()),
        human in proptest::option::of(hostile_string()),
        trunc_hint in proptest::option::of(prop_oneof![hostile_string(), Just("x".repeat(260))]),
    ) {
        let mut r = AgentResponse::new(type_name.clone()).truncate_cells_at(max_cell_len);
        let mut tracker = FootprintTracker::new(&type_name, max_cell_len);

        for s in sections {
            tracker.add_section(&s);
            r = r.section(s);
        }
        for h in hints {
            let hint = Hint::new(h);
            tracker.add_hint(&hint);
            r = r.hint(hint.into_inner());
        }
        for rec in recoveries {
            tracker.add_recovery(&rec);
            r = r.recovery_hint(rec);
        }
        if let Some(e) = error {
            tracker.set_error(&e);
            r = r.error(e);
        }
        if let Some(b) = budget {
            tracker.set_budget(&b);
            r = r.budget(b);
        }
        if let Some(p) = provenance {
            tracker.set_provenance(&p);
            r = r.provenance(p);
        }
        if let Some(h) = human {
            tracker.set_human_content(&h);
            r = r.human_content(h);
        }
        if let Some(t) = trunc_hint {
            tracker.set_truncation_hint(&t);
            r = r.truncation_hint(t);
        }

        // Incremental tracker must agree byte-for-byte with full recomputation from the response.
        prop_assert_eq!(tracker.footprint(), r.footprint());
        assert_response_within_footprint(&r, "proptest");
    }

    #[test]
    fn standalone_toon_text_bound_holds_for_arbitrary_valid_tables(
        type_name in hostile_string(),
        fields in proptest::collection::vec(hostile_string(), 0..5),
        cells in proptest::collection::vec(value_strategy(), 1..16),
        row_count in 0usize..6,
        max_cell_len in prop_oneof![Just(0usize), Just(1usize), Just(4usize), Just(DEFAULT_TRUNCATE_CELLS)],
    ) {
        let mut rows = Vec::with_capacity(row_count);
        let mut idx = 0usize;
        for _ in 0..row_count {
            let mut row = Vec::with_capacity(fields.len());
            for _ in 0..fields.len() {
                row.push(cells[idx % cells.len()].clone());
                idx += 1;
            }
            rows.push(row);
        }
        let opts = ToonOptions::new(type_name, fields, rows).max_cell_len(max_cell_len);
        if let Ok(doc) = ToonDocument::validate(&opts) {
            let rendered = doc.render();
            let bound = toon_text_bound(&opts);
            prop_assert!(rendered.len() <= bound, "rendered {} > bound {}", rendered.len(), bound);
        }
    }
}
