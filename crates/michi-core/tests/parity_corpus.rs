//! Rust/JS parity. Every case in the shared corpus (`packages/michi-node/__test__/fixtures/parity-corpus.json`) is
//! built here through the public Rust API and in `packages/michi-node/__test__/parity.test.mjs` through the npm
//! package, and both must render the corpus's `text`, `json` and `user` bytes exactly. The napi layer reaches the
//! renderer through crate-internal paths, so this is what catches a binding that converts a value, a default or a
//! name differently from Rust.
//!
//! The corpus speaks the JS API (method names, `ToonValue` cells), so this file is the Rust reading of each step.
//! `MICHI_BLESS_PARITY=1` rewrites the expectations from Rust; review the diff, because both sides then check it.

use michi_core::kv::{KvItem, KvValue};
use michi_core::pipeline::{Pipeline, PipelineStep, StepStatus};
use michi_core::toon::Value;
use michi_core::{
    AgentResponse, Audience, CompletedOp, DomainError, ErrorCode, FailedOp, Health, OutputFormat, PartialSuccess,
    RecoveryHint, Section, SkippedOp, StatusItem, StatusResponse,
};
use serde_json::Value as Json;

const CORPUS: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../packages/michi-node/__test__/fixtures/parity-corpus.json");

fn str_of<'a>(v: &'a Json, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{key} is a string in {v}"))
}

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn strings(v: &Json, key: &str) -> Vec<String> {
    list(v, key).iter().map(|s| s.as_str().expect("a string").to_string()).collect()
}

fn index(v: &Json) -> usize {
    usize::try_from(v["index"].as_u64().expect("index is a count")).expect("index fits usize")
}

/// A `ToonValue` cell as a list cell, as `Cell -> toon::Value` does in the napi layer.
fn toon_cell(c: &Json) -> Value {
    match str_of(c, "type") {
        "str" => Value::Str(str_of(c, "strVal").into()),
        "int" => Value::Int(c["intVal"].as_i64().expect("intVal")),
        "float" => Value::Float(c["floatVal"].as_f64().expect("floatVal")),
        "bool" => Value::Bool(c["boolVal"].as_bool().expect("boolVal")),
        "null" => Value::Null,
        other => panic!("unknown cell type {other}"),
    }
}

/// A `ToonValue` cell as a KV value. A float without `decimalsVal` is full precision in JS; Rust spells that
/// `KvValue::FULL_PRECISION`.
fn kv_cell(c: &Json) -> KvValue {
    match str_of(c, "type") {
        "str" => KvValue::Text(str_of(c, "strVal").into()),
        "int" => KvValue::Int(c["intVal"].as_i64().expect("intVal")),
        "float" => {
            let decimals = c["decimalsVal"]
                .as_u64()
                .map_or(KvValue::FULL_PRECISION, |d| u8::try_from(d).expect("decimals fit u8"));
            KvValue::Float(c["floatVal"].as_f64().expect("floatVal"), decimals)
        }
        "bool" => KvValue::Bool(c["boolVal"].as_bool().expect("boolVal")),
        "null" => KvValue::Missing,
        other => panic!("unknown cell type {other}"),
    }
}

fn recovery(v: &Json) -> RecoveryHint {
    let hint = RecoveryHint::new(str_of(v, "tool"));
    match v["reason"].as_str() {
        Some(reason) => hint.reason(reason),
        None => hint,
    }
}

fn health(h: &str) -> Health {
    if h == "ok" {
        Health::Ok
    } else if let Some(reason) = h.strip_prefix("degraded:") {
        Health::Degraded(reason.trim().to_string())
    } else if let Some(reason) = h.strip_prefix("error:") {
        Health::Error(reason.trim().to_string())
    } else {
        panic!("unknown health {h}")
    }
}

fn apply(r: AgentResponse, type_name: &str, step: &Json) -> AgentResponse {
    match str_of(step, "op") {
        "items" => {
            let fields = strings(step, "fields");
            let rows =
                list(step, "rows").iter().map(|row| row.as_array().expect("a row").iter().map(toon_cell).collect());
            let rows: Vec<Vec<Value>> = rows.collect();
            match step["totalCount"].as_u64() {
                // Rust's `items()` takes no total; its docs say to build the section and set one.
                Some(total) => {
                    let total = usize::try_from(total).expect("totalCount fits usize");
                    r.section(Section::toon(type_name, fields, rows).total_count(Some(total)))
                }
                None => r.items(rows, &fields.iter().map(String::as_str).collect::<Vec<_>>()),
            }
        }
        "kvItems" => {
            // JS routes a KV total through its own sugar; add a Rust mirror here before a case sets one.
            assert!(step["totalCount"].is_null(), "kvItems totalCount is not mirrored yet");
            let items =
                list(step, "items").iter().map(|i| KvItem::new(str_of(i, "key"), kv_cell(&i["value"]))).collect();
            r.kv_items(items)
        }
        "error" => {
            let code = str_of(step, "code");
            let code = ErrorCode::ALL.into_iter().find(|c| c.label() == code).expect("a known error code");
            let mut e = DomainError::new(code, str_of(step, "message"));
            for cause in strings(step, "causes") {
                e = e.cause(cause);
            }
            if let Some(retryable) = step["retryable"].as_bool() {
                e = e.retryable(retryable);
            }
            r.error(e)
        }
        "hint" => r.hint(str_of(step, "hint")),
        "recoveryHint" => r.recovery_hint(recovery(step)),
        "truncationHint" => r.truncation_hint(str_of(step, "hint")),
        "humanContent" => r.human_content(str_of(step, "text")),
        "alreadyDone" => r.already_done(str_of(step, "operation"), str_of(step, "summary")),
        "partialSuccess" => {
            let completed = list(step, "completed").iter().map(|c| CompletedOp::new(index(c), str_of(c, "operation")));
            let failed = list(step, "failed").iter().map(|f| {
                let op = FailedOp::new(index(f), str_of(f, "operation"), str_of(f, "reason"));
                if f["recovery"].is_object() {
                    op.recovery(recovery(&f["recovery"]))
                } else {
                    op
                }
            });
            let skipped = list(step, "skipped").iter().map(|s| {
                let op = SkippedOp::new(index(s), str_of(s, "operation"));
                match s["reason"].as_str() {
                    Some(reason) => op.reason(reason),
                    None => op,
                }
            });
            let outcome = PartialSuccess::try_new(completed.collect(), failed.collect(), skipped.collect())
                .expect("corpus indices are distinct");
            r.partial_success(str_of(step, "name"), outcome)
        }
        "pipeline" => {
            let steps = list(step, "steps").iter().map(|s| {
                let status = StepStatus::from_labels(str_of(s, "status"), s["reason"].as_str()).expect("known labels");
                PipelineStep::new(str_of(s, "id"), str_of(s, "name"), status)
            });
            r.pipeline(str_of(step, "name"), Pipeline::new(steps.collect()))
        }
        "status" => {
            let items = list(step, "items").iter().map(|i| {
                let item = StatusItem::new(str_of(i, "key"), kv_cell(&i["value"]));
                match i["health"].as_str() {
                    Some(h) => item.health(health(h)),
                    None => item,
                }
            });
            r.status(StatusResponse::new(str_of(step, "toolName"), str_of(step, "description"), items.collect()))
        }
        other => panic!("unknown op {other}"),
    }
}

fn render(case: &Json) -> (String, String, String) {
    let type_name = str_of(case, "typeName");
    let r = list(case, "steps").iter().fold(AgentResponse::new(type_name), |r, step| apply(r, type_name, step));
    (r.render(OutputFormat::Text), r.render(OutputFormat::Json), r.render_for(Audience::User))
}

#[test]
fn rust_renders_every_corpus_case_as_recorded() {
    let raw = std::fs::read_to_string(CORPUS).expect("the corpus is readable");
    let mut doc: Json = serde_json::from_str(&raw).expect("the corpus is JSON");
    let bless = std::env::var_os("MICHI_BLESS_PARITY").is_some();
    let cases = doc["cases"].as_array_mut().expect("cases is an array");
    assert!(cases.len() >= 15, "the corpus lost cases: {}", cases.len());
    let mut failures = Vec::new();
    for case in cases.iter_mut() {
        let (text, json, user) = render(case);
        if bless {
            case["text"] = Json::String(text);
            case["json"] = Json::String(json);
            case["user"] = Json::String(user);
            continue;
        }
        let name = str_of(case, "name").to_string();
        for (key, got) in [("text", text), ("json", json), ("user", user)] {
            if case[key].as_str() != Some(got.as_str()) {
                failures.push(format!("{name}.{key}:\n  want {:?}\n  got  {got:?}", case[key]));
            }
        }
    }
    if bless {
        let out = serde_json::to_string_pretty(&doc).expect("serializes") + "\n";
        std::fs::write(CORPUS, out).expect("the corpus is writable");
        return;
    }
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
}
