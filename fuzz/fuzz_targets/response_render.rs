//! `AgentResponse` never panics on any combination of sections, errors, budgets, provenance, hints, recovery hints,
//! human content, truncation hints or cell caps; `render(Json)` and `to_call_tool_result(Include).structured_content` are
//! always valid JSON objects and match byte-for-byte, and `Omit` differs only by carrying none; `is_error()` agrees across text, JSON and MCP; and no raw CR
//! escapes into the text render.

#![no_main]

use std::time::Duration;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use michi_core::audience::Audience;
use michi_core::kv::{KvItem, KvValue};
use michi_core::recovery::RecoveryHint;
use michi_core::toon::Value;
use michi_core::{AgentResponse, BudgetSummary, DomainError, ErrorCode, OutputFormat, ProvenanceBlock, Section};

#[derive(Arbitrary, Debug)]
enum FuzzValue {
    Str(String),
    Int(i64),
    UInt(u64),
    Float(u64),
    Bool(bool),
    Null,
}

impl FuzzValue {
    fn into_value(self) -> Value {
        match self {
            Self::Str(s) => Value::from(s),
            Self::Int(n) => Value::Int(n),
            Self::UInt(n) => Value::UInt(n),
            Self::Float(bits) => Value::Float(f64::from_bits(bits)),
            Self::Bool(b) => Value::Bool(b),
            Self::Null => Value::Null,
        }
    }
}

#[derive(Arbitrary, Debug)]
enum FuzzKvValue {
    Text(String),
    Int(i64),
    Float(u64, u8),
    Bool(bool),
    Duration(u64, u32),
    Missing,
}

impl FuzzKvValue {
    fn into_kv(self) -> KvValue {
        match self {
            Self::Text(s) => KvValue::Text(s),
            Self::Int(n) => KvValue::Int(n),
            Self::Float(bits, d) => KvValue::Float(f64::from_bits(bits), d),
            Self::Bool(b) => KvValue::Bool(b),
            Self::Duration(secs, nanos) => KvValue::Duration(Duration::new(secs, nanos % 1_000_000_000)),
            Self::Missing => KvValue::Missing,
        }
    }
}

#[derive(Arbitrary, Debug)]
struct FuzzRecovery {
    tool: String,
    params: Vec<(String, FuzzKvValue)>,
    reason: Option<String>,
}

impl FuzzRecovery {
    fn into_recovery(self) -> RecoveryHint {
        let mut r = RecoveryHint::new(self.tool);
        for (k, v) in self.params.into_iter().take(8) {
            r = r.param(k, v.into_kv());
        }
        if let Some(reason) = self.reason {
            r = r.reason(reason);
        }
        r
    }
}

#[derive(Arbitrary, Debug)]
enum FuzzSection {
    Toon {
        name: String,
        fields: Vec<String>,
        rows: Vec<Vec<FuzzValue>>,
        total: Option<u16>,
    },
    Kv {
        name: String,
        items: Vec<(String, FuzzKvValue)>,
        total: Option<u16>,
    },
    Text {
        name: String,
        body: String,
        count: u16,
        total: Option<u16>,
    },
}

#[derive(Arbitrary, Debug)]
struct FuzzError {
    code: u8,
    message: String,
    causes: Vec<String>,
    hints: Vec<String>,
    recovery: Option<FuzzRecovery>,
    retryable: bool,
}

#[derive(Arbitrary, Debug)]
struct Input {
    type_name: String,
    max_cell_len: u8,
    sections: Vec<FuzzSection>,
    hints: Vec<String>,
    recovery: Vec<FuzzRecovery>,
    error: Option<FuzzError>,
    has_budget: bool,
    budget_truncated: bool,
    max_tokens: Option<u64>,
    provenance: Option<(Vec<(String, String)>, Option<String>)>,
    human_content: Option<String>,
    truncation_hint: Option<String>,
}

fuzz_target!(|input: Input| {
    let mut r = AgentResponse::new(input.type_name).truncate_cells_at(usize::from(input.max_cell_len));

    for sec in input.sections.into_iter().take(6) {
        let section = match sec {
            FuzzSection::Toon { name, fields, rows, total } => {
                let fields: Vec<String> = fields.into_iter().take(8).collect();
                let rows: Vec<Vec<Value>> = rows
                    .into_iter()
                    .take(8)
                    .map(|row| row.into_iter().take(8).map(FuzzValue::into_value).collect())
                    .collect();
                Section::toon(name, fields, rows).total_count(total.map(usize::from))
            }
            FuzzSection::Kv { name, items, total } => {
                let items = items.into_iter().take(8).map(|(k, v)| KvItem::new(k, v.into_kv())).collect();
                Section::kv(name, items).total_count(total.map(usize::from))
            }
            FuzzSection::Text { name, body, count, total } => {
                Section::text_with_count(name, body, usize::from(count)).total_count(total.map(usize::from))
            }
        };
        r = r.section(section);
    }

    for h in input.hints.into_iter().take(8) {
        r = r.hint(h);
    }
    for rec in input.recovery.into_iter().take(6) {
        r = r.recovery_hint(rec.into_recovery());
    }
    if let Some(e) = input.error {
        let code = ErrorCode::ALL[usize::from(e.code) % ErrorCode::ALL.len()];
        let mut err = DomainError::new(code, e.message).retryable(e.retryable);
        for c in e.causes.into_iter().take(8) {
            err = err.cause(c);
        }
        for h in e.hints.into_iter().take(8) {
            err = err.hint(h);
        }
        if let Some(rec) = e.recovery {
            err = err.recovery(rec.into_recovery());
        }
        r = r.error(err);
    }
    if input.has_budget {
        let mut b = BudgetSummary::new().truncated(input.budget_truncated);
        if let Some(t) = input.max_tokens {
            b = b.max_tokens(t);
        }
        r = r.budget(b);
    }
    if let Some((entries, fp)) = input.provenance {
        let mut p = ProvenanceBlock::new();
        for (k, v) in entries.into_iter().take(8) {
            p = p.entry(k, v);
        }
        if let Some(f) = fp {
            p = p.fingerprint(f);
        }
        r = r.provenance(p);
    }
    if let Some(human) = input.human_content {
        r = r.human_content(human);
    }
    if let Some(th) = input.truncation_hint {
        r = r.truncation_hint(th);
    }

    let text = r.render(OutputFormat::Text);
    let json = r.render(OutputFormat::Json);
    let hints_only = r.render_hints_only();
    let assistant = r.render_for(Audience::Assistant);
    let _user = r.render_for(Audience::User);
    let tool = r.to_call_tool_result(michi_core::StructuredContent::Include);

    assert!(!text.contains('\r'), "raw CR in text render: {text:?}");
    assert!(!hints_only.contains('\r'), "raw CR in hints render: {hints_only:?}");
    assert_eq!(assistant, text);
    assert_eq!(tool.content[0].text, text);
    assert_eq!(tool.is_error, r.is_error());
    // Omit changes only structuredContent: the same blocks and error flag, and no JSON.
    let omitted = r.to_call_tool_result(michi_core::StructuredContent::Omit);
    assert!(omitted.structured_content.is_none(), "Omit attached structuredContent");
    assert_eq!((&omitted.content, omitted.is_error), (&tool.content, tool.is_error));

    let parsed: serde_json::Value = serde_json::from_str(&json).expect("render(Json) must be valid JSON");
    assert!(parsed.is_object(), "render(Json) must be a JSON object");
    assert_eq!(parsed["isError"].as_bool(), Some(r.is_error()));
    assert_eq!(tool.structured_content.as_ref().map(|j| j.as_str()), Some(json.as_str()));
});
