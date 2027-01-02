# Multi-Section Response Envelope

> **Status: Implemented in `michi-core` ([ADR 10](../adr/0010-response-envelope-accepted.md)).** `Section`, `SectionBody`, `BudgetSummary`, `ProvenanceBlock`, `ProvenanceEntry`, index-bearing `PartialSuccess`, and `schemars::JsonSchema` on `AgentResponse` are all compiled into `michi-core` by default (with `serde` and `schemars` derives behind their optional features). `BudgetSummary`, `ProvenanceBlock`, `SectionBody`, text sections and `PartialSuccess` are marked unstable until a consumer uses them; `Section` with TOON and KV bodies is stable (see the [Stability list](01-overview-and-setup.md#stability)).

This specification describes how one `AgentResponse` carries multiple named result sections, a response-level budget summary, a provenance block, and index-aligned batch operation outcomes in one TOON document, one JSON object, and one MCP `CallToolResult`.

## 1. Repeatable sections (`Section`, `SectionBody`)

```rust
#[derive(Debug, Clone)]
pub struct Section { /* private: name, body, total_count */ }

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SectionBody {
    /// A uniform list, rendered as a TOON table with the response's per-cell truncation applied.
    Toon { fields: Vec<String>, rows: Vec<Vec<Value>> },
    /// A single receipt or a small set of labelled scalars.
    Kv(Vec<KvItem>),
    /// One string value, rendered as `name: <escaped value>`. `count` is how many items the prose stands for.
    Text { text: String, count: usize },
}

impl Section {
    pub fn toon(name: impl Into<String>, fields: Vec<String>, rows: Vec<Vec<Value>>) -> Self;
    pub fn kv(name: impl Into<String>, items: Vec<KvItem>) -> Self;
    /// Count 1 for non-empty text, 0 for empty.
    pub fn text(name: impl Into<String>, body: impl Into<String>) -> Self;
    /// A text section that stands for `count` items.
    pub fn text_with_count(name: impl Into<String>, body: impl Into<String>, count: usize) -> Self;
    /// Record the pre-truncation total. `Some(n)` with `n > count()` renders `totalCount: n` and sets `truncated()`.
    pub fn total_count(self, total: Option<usize>) -> Self;
    pub fn name(&self) -> &str;
    pub fn body(&self) -> &SectionBody;
    pub fn count(&self) -> usize;
    pub fn total(&self) -> Option<usize>;
    /// Derived: `total() > count()`.
    pub fn truncated(&self) -> bool;
}

impl AgentResponse {
    /// Append a section. Sections render in insertion order.
    #[must_use]
    pub fn section(self, s: Section) -> Self;
}
```

- `items()` and `kv_items()` are one-section shorthands over the same storage: `items(rows, fields)` appends `Section::toon(type_name, fields, rows)` and `kv_items(items)` appends `Section::kv(type_name, items)`. Because they reuse the response's `type_name`, use `section(Section::toon(distinct_name, ...))` whenever a response carries more than one list.
- **Root key uniqueness.** Each section renders as a root key of the TOON document (a list or text section under its `name`, a KV section as its item keys). Names must be distinct from one another and from the keys michi reserves (`totalCount`, `help`, `recovery`, `truncated`, `budget`, `sections`, `provenance`, `error`, `message`, `causes`). Any collision renders a `toon_validation_failed` (or `kv_validation_failed`) error naming the key, with `isError` set to `true` across text, JSON, and MCP surfaces.
- **Derived counts.** `count()` is `rows.len()` for `Toon`, `items.len()` for `Kv`, and the caller-supplied count for `Text`. `truncated()` is derived as `total() > count()`, so text and JSON cannot disagree about whether a section was cut.
- **Empty lists.** An empty `Toon` section renders `name: []` and `totalCount: 0` (or a larger caller-set total). An empty `Kv` section renders nothing unless a larger total is set.

Rendered, a two-section response lists sections in insertion order:

```text
symbols[2]{name,kind,file,line}:
  RetryPolicy,struct,src/retry/policy.rs,14
  RetryBudget,struct,src/retry/budget.rs,9
totalCount: 40
refs[1]{symbol,file,line}:
  RetryPolicy,src/http/client.rs,88
```

When two or more sections report a `totalCount` or have truncated cells, michi emits one merged root table after the last section (`totalCount[N]{section,total}:` and `truncated[N]{section,row,field,removed}:`) instead of repeating root keys.

## 2. Response-level budget report (`BudgetSummary`)

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BudgetSummary {
    pub max_tokens: Option<u64>,
    pub max_bytes: Option<u64>,
    pub max_items: Option<u64>,
    pub tokens_used: Option<u64>,
    pub bytes_used: Option<u64>,
    /// Whether the budget dropped something the sections cannot show (such as a whole omitted section).
    /// Rendered `truncated` is also true whenever any section of the response was cut.
    pub truncated: bool,
}

impl AgentResponse {
    /// Attach the response-level budget summary. A second call replaces the first.
    #[must_use]
    pub fn budget(self, b: BudgetSummary) -> Self;
}
```

Every ceiling and usage counter is `Option<u64>` so callers only populate what they measure (absent fields are omitted, never rendered as `null`). `u64` keeps JSON widths platform-independent.

Rendered after the last section as a `budget:` block, followed by a `sections[N]{name,returned,total,truncated}:` roll-up whenever the response has two or more sections:

```text
budget:
  tokensUsed: 7412
  bytesUsed: 31208
  maxTokens: 8000
  maxBytes: 2097152
  truncated: true
sections[2]{name,returned,total,truncated}:
  symbols,2,40,true
  refs,1,null,false
```

A single-section response omits the roll-up because its header and `totalCount` line already state the same numbers. michi derives every roll-up row directly from the response's sections at render time, so the roll-up always matches the sections above it. `total` follows the same rule as `totalCount` everywhere: the total when it exceeds the returned count, `0` for an empty list, or `null` otherwise.

michi renders a budget; it never computes or allocates one. Which items survive a budget stays in your application logic.

## 3. Provenance block (`ProvenanceBlock`, `ProvenanceEntry`)

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProvenanceBlock {
    /// Rendered in insertion order as `label: value` lines.
    pub entries: Vec<ProvenanceEntry>,
    /// Rendered last when present, as `fingerprint: <value>`.
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProvenanceEntry {
    pub label: String,
    pub value: String,
}

impl AgentResponse {
    /// Attach the provenance block this response was computed against. A second call replaces the first.
    #[must_use]
    pub fn provenance(self, p: ProvenanceBlock) -> Self;
}
```

Entries are named structs rather than tuples so JSON consumers have explicit `label` and `value` keys. Labels are preserved verbatim without case conversion, must be unique, and may not be `fingerprint` (reserved for `ProvenanceBlock::fingerprint`).

Rendered after `budget:`:

```text
provenance:
  analyzer: rust-analyzer@0.3.2
  observedAt: "1756950000000"
  precision: exact
  fingerprint: b3f1c0d2e4a58691
```

michi renders whatever labels and fingerprint the caller provides and assigns no domain meaning to them.

## 4. Per-operation batch outcomes (`PartialSuccess`)

`PartialSuccess` reports batch outcomes with each operation's original `index`, preserving the correspondence between input operations and rendered rows:

```rust
#[non_exhaustive]
pub struct CompletedOp { pub index: usize, pub operation: String }

#[non_exhaustive]
pub struct SkippedOp { pub index: usize, pub operation: String, pub reason: Option<String> }

#[non_exhaustive]
pub struct FailedOp {
    pub index: usize,
    pub operation: String,
    pub reason: String,
    pub recovery: Option<RecoveryHint>,
}

#[non_exhaustive]
pub struct PartialSuccess { /* private: completed, failed, skipped */ }

impl PartialSuccess {
    /// Fails with `DuplicateOpIndex` if any index appears more than once across the three lists.
    pub fn try_new(
        completed: Vec<CompletedOp>,
        failed: Vec<FailedOp>,
        skipped: Vec<SkippedOp>,
    ) -> Result<Self, DuplicateOpIndex>;
    pub fn completed(&self) -> &[CompletedOp];
    pub fn failed(&self) -> &[FailedOp];
    pub fn skipped(&self) -> &[SkippedOp];
    pub fn render(&self) -> String;
    pub fn exit_code(&self) -> i32; // 0 if no failures, 1 otherwise
}
```

`AgentResponse::partial_success(name, outcome)` appends the batch outcomes as a `Toon` section `name[N]{index,operation,status,reason}:` sorted by `index`, and merges failed operations' recovery hints into the response's single `recovery` table. A batch with data sections, per-op outcomes, budget, provenance, hints, and recovery therefore renders as one valid TOON document, one JSON object, and one MCP result:

```text
symbols[1]{name,kind}:
  RetryPolicy,struct
dependents[1]{name}:
  Client
totalCount: 3
ops[4]{index,operation,status,reason}:
  0,symbols,completed,null
  1,dependents,completed,null
  2,refs,failed,"symbol not found: RetryPolicy"
  3,search,skipped,budget_exhausted
budget:
  tokensUsed: 812
  maxTokens: 1000
  truncated: true
sections[3]{name,returned,total,truncated}:
  symbols,1,null,false
  dependents,1,3,true
  ops,4,null,false
provenance:
  analyzer: rust-analyzer
  fingerprint: abc123
help[1]: narrow the search query
recovery[1]{tool,params,reason}:
  search,"{\"query\":\"RetryPolicy\"}",null
```

If the call failed as a whole, attach a `DomainError` with `AgentResponse::error(err)` so the error block leads the response and `isError` is `true` on every surface.

## 5. `structured_content` and `outputSchema`

`AgentResponse::render(OutputFormat::Json)` and `AgentResponse::to_call_tool_result(StructuredContent::Include)` emit the same camelCase JSON envelope (with `Omit`, the result has no `structuredContent`; see [04](04-mcp-and-napi.md)):

```json
{
  "body": "...",
  "sections": [
    {
      "name": "symbols",
      "kind": "toon",
      "fields": ["name", "kind", "file", "line"],
      "rows": [["RetryPolicy", "struct", "src/retry/policy.rs", 14]],
      "returnedCount": 2,
      "totalCount": 40,
      "truncated": true
    }
  ],
  "budget": {
    "tokensUsed": 7412,
    "bytesUsed": 31208,
    "maxTokens": 8000,
    "truncated": true
  },
  "provenance": {
    "entries": [{ "label": "analyzer", "value": "rust-analyzer@0.3.2" }],
    "fingerprint": "b3f1c0d2e4a58691"
  },
  "hints": ["..."],
  "recovery": [],
  "isError": false
}
```

- `error`, `sections`, `budget`, and `provenance` appear only when set. A response with none of them emits `body`, `hints`, `recovery`, and `isError`.
- Rows in `sections` carry full, uncapped values even when text rendering truncates long cells with `truncate_cells_at`.
- `render(OutputFormat::Json)` is hand-built with zero extra runtime dependencies, so the default build emits the full JSON envelope without `serde_json`.
- Enabling the `schemars` feature implements `JsonSchema` (JSON Schema 2020-12) on `AgentResponse`, `BudgetSummary`, `ProvenanceBlock`, and `ProvenanceEntry`. MCP servers can publish `schemars::schema_for!(michi_core::AgentResponse)` as a tool's `outputSchema`. Note that `outputSchema` enters the model's context window at `tools/list` time, so declare it only on tools where structured validation justifies the token cost.

## Render flow

```mermaid
flowchart TB
    S1["Section — Toon"]
    S2["Section — Kv"]
    SN["Section — Text"]
    B["BudgetSummary"]
    P["ProvenanceBlock"]
    HR["hints / recovery"]
    E["DomainError"]

    S1 --> AR
    S2 --> AR
    SN --> AR
    B --> AR
    P --> AR
    HR --> AR
    E --> AR

    AR["AgentResponse — N sections"]

    AR -->|"render(OutputFormat::Text)"| text["error, sections in order, then budget:, provenance:, help[], recovery[]"]
    AR -->|"render(OutputFormat::Json)"| json["error, sections[], budget, provenance, hints, recovery, isError"]

    text --> block["ContentBlock { audience: [assistant] }"]
    human["human_content()"] --> ublock["ContentBlock { audience: [user] }"]

    block --> ctr["mcp::CallToolResult"]
    ublock --> ctr
    json --> ctr
    ctr --> wire["MCP tools/call JSON"]
```

## Design rules and scope boundaries

| Rule | Rationale |
| --- | --- |
| **Partial results over failing closed.** | Returning kept rows plus `totalCount` and a refinement hint lets an agent narrow its next call instead of guessing blind after an overflow error. |
| **No pagination cursors on tool results.** | MCP defines cursors for `tools/list`, not `tools/call` results. Truncation signals, totals, and refinement hints work across every MCP client. |
| **TOON for 5+ uniform rows; KV for single receipts.** | Below roughly five rows a tabular header adds overhead; `SectionBody` supports both so one response can mix them per section. |
| **TOON is render-only.** | Programmatic consumers read typed values from `structured_content`, never by parsing TOON back. |
| **Sections render in insertion order.** | Ordering is a caller policy; michi renders sections in the exact order they were added. |

**Out of scope:** `michi-core` is neither a batch executor nor a budget allocator. Scheduling, deduplication, and deciding which items survive a token or byte cap belong to your application (or `michi-pipeline` for async step execution). `michi-core` formats the decided outcome with no dependency beyond `compact_str`.
