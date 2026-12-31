//! The same response renders to the same bytes every time it is built, on every surface, and the published schemas
//! are stable. Snapshots pin the bytes across runs; this builds a response that touches every block many times in one
//! process, so internal `HashMap`s get a fresh random seed each time and any output that follows their iteration order
//! shows up as a difference.

use michi_core::audience::Audience;
use michi_core::kv::{KvItem, KvValue};
use michi_core::partial_success::{CompletedOp, FailedOp, PartialSuccess, SkippedOp};
use michi_core::toon::Value;
use michi_core::{AgentResponse, BudgetSummary, OutputFormat, ProvenanceBlock, RecoveryHint, Section};

const BUILDS: usize = 32;

fn every_block() -> AgentResponse {
    let outcome = PartialSuccess::try_new(
        vec![CompletedOp::new(0, "create"), CompletedOp::new(1, "label")],
        vec![FailedOp::new(2, "assign", "user not found")
            .recovery(RecoveryHint::new("assign").param("user", KvValue::Text("alice".into())))],
        vec![SkippedOp::new(3, "notify").reason("budget_exhausted")],
    )
    .expect("distinct indices");
    let fields: Vec<String> = ["name", "kind", "score"].iter().map(|s| (*s).to_string()).collect();
    let rows = (0..20)
        .map(|i| vec![Value::from(format!("sym{i}")), Value::from("fn"), Value::from(f64::from(i) / 3.0)])
        .collect();
    AgentResponse::new("brief")
        .section(Section::toon("brief.symbols", fields, rows).total_count(Some(40)))
        .section(Section::kv(
            "brief.meta",
            vec![
                KvItem::new("zeta", KvValue::Int(1)),
                KvItem::new("alpha", KvValue::Float(0.1, 2)),
                KvItem::new("mid", KvValue::Text("x".into())),
            ],
        ))
        .section(Section::text("brief.note", "all good"))
        .partial_success("ops", outcome)
        .budget(BudgetSummary::new().tokens_used(10))
        .provenance(ProvenanceBlock::new().entry("analyzer", "ra").entry("commit", "abc").fingerprint("f1"))
        .hint("narrow the query")
        .hint("or page with --offset")
        .recovery_hint(
            RecoveryHint::new("search").param("q", KvValue::Text("retry".into())).param("limit", KvValue::Int(5)),
        )
        .human_content("Found 20 symbols.")
}

fn surfaces(r: &AgentResponse) -> Vec<String> {
    let text = [r.render(OutputFormat::Text), r.render(OutputFormat::Json), r.render_for(Audience::User)];
    #[cfg(feature = "serde")]
    let mcp = Some(
        serde_json::to_string(&r.to_call_tool_result(michi_core::StructuredContent::Include))
            .expect("CallToolResult serializes"),
    );
    #[cfg(not(feature = "serde"))]
    let mcp = None;
    text.into_iter().chain(mcp).collect()
}

#[test]
fn every_surface_renders_the_same_bytes_on_every_build() {
    let first = surfaces(&every_block());
    for build in 1..BUILDS {
        assert_eq!(surfaces(&every_block()), first, "build {build} rendered differently");
    }
}

#[cfg(feature = "schemars")]
#[test]
fn schemas_are_the_same_bytes_on_every_generation() {
    let generate = || {
        [
            serde_json::to_string(&schemars::schema_for!(AgentResponse)),
            serde_json::to_string(&schemars::schema_for!(michi_core::DomainError)),
            serde_json::to_string(&schemars::schema_for!(RecoveryHint)),
            serde_json::to_string(&schemars::schema_for!(BudgetSummary)),
            serde_json::to_string(&schemars::schema_for!(ProvenanceBlock)),
        ]
        .map(|s| s.expect("schema serializes"))
    };
    let first = generate();
    for run in 1..BUILDS {
        assert_eq!(generate(), first, "schema generation {run} differed");
    }
}
