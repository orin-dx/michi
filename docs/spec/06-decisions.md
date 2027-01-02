# Decisions

This file tracks open questions and API-shape rationale. Workspace-level decisions are indexed in [`docs/adr/`](../adr/README.md); current behavior is specified in the relevant API reference.

## Open questions

Tracked by what they block, not by sequence number — "Q1/Q2/Q3" reads too easily as calendar quarters, which these aren't.

### Resolved 2026-10-23 — TOON keeps retrieval accuracy

Measured on Claude Haiku, Sonnet and Opus 5.5 and OpenAI's GPT-6 Sol (94 questions × 5 formats × 3 repeats each): TOON is within noise of pretty and minified JSON, Markdown-KV and a Markdown table on every model, at the lowest token cost, so TOON stays the default for assistant-facing lists. Untested: Gemini and open-weight models, lists much longer than 100 rows, open-ended tasks. Details and limits are in the [research note](../research/toon-retrieval-accuracy.md).

### Open until two consumers agree — measurement-basis rendering

**Blocks:** a shared rendering primitive for measured and modeled values

ProjectAtlas distinguishes observed values, deterministic derivations, and modeled counterfactuals. Lumen may need the same distinction. This supports investigation, not a new Michi domain type.

First test whether the proposed `ProvenanceBlock` and ordinary section fields express this clearly; see [the envelope proposal](07-wisp-and-monokl-envelope.md). Add a `MeasurementBasis`/`Measured<T>` API only when two real consumers need the same wire contract and the design passes the five gates in `PRINCIPLES.md`. Michi renders the basis; callers decide whether a value is observed, derived, or modeled.

This question adds no production dependency. External telemetry or TOON crates remain evaluation/dev dependencies unless an implementation spec proves otherwise.

### Deferred to v2 — `cli` feature scope

**Blocks:** terminal-aware rendering

Reserved for terminal-aware rendering.

- If `--format toon` in a human terminal context should wrap long rows or colourize the header, this is where that lives — likely a `render_terminal()` variant consulting terminal width (`crossterm`) and applying ANSI colour to health signals and the type header.
- Out of scope for v1: michi v1 targets agent consumers only, not human-readable terminal output.

### Resolved at v0.1 — `AgentResponse` builder vs. standalone functions

Both.

- `AgentResponse`/`JsAgentResponse` is exported, along with `renderHints()`/`appendHints()`/`renderRecovery()`/`renderToon()`/`emptyState()`/`truncate()`.
- The low-level functions are exported _additively_, not instead of the builder — removing an already-shipped export is a breaking change with no upside.
- Rust-only consumers reach every primitive directly; TypeScript consumers get both the builder and the standalone functions.
- This also settled the chainable-builder question: `JsAgentResponse`'s setters return `undefined`, not `this` — see [04-mcp-and-napi.md](04-mcp-and-napi.md)'s "Chainable setters" section.

### Resolved at v0.1 — Recovery hint format

`RetryHint.params` uses `kv::KvValue`, an existing already-tested enum, instead of `serde_json::Value` — fixes the Rust-side type-loss concern without adding a dependency.

- **A related bug surfaced during this reconciliation and got fixed alongside it:** independent of which Rust-side type `params` used, `AgentResponse::render_json()`'s JSON _output_ was, for a time, stringifying every param value regardless of its `KvValue` variant (`{"seconds":"30"}` instead of `{"seconds":30}`) — which would have defeated the point of a typed enum entirely.
- `render_json()` now serializes `Int`/`Float`/`Bool` as native JSON literals, `Text` as a JSON string, `Missing` as `null`, so both the Rust-side and JSON-output representations carry real type information.
- Covered by tests in `crates/michi-core/src/response.rs` and `crates/michi-core/src/kv/mod.rs`.

---

## Why the API is shaped the way it is

This crate went through more than one draft. None of what follows is "the API used to be wrong" — it's the reasoning behind why the current shape won, in case a future change tempts you back toward an earlier idea that was already tried and rejected for a reason.

### `ToonOptions` bundles everything, not five positional arguments

- An early draft split `render_toon()`'s inputs across five positional parameters plus a small options struct holding only `max_cell_len`/`total_count`.
- The shipped version folds every input — `type_name`, `fields`, `rows`, `hints` included — into `ToonOptions` itself, taken by reference.
- One struct, one thing to construct.
- **Superseded in part** by "Resolved 2026-11-16 — Legacy removal and render performance": `hints`, `total_count` and `truncation_hint` left `ToonOptions`; it holds the list alone.

### `append_hints` mutates in place

- It takes `out: &mut String` and appends to it, rather than taking `body: &str` and returning a new `String`.
- That avoids an allocation-and-copy this crate removes everywhere it can — `recovery::append_recovery` follows the identical pattern.
- The content appended is the same either way; this is a signature choice, not a behavior change.

### `truncate()`/`truncate_inline()` take `hint: &str` as a parameter

- An early version hardcoded `"full=true"` for every call site.
- Every example in this spec happening to use that exact string doesn't mean every caller's actual escape-hatch flag is named that — taking it as a parameter costs nothing and removes an assumption michi has no business making.

### `error::DomainError` and `error::Error` are two types, not one

> Superseded 2026-11-16: `Error` and the `Result` alias are removed, and `class()` and `is_retryable()` moved onto `DomainError`. See "Invariants live behind private fields; `Error` is gone" below.

- An early draft called this type `AxiError` and made it the crate's entire error type.
- The shipped design splits it: `DomainError` is the pure data/render type — what [03-rust-api.md](03-rust-api.md) documents.
- `Error` is a `thiserror`-derived enum with a `Domain(DomainError)` variant alongside always-compiled `InvalidInput`/`NotFound` variants; the original intent was room for execution-layer variants (`Http`, `Timeout`, `StepFailed`) once the `pipeline` crate (Plan 2) landed.
- **That's not how it shipped.** `crates/michi-pipeline` defines its own `ExecutionError` enum (`Http`, `Timeout`, `Failed`, `CircuitOpen`, `StepFailed`, `Cancelled`, `Interrupted`, `AmbiguousOutcome`, `Panicked`, and since 0.6 `DeadlinePassed`; plan validation has its own `PlanError` since the 2026-10-21 redesign) rather than adding variants to `michi_core::Error`. `impl From<ExecutionError> for DomainError` converts at the boundary instead. `michi_core::Error` itself still has only `InvalidInput`/`NotFound`/`Domain` — verified against current source, not extended. This keeps `michi-pipeline`'s error surface independently versioned alongside the crate it belongs to, consistent with the "independent release cadence" rationale above, rather than coupling it back into `michi-core`.

### `idempotency::already_done()` only checks — it doesn't render

> Superseded in 0.12: both functions are gone. See "One render path per outcome" below.

- An early draft had one function do both.
- michi owns no persistence layer, so it has no way to know on its own whether an operation already happened — only your store does.
- Splitting check from render is the honest shape: `already_done()` takes what your lookup found and classifies it; `render_already_done()` renders regardless of how you detected the no-op.

### `IdempotencyKey::new()` takes one pre-combined string, not `(operation, stable_input)`

- A caller that wants an operation-name-plus-input key builds it themselves (`format!("{operation}:{stable_input}")`) before calling `new`, or uses `from_hash` for the hashed variant.
- `from_hash` uses FNV-1a, not SHA-256 — idempotency keys need stability and low collision, not cryptographic security.
- This crate has no `sha2` dependency at all today — it was removed along with the rest of the unused `cache` feature (see the crate-boundary entry below).

### `RetryConfig`'s `jitter_factor: f64`, not `jitter: bool`

- `f64` supports partial jitter, not just full-jitter-or-none — strictly more capable at the same call-site cost.
- **This was also the subject of an adversarially-found bug:** jitter could previously exceed `max_delay`, since nothing capped the jittered result against it. Fixed now.
- `next_retry_delay`'s four-parameter signature (`config`, `attempt`, `jitter_seed`, `retry_after`) reflects that fix plus the `retry_after` integration.
- It returns `Option<Duration>`, not a bare `Duration`, so a caller can tell "one more attempt, with this delay" apart from "retries exhausted."

### `StatusResponse.tool_name`/`.description` are `String`, not `&'static str`

A tool's name and description are runtime-computed at every real call site this crate has been used from — often built from config or a manifest. `&'static str` would force every caller to hardcode a literal or leak an allocation just to satisfy the lifetime.

### `OutputFormat` has two variants, not three

- An early draft had a three-way `Toon`/`Kv`/`Json` split.
- The shipped design decides TOON-vs-KV by which of `.items()`/`.kv_items()` was called (see `target` in [03-rust-api.md](03-rust-api.md)'s `response` section), not by a value passed to `render()` — so `OutputFormat` only needs to select text vs. JSON.

### A multi-section envelope on `AgentResponse`, not a second response type

Wisp's briefings and monokl's batch `QueryResponse` both need one tool result to carry several named sections, one budget report, and one provenance record. `AgentResponse` holds one body: `RenderTarget` is `Unset | Toon | Kv`, `items()`/`kv_items()` set it, and `render()` dispatches on whichever ran last — so a ten-section response silently keeps one. Full design in [07-wisp-and-monokl-envelope.md](07-wisp-and-monokl-envelope.md); the reasoning for the three choices that could have gone otherwise:

- **Sections extend `AgentResponse` rather than arriving as a parallel `BatchResponse` type.** A second response type would duplicate hints, recovery, audience routing, `human_content`, and the whole `to_call_tool_result()` path, and would leave every consumer choosing between two builders on a distinction (one section or several) they often learn only at render time. `items()`/`kv_items()` stay as one-section sugar over the same storage, and a zero- or one-section response renders byte-for-byte as it does today — the existing `insta` snapshots are the test, so multi-section support is a minor bump, not a major one. Widening `PartialSuccess`'s `completed`/`skipped` from `Vec<String>` to index-bearing `OpRef` **is** a major bump, since `completed[2]:` becomes `completed[2]{index,operation}:` and rendered output differs. Taken now because there is no published consumer to break; taken at all because `Vec<String>` cannot express `results[i]` ↔ `ops[i]`, and that correspondence is the whole point of a batch response.
- **The budget and provenance slots take michi's own `BudgetSummary` and `ProvenanceBlock`; michi depends on `wisp-contracts` not at all.** An earlier version of this decision imported `BudgetReport` and `Provenance` from that crate behind an optional `contracts` feature. michi publishes to crates.io before Wisp does, so it cannot name a crate that is not published yet, and an optional dependency still has to resolve — a feature gate does not fix a publish-ordering problem. The vocabulary argument survives untouched for the two repositories it was written for: Wisp and monokl must agree on what a `Provenance` _means_, and third-party harness plugins that cannot link AGPL code have to parse it, which is why that crate is permissively licensed. What a renderer needs is smaller — the numbers and labels a `budget:` or `provenance:` block puts on the page — so michi defines that shape itself. The conversion from the contracts types lives in the consumer, `wisp-output` for Wisp and `monokl-agent` for monokl's CLI, never here. No feature flag either way: these types add no dependency, so gate 2's zero-dep default has nothing to gate. Sections are the same — built from types michi already owns.
- **Never fail closed on overflow — written down here so no future primitive regresses to it.** Serena's `find_symbol` returns _no content_ once `max_answer_chars` is exceeded; the agent is left to guess a narrower query knowing nothing about what it missed. Every michi overflow path does the opposite: partial results, `returned_count`/`total_count`, and a hint naming the refinement. This is also why the envelope carries no pagination cursor — MCP defines `cursor`/`nextCursor` only for list operations, `tools/call` results have no cursor field, and the 2026-07-28 release candidate does not add one, so a cursor here would be a private convention no client honors.

### `AgentResponse` has no `unsafe impl Send`/`Sync`

- Every field is an owned, non-interior-mutable type (`String`, `Vec`, `Option<usize>`, `bool`, ...), so `Send`/`Sync` already hold through Rust's automatic derivation.
- An explicit `unsafe impl` would be both redundant and a violation of this crate's own "no `unsafe` outside the NAPI boundary" rule.

### `napi` v3 with the `napi6` feature, not v2 with `napi4`

- `napi4` was, at the time, the lowest level exposing `ThreadsafeFunction` and the async support napi-rs needs, with Node.js 12 as the floor.
- The move to v3/`napi6` happened because v3 dropped the old Docker-image cross-compilation requirement — not because michi needed any new capability.
- Its exports are synchronous either way; the choice is entirely about build tooling.

### `content[0]` is TOON/KV text, not a JSON mirror of `structured_content`

- The MCP spec says a tool returning `structuredContent` _should also_ mirror that same data as serialized JSON in a text block, for clients that don't read `structuredContent` yet.
- michi doesn't do this literally — `content[0].text` comes from `render_toon()`/`render_kv()`, never from JSON-stringifying `structured_content`.
- Complying with the letter of that guidance would mean putting verbose JSON in the primary agent-facing block, which defeats the entire reason TOON exists — token efficiency is michi's whole premise, and JSON is never the token-cheaper option for list data (see [02-toon-format.md](02-toon-format.md)).
- The two representations already carry the same underlying data, both built from the same `AgentResponse` — just shaped for different audiences: TOON for the model to read, JSON for a client to parse programmatically.
- That's a deliberate deviation from the spec's backwards-compatibility recommendation, made with eyes open, not an oversight.

### `Audience` lives in its own module, not inside `mcp.rs`

- It was originally defined in `mcp.rs` because MCP was its first consumer, but the concept itself was never MCP-specific — `render_for()`/`has_human_content()` use it for CLI output selection with no MCP involvement at all.
- Moved to its own module (`crates/michi-core/src/audience.rs`) once it had a second real consumer, rather than left in a module named after the first one.

### `render_for(Audience::User)` falls back to agent rendering instead of returning `None` or an empty string

- The alternative — an `Option<String>`-returning method — would be more strictly honest about "did you actually get human content," but would force every caller into `Option`-handling ceremony even in the common case of just wanting text to print.
- **The resolution:** keep `render_for` returning a plain `String` (matching `render_toon()`/`render_kv()`'s existing family), but add `has_human_content()` as a separate, cheap predicate.
- A caller who's downstream of wherever the response was built (a generic renderer that only knows the audience, not how the response was constructed) can check first, without forcing the common case to handle a case it usually doesn't need to think about.

### Evidence for `render_for` is real but thinner than `help[]` hints had

- Dual-mode CLI output (agent vs. human, or some analogous split) is a well-established pattern across the broader CLI ecosystem generally, but this session's own studied consumers only partially confirm it: monokl's `output.rs` does TTY-detected dual-mode output today, but between two JSON renderings (pretty vs. compact), not genuinely human-prose-vs-agent-TOON.
- Built anyway, since the design costs almost nothing — no new dependency, reuses the existing `Audience` type, roughly 20 lines total.
- Worth being explicit that this one is a bet on a well-precedented general pattern, not a fully validated one, unlike hints clearing 4-for-4 across every studied tool.

### A separate crate is justified by dependency weight and coupling, not just "this is a distinct feature"

The decision rule, for this crate and future ones like it — split into a separate crate when:

1. It pulls in dependencies heavy/opinionated enough that Cargo's feature-unification model would genuinely surprise a consumer of the default build who never asked for them — the strongest signal here, since michi's entire identity is "zero-dep by default" in a way most crates don't promise as centrally.
2. It has low coupling to the core crate's internals, reaching it only through the public API.
3. It would benefit from an independent release cadence rather than forcing version bumps on the stable core.

Criterion (3) is amended by "Resolved 2026-10-21 — Two crates, one version" below: a separate crate still versions in lockstep with the rest of michi until it is a deliberately stable interface.

A dependency stays a _feature_, not a crate, when it's low-consequence even if unified in accidentally (`serde`'s derives — most Rust consumers already have `serde` somewhere) or would just create combinatorial Cargo.toml complexity with no real benefit.

**Applied to Plan 2:**

- `pipeline` (the executor) becomes its own crate — heavy dependency (tokio), clean boundary (operates only on the already-public `Pipeline` data type), independent maturity. **Shipped as designed**: `crates/michi-pipeline`, depending on `michi-core` + `tokio`, not re-exported through `michi-core`. It has since added `tokio-util` ("Pipeline execution redesign") and `michi-graph` ("michi-graph: an MIT leaf crate").
- The async halves of `resilience` (`CircuitBreaker`, the retry wrapper) fold _into_ that same crate rather than becoming a fourth crate of their own — they exist specifically to wrap pipeline step execution and have no independent use case, so criterion (2) fails for splitting them out further. **Shipped as designed**: `CircuitBreaker` lives in `michi-pipeline` itself, not a separate crate; `michi_core::resilience` holds only the sync retry-delay math both `michi-pipeline` and NAPI callers share.
- `fuzzy` and `cache` each become their own crate, downstream of `pipeline` — the intended coupling is a `Resolution<T>`-shaped type used in pipeline-step context, so `fuzzy` implies `pipeline` by design. Verified against current source: neither `Resolution<T>` nor any `fuzzy`/`cache` code exists yet anywhere in this workspace — this remains a forward design intent, not a shipped fact.
- `cli` becomes its own crate too — a genuinely different kind of consumer (a terminal, not an agent) with no coupling to pipeline internals beyond calling into it like any other dependent would. Also not yet built.

None of this is scaffolded ahead of time. A crate gets created in the same work that writes its first real implementation, not before — an empty crate sitting in the workspace is the identical ambiguity problem the deleted `pipeline`/`sink`/`resilience` stub files caused, just moved up one level of granularity.

### Durable starts run off the scheduler task

`DurableObserver::record_start` used to run inline in the scheduler's dispatch loop, so N parallel steps started one save after another. Measured (`crates/michi-pipeline/tests/durable_latency.rs`): 8 parallel steps, a 100 ms blocking save each, current-thread runtime: 830 ms before, 114 ms after. On a current-thread runtime the inline save also froze every other step's timers and cancellation for its whole duration.

- **Change:** the save runs in `spawn_blocking`, awaited at the top of the step's own task (after the cancelled check, before the breaker and the first attempt). The guarantee is unchanged: a step's effect runs only after its own `record_start` returned `Ok`; `Err` or a panic ends it `NotRun(StartNotRecorded)` (not invoked, no start time), and a panic still counts in `observer_panics`.
- **Trade-offs:** `record_start` is now called concurrently, from blocking-pool threads, in no fixed order across steps that start together (a step's start still precedes its finish, and a dependent's start still follows its prerequisite's finish). A step now takes its concurrency slot and counts toward the parallelism cap while its save is in flight. If the run is dropped mid-save, the save still completes; the marker then shows the step `Running` on resume, which is held, never re-run unverified.
- **Re-check after the save:** the run can change while a save is in flight, so the step checks its cancellation token again once the save returns `Ok`, before admission, and ends `Skipped(Cancelled)` exactly as a pre-start cancel does (otherwise the attempt would start, be interrupted after the grace period, and a non-idempotent step would end `OutcomeUnknown` and be held on resume). A deadline group's window opens at dispatch, before the save, so save time counts against the window (it used to open after the first step's save). Opening it after the save would need the task to report back to the scheduler, and steps dispatched in the meantime would have no end to honour; instead a step whose window ended during its save ends `Failed` with `DeadlinePassed` without being invoked, the same as a step dispatched into a closed window. Pinned by `crates/michi-pipeline/tests/durable_start_races.rs`. (Superseded 2026-12-28: both now end `NotRun(DeadlinePassed)`; see "Resolved 2026-12-28 — Pre-1.0 API unification" below.)
- **Not changed:** `on_step_started` (non-durable) and `on_step_finished` still run inline and are documented as "keep it quick": they cannot gate a step, and the finish event must be delivered in completion order. Moving them off-task would reorder the log callers rebuild records from.

---

## Implementation notes

### `IdempotencyKey::from_hash` needs deterministic input

For the key to be canonical across calls with the same logical input, the bytes you hash must be produced deterministically:

- **Maps and structs:** sort keys before serializing. `serde_json::to_vec` on a `HashMap` produces non-deterministic key order — use `BTreeMap` or a sorted intermediate representation.
- **Floats:** avoid them in idempotency keys; representation varies by architecture. Round to a fixed decimal or convert to integers.
- **Timestamps:** exclude request-time fields (`created_at`, `request_id`) unless you actually want a per-request key rather than a per-operation one.

`from_hash` takes raw `&[u8]` — michi has no opinion on how you produce those bytes, and doesn't itself depend on `serde_json`. The example below uses it only because JSON is a common choice for callers already producing it elsewhere; any deterministic serialization works equally well as long as it follows the rules above.

```rust
// Correct: BTreeMap serialises with sorted keys
let mut params: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
params.insert("project", json!("PROJ"));
params.insert("type",    json!("Task"));
let key = IdempotencyKey::from_hash("create_item", &serde_json::to_vec(&params)?);

// Incorrect: HashMap key order is non-deterministic
let params: HashMap<&str, _> = /* ... */;
let key = IdempotencyKey::from_hash("create_item", &serde_json::to_vec(&params)?);
// ^ same logical input may produce a different key on different calls
```

### Why `is_retryable_status()` excludes 500

The default retryable set is `{ 429, 502, 503, 504 }`.

- 429 and the 50x gateway errors represent transient conditions — rate limits, upstream unavailability — where the same request will likely succeed after a delay.
- 500 represents a server-side bug: retrying without changing anything reproduces the same 500, and for write operations, may duplicate side effects if the server processed the request before erroring.
- Callers that genuinely need to retry 500s (some APIs use it for transient conditions) can layer their own predicate on top:

```rust
// Default: 429, 502, 503, 504 only
if is_retryable_status(status) { ... }

// Custom: caller adds 500 for a specific API known to use it transiently
let retryable = is_retryable_status(status) || status == 500;
```

### `render_hints_only()` — the three-surface seam

Supports MCP frameworks implementing a three-surface pattern:

- One content block for the agent (`audience: ["assistant"]`).
- One for display (`audience: ["user"]`).
- A `structuredContent` payload for client tooling.

The display body is rendered by the framework's own Markdown/rich-text layer; the agent-facing block combines TOON output with a `help[]` trailer. Without `render_hints_only()`, framework code that's already rendered a display body would need to reconstruct an entire `AgentResponse` just to get a formatted `help[]` block to append.

```typescript
// Example: MCP framework TypeScript (simplified)
function assembleToolResult(opts: RespondOpts): ToolResult {
  const userBody = renderDisplayMarkdown(opts.body); // display surface → audience:["user"]
  const hintsBlock = michi.renderHintsOnly(opts.hints); // michi → append to assistant body
  const assistantBody =
    opts.assistant ?? // caller-provided TOON
    userBody + "\n" + hintsBlock; // fallback: display body + hints

  return {
    content: [
      {
        type: "text",
        text: assistantBody,
        annotations: { audience: ["assistant"], priority: 1.0 },
      },
      {
        type: "text",
        text: userBody,
        annotations: { audience: ["user"], priority: 0.5 },
      },
    ],
    structuredContent: opts.structured ?? null,
  };
}
```

### `parse_retry_after()` format details

Accepts `delay-seconds` and every HTTP-date form RFC 9110 §5.6.7 requires recipients to accept (updated 2026-10-21; it used to accept only IMF-fixdate):

| Form | Example | Notes |
| --- | --- | --- |
| Integer seconds | `"120"` | ASCII digits only, no sign |
| IMF-fixdate | `"Wed, 21 Oct 2026 07:28:00 GMT"` | Absolute datetime, GMT |
| RFC 850 (obsolete) | `"Wednesday, 21-Oct-26 07:28:00 GMT"` | Two-digit year: at most 50 years ahead of now |
| asctime (obsolete) | `"Wed Oct 21 07:28:00 2026"` | No zone; read as GMT |

- Digit fields are fixed width (`2DIGIT` day and time fields, `4DIGIT` year; asctime's day may be one digit after a space): `8:9:7` or `+8:+9:+7` is malformed. delay-seconds has no upper bound in RFC 9110 §10.2.3, so a value past `u64::MAX` seconds saturates there instead of being rejected.
- Returns `None` for anything malformed — callers should treat that as "use backoff only" and call `next_retry_delay()` with `retry_after: None`.
- Doesn't validate that an HTTP-date is in the future: a past date (clock skew, a bug), including one before 1970, is a zero delay. `next_retry_delay()` never returns less than its exponential backoff (`config.base_delay * 2^attempt`, capped at `max_delay`), so no extra handling is needed at the call site.

### `render_toon()`'s capacity estimate

A heuristic, not a hard bound:

```
capacity = 60 + row_count × (field_count × 12 + 10)
```

- The `60` covers the type name, bracketed count, and brace-wrapped field list.
- `× 12 + 10` per row estimates a typical short cell (an id, a short title fragment, a state word) plus its delimiter.
- Hints are not counted: the `help[]` block and `truncated` block append after the list and may grow the buffer once.
- The estimate intentionally runs slightly high so the common case never reallocates — a wildly under-estimated row (very long untruncated cells) may trigger one reallocation, acceptable since `max_cell_len` truncation caps the realistic upper bound.
- None of these are configurable — they're tuning constants, not part of the public contract.

### `outputSchema` is in the LLM context; `structuredContent` isn't

Matters for token budget planning in MCP servers using progressive disclosure or deferred tool loading.

- `outputSchema` on a tool definition is part of the `tools/list` response — it _is_ injected into the context window at session start alongside `inputSchema`, adding roughly +15% on the schema component (an approximate, workload-dependent figure).
- It's a one-time cost that amortizes across the session.
- `structuredContent` in a tool result is client-consumed only and never enters the context window.

This matters for deferred tool loading specifically: adding `outputSchema` to tools that aren't loaded yet adds schema tokens before those tools are even called, defeating the point of deferral.

- Only define `outputSchema` on always-loaded tools, or exclude it from `tools/list` for deferred ones and supply it only when the tool is actually invoked.
- If your MCP framework auto-registers `outputSchema` from tool definitions, make sure it respects that boundary.

### Build-time P4 — pre-computed aggregates at CI time

AXI Principle 4 usually gets discussed as a runtime convention: always return `totalCount`, pre-filter before responding, summarize instead of dumping raw data. The same principle applies at build time, and that's where the bigger wins are.

The pattern: any deterministic computation a tool needs repeatedly is a candidate for pre-computing in CI instead of running it per request.

**Canonical example — a design system component library.** At build time, a bundler plugin scans every component's definitions, resolves references, and writes a static lookup index shipped with the MCP server package. When an agent calls `searchComponents()`, the handler reads that static structure — no scanning, no resolution, no index construction per request. The agent pays zero turn cost for the computation; the CI pipeline pays it once.

| Computation | Runtime | Build time |
| --- | --- | --- |
| Filtering by user input | ✓ | — |
| Counting available items | Runtime (`totalCount` field) | Build time (pre-count, embed in manifest) |
| Resolving references between definitions | — | ✓ (bundler plugin) |
| Indexing for search / BM25 | — | ✓ (write index to disk at build) |
| Building dependency graphs | — | ✓ (static graph serialised to JSON) |
| Generating tool output schemas | — | ✓ (schema library `toJsonSchema()` at registration) |

This is a design decision, not a code pattern — it shows up during architecture planning, not implementation. Ask: does this computation change per request, or is it stable across many requests? Stable computation belongs at build time.

### Resolved at v0.1 — Cargo workspace crate splitting

> Superseded by "Resolved 2026-10-21 — Two crates, one version" below.

`michi` was split into standalone Layer 1 & 2 workspace crates (`crates/michi-truncate`, `crates/michi-resilience`, `crates/michi-toon`, `crates/michi-core`) with `michi` as a unified facade.

- **Why:** Downstream tools that only require char-boundary string truncation or backoff math can depend on `michi-truncate` or `michi-resilience` with zero transitive dependencies.
- **Facade Crate:** `michi` re-exports all primitives so existing Rust callers have zero breaking changes.

### Resolved at v0.1 — Small-String Optimization (`compact_str`)

`Value::Str` in `michi_core::toon` (originally `michi-toon`) uses `compact_str::CompactString` instead of heap `String`.

- **Why:** Up to 24-byte cell strings (IDs, status codes, field names) are stored on the stack without heap allocation (`malloc`), eliminating up to 90% of allocations during TOON list rendering.

### Resolved 2026-09-04 — License changed from AGPL-3.0-or-later to FSL-1.1-MIT

`michi`'s declared license (`Cargo.toml`, `package.json`, `LICENSE`, `README.md`) moved from `AGPL-3.0-or-later` to `FSL-1.1-MIT`.

- **Why:** Suite consistency — Lumen and Wisp's upper layers are both `FSL-1.1-MIT`, and an AGPL michi sitting underneath an FSL Wisp created a real redistribution conflict: FSL code cannot link AGPL code. Relicensing removes that conflict rather than working around it. FSL is also adoptable in environments that ban AGPL outright, and converts to MIT two years after each release, which AGPL never does.
- **No permissive-core crate is designated yet.** Unlike Lumen, which splits a permissive Layer 1/1.5 from an FSL Layer 2/2.5/4, michi has no crate carved out as permissive today — every crate in the workspace is `FSL-1.1-MIT`. If a permissive core is designated later, Lumen's `deny.toml` containment pattern (banning the FSL crate from the permissive crate's dependency graph) is the model to follow. **Superseded** by "michi-graph: an MIT leaf crate" below: `michi-graph` is MIT, and CI checks its dependency licenses with `cargo metadata` instead of `deny.toml`.

### Resolved 2026-10-21 — Two crates, one version

Before the first crates.io publish, the four sync crates (`michi-truncate`, `michi-resilience`, `michi-toon`, `michi-core`) and the `michi` facade merged into a single crate, `michi-core`, with `toon`, `truncate`, and `resilience` as modules. `michi-pipeline` stays a separate crate. Every package (`michi-core`, `michi-pipeline`, and the `@orin-dx/michi` npm package built from `packages/michi-node`) versions in lockstep through a Callisto `[[fixed-group]]` named `michi`. A third published crate, `michi-graph`, joined the group in 0.5 ("michi-graph: an MIT leaf crate" below).

- **Why one sync crate:** separate crates only contain breaking changes when they version independently, and michi's parts all change at the same fast pre-1.0 pace. Independent versions bought release overhead (cascading bumps across crates on every change) without protecting any consumer.
- **Build time was not a reason to split:** in a measured clean release build, michi's own crates took about 1.9s of a 3.96s total.
- **Why `michi-pipeline` stays separate:** the existing dependency-weight rule in "A separate crate is justified by dependency weight and coupling" still applies — it pulls in Tokio, which the default build must not. It depends on `michi-core` through an exact `=` version pin so a mixed set never resolves.
- **When a part splits out again:** only for a heavy dependency, or once it becomes a deliberately stable interface worth versioning on its own. It is then re-exported from `michi-core`, so consumers see no change.
- **Why no facade:** `michi` on crates.io is taken by an unrelated project, so the published names are `michi-core` and `michi-pipeline` (and, since 0.5, `michi-graph`). Consumers who want `use michi::...` rename the dependency: `michi = { package = "michi-core", version = "0.3" }`.

### Resolved 2026-10-21 — Validation failures are errors on every surface

`PRINCIPLES.md` said every `render*()` returns `String` and always succeeds, while `render_toon()` returns `Result` and `AgentResponse` turned a validation failure into an `error: toon_validation_failed` body with `isError: false`. A client checking `isError` read an error as a success.

- **Decision:** input that can always be made safe is sanitized and rendered infallibly. Input whose shape can be wrong (row length against fields, structural characters in header names) is validated, and the free functions return `Result`. `AgentResponse` still always produces a response, but a validation failure now sets the error flag on the text body, the JSON `isError` and MCP `isError`, and `AgentResponse::is_error()` reports it.
- **No `debug_assert!` fallback:** debug and release builds behave the same. The old principle asked for one; the code already bans it in the TOON renderer.

### Resolved 2026-10-21 — Line breaks in caller text are escaped, never passed through or dropped

Several line-based renderers (hints, empty-state names, error messages, recovery tool/reason/parameter keys, KV keys, already-done fields, partial-success ids) wrote CR/LF raw, so a value such as `x\nstatus: failed` produced a second, fake `status:` line. Others (KV values, status fields, TOON cells) stripped them, silently changing the data.

- **Decision:** every renderer writes CR and LF in caller text as the two-character escapes `\r` and `\n`. Nothing starts a new line and nothing is dropped.
- **TOON cells:** a value with a line break is quoted and the escapes go inside the quotes, alongside `\"` and `\\`, so cells round-trip exactly. Quoted backslashes are now doubled; before, `C:\src\a,b` parsed back as `C:srca,b`, and a value ending in `\` escaped its closing quote and merged two cells.
- **TOON hints:** only line breaks are escaped; ordinary punctuation such as `,` and `{` is kept rather than replaced with `_`. Header tokens still replace structural characters, since the header has no escape syntax.
- **Ambiguity accepted:** outside quoted TOON cells there is no escape for the backslash itself, so caller text that already contains the characters `\n` reads the same as an escaped line break. These blocks have no parser contract, and readability for agents wins.

### Resolved 2026-10-21 — Integers keep their exact digits

`Value::from(u64)` clamped values above `i64::MAX` to `9223372036854775807`, and serde `list()` rounded them through `f64` (`18446744073709552000`). Neither is faithful for IDs, hashes or counters.

- **Decision:** values above `i64::MAX` become `Value::Str` holding the exact decimal digits, which render the same as an integer cell. `usize` follows `u64`.

### Resolved 2026-10-21 — `toon::list()` headers are the union of every item's fields

`list()` took its columns from the first item only, so a field skipped on row one (`#[serde(skip_serializing_if = "Option::is_none")]`) vanished from every row.

- **Decision:** the header lists every field any item serialized, in first-seen order, and rows missing a field get an empty cell. Rejecting differing schemas was the alternative; it would make an ordinary optional field an error.

### Resolved 2026-10-21 — Schemas and serde describe the wire form

The `schemars` schemas for `ContentBlock` and `CallToolResult` were derived from the Rust structs (`is_error`, string `structured_content`, top-level `audience`) while serde emitted the MCP wire form (`isError`, parsed JSON `structuredContent`, `annotations.audience`). `RecoveryHint` serialized `params` as `[key, {"Text": ...}]` pairs and an absent reason as `null`, while the hand-built structured companions wrote a `params` object of plain values and omitted the reason.

- **Decision:** each type's schema is the schema of the private wire type serde actually emits, and `RecoveryHint` serializes through a wire type that reuses the companions' value writer, so serde, schema and companion are one shape. Tests compare generated schemas and serde output against real serialized values.
- **`schemars` enables `serde`:** a schema of the wire form needs the wire types, which only exist with `serde`.
- **Deserializing `RecoveryHint` is exact or fails:** strings, booleans, `null`, integers in `i64` and floats (with the decimal places needed to reproduce the value, so `1e-6` stays `0.000001`) are accepted; arrays, objects and integers outside `i64` are rejected with an error naming the parameter, never rewritten. The schema restricts parameter values to those scalar types. A `Duration` parameter serializes as a string such as `"1.5s"` and reads back as `Text`.
- **`ContentBlock` is text-only:** a wire block whose `type` is anything but `"text"` fails to deserialize instead of becoming a text block, and the schema advertises only `"text"`.
- **`compact_str/serde` follows michi's `serde` feature:** the default build no longer pulls in serde through `compact_str`.

### Resolved 2026-10-21 — `michi-pipeline` retry and breaker semantics

- **One replay rule, internal and outward.** Every failed attempt is classified by whether it could have taken effect, and the same classification decides whether `CircuitBreaker::call` re-invokes the step and whether the returned error tells an outer caller that replay is safe (`ExecutionError::is_retryable()`, `DomainError.retryable`).
  - **Not executed:** circuit open, cancelled. The step never ran; safe to try again.
  - **Rejected:** HTTP 429 or 503, or `Failed { retryable: true }`. The server (or the step) says the request was not processed. Retried per the retry policy for every step.
  - **Ambiguous:** a timeout (the breaker's own or step-returned, also inside `StepFailed`), HTTP 502 or 504. The attempt may have committed. Re-invoked only if `Step::is_idempotent()` is `true` (default `false`; `FnStep::idempotent()` for closures).
  - **Definitive:** everything else (other 4xx, 500, `Failed { retryable: false }`). Not retried.
  - **Superseded in part** by "Resolved 2026-10-21 — Two facts per failure: effect, precheck and durable starts" below: `Definitive` is split by effect, and HTTP 500 and `failed(..)` no longer count as safe to re-run.
- **Outward guidance:** when a non-idempotent step ends in an ambiguous outcome, the breaker returns `ExecutionError::AmbiguousOutcome { source }`. It is not retryable, and its `DomainError` keeps the inner code, drops `retry_after`, and tells the agent to verify whether the operation completed before retrying. An idempotent step's ambiguous outcome is returned bare and stays retryable. A wrapper variant beats a `replay_safe` field because steps build `Http`/`Timeout` themselves and cannot know their own replay safety; only the breaker, which holds the step, can.
- **Contract on steps:** 429 and 503 mean "not processed" and are retried even for a non-idempotent step, so a step that may have committed its side effect must not report them. It reports 502, 504, a timeout or a non-retryable error instead.
- **Why 502/504 are ambiguous:** a gateway error means an upstream may have received and applied the request before the proxy gave up (RFC 9110 §9.2.2: clients should not automatically retry non-idempotent requests). 429/503 are explicit refusals.
- **Duplicate ids and run state:** both `execute_pipeline` and `execute_pipeline_parallel` reject duplicate ids with `DuplicateStepId` before running anything. Each sequential run resets every status to `Pending`, and every step after a failure, or not started at cancellation, is `Skipped`. IDs stay caller-chosen and readable rather than generated UUIDs: agents read them and copy them into dependency edges and recovery calls, and a UUID costs about 20 tokens without telling an agent anything.
- **Open:** a `StepFailed` describes only the failed step's replay safety; replaying a whole pipeline re-runs steps that already completed. Resume-from-failure, binding runners to step ids instead of list position, and `StepStatus` variants that tell "not run (circuit open / cancelled / prerequisite failed)" apart from "ran and failed" are pending a decision. **Superseded** by "Resolved 2026-10-21 — Pipeline execution redesign" below, which also replaces the `execute_pipeline`/`execute_pipeline_parallel` run-state rules in the bullet above.
- **Breaker state:** phase, probe ownership and failure count are one mutex-guarded state machine with a generation counter. An outcome from a call admitted under an earlier generation is ignored: it cannot reopen a recovered breaker, extend the open window, or reset the failure count. Some breakers (resilience4j) still count late results; michi deliberately does not.
- **Cycle detection** is iterative, so a 100,000-node graph no longer overflows the stack.

### Resolved 2026-10-21 — Pipeline execution redesign

`michi-pipeline`'s positional executors (`execute_pipeline`, `execute_pipeline_parallel`, `StepDependencies`) are replaced by a validated `Plan`, one scheduler, a returned `RunRecord` and `resume`. The research behind it is [`docs/research/pipeline-design.md`](../research/pipeline-design.md); its nine ranked changes were approved and all are adopted. The API is [08-pipeline-execution.md](08-pipeline-execution.md). Unpublished, so the old API is removed without deprecation.

- **Identity:** `StepId` and `RunId` are caller-chosen slugs (1 to 64 ASCII letters, digits, `_`, `-`, `.`, no `:`), so agents can read and echo them and `run_id:step_id` is an unambiguous idempotency key. Display names are separate and may repeat. Rejecting an empty id deviates from `PRINCIPLES.md`'s "empty strings are accepted everywhere": an id is an identity, not display text. `RunId::unique` avoids a `uuid` dependency.
- **Definition vs run:** an immutable `Plan` is validated once, reporting every violation, and an invalid plan is an `Err` before anything runs. A run returns a `#[must_use]` `RunRecord` with private fields instead of mutating `Pipeline`. The plan fingerprint (FNV-1a over ids and dependencies, order-independent) binds a record to its plan for resume, since closures cannot be hashed.
- **Status model:** `StepStatus` gains `Running`, `CompletedEarlier`, `OutcomeUnknown(cause)`, `Skipped(reason)`, `NotRun(reason)` and `Panicked`, each mapping to one recovery verb. `Skipped(Cancelled)` means cancelled before taking effect; a step dropped mid-flight is ambiguous. `RunOutcome` is `Succeeded` only if every step succeeded; otherwise `OutcomeUnknown` outranks `Cancelled`, which outranks `Failed`, because verifying comes before resuming. Root causes are separated from consequential skips. `Pipeline::render` gains a `reason` column (`null` when there is none) rather than folding the reason into the status label, so the status vocabulary stays small.
- **Replay:** the four-way rule above is kept and extended to cancellation (`ExecutionError::Interrupted` is ambiguous), timeouts and resume. `Step::is_idempotent() -> bool` becomes `Step::replay() -> Replay`. An ambiguous outcome of a non-idempotent step ends `OutcomeUnknown` and is never replayed automatically; an idempotent step's ends `Failed`, which resume re-runs. A step-returned `CircuitOpen` is still retried after its `retry_after`; the executor's own open breaker ends the step `NotRun` without retry.
- **Resume:** a separate `resume()` runs under the record's `RunId` (keys stay stable), refuses a fingerprint mismatch, never re-runs completed steps, re-runs failed, skipped, not-run and pending ones, and re-runs `OutcomeUnknown`, `Panicked` or `Running` steps only if idempotent or verified by the caller (`Verification::Applied` / `NotApplied`). Treating a panic and a crash-time `Running` as ambiguous goes beyond the report's list, for the same reason as a timeout: the effect may have happened. Documented as at least once per step and not incremental recomputation; exactly-once needs a deduplicating downstream.
- **Scheduling:** one loop on a call-owned `JoinSet` with a remaining-prerequisite count and a ready set ordered by declaration index. `Sequential` is the cap-1 case of the same loop. The `Parallel { max_concurrency: NonZeroUsize }` cap is enforced at dispatch, not with a semaphore inside spawned tasks, so admission order is deterministic. `SkipDependents` is the default, including in sequential mode (a behaviour change); `FailFast` cancels the run token. Panics surface as `JoinError` and become `Panicked`.
- **Cancellation and time:** the in-task race drops an attempt once the run is cancelled and the grace period (default 5 s) has passed, which is how fail-fast's "grace, then abort" is implemented while keeping each step's record. Per-attempt `tokio::time::timeout` (default 30 s) plus an optional total step deadline; backoff sleeps race the token.
- **Breakers and budgets:** a `BreakerRegistry` keyed by `ExecStep::breaker_key` (default: step id), shareable across runs, replaces the single shared breaker, keeping the mutex-and-generation state machine per key. Cancellation and interruption are not breaker failures. A per-run `RetryBudget` (pure, in `michi_core::resilience`, so Node callers can share it later) caps retries at 10% of successes after a reserve of 10.
- **Observer:** `StepObserver` is called synchronously from the scheduler loop on start and on each terminal record. With `StepRecord::in_flight` and `RunRecord::from_parts`, callers can persist progress and resume after a crash.
- **Adopted vs built:** adopted tokio's `JoinSet` and `tokio::time` (already a dependency) and **tokio-util 0.7.20's `CancellationToken`** (new mandatory dependency, tokio-rs maintained, awaitable cancellation and child tokens that an `AtomicBool` cannot give; wrapped in michi's own `CancellationToken` so its 0.x version never appears in the public API). Built: the scheduler (one data structure on `JoinSet`; `buffer_unordered` loses panic isolation and tower's `ConcurrencyLimit` is not a DAG dispatcher), Kahn validation (about 40 lines that report michi-typed violations; petgraph only pays off for SCC reports or DOT export), the retry loop (fused with replay classes, breaker admission, budget, deadline and cancellation; a retry crate would add a second source of backoff truth), the retry budget (modelled on tower's `TpsBudget` without a tower dependency) and the keyed breaker (recloser and failsafe lack generation counters, tower-resilience needs the `Service` model). Avoided: tower `Service` steps, `TaskTracker` (keeps no results), dagrs, saga coordination and persistence.
- **Deliberate limits:** no data passing between steps, no dynamic dependencies, no cross-run concurrency limits, no concise render mode yet. A caller who reuses a `RunId` for a different plan or inputs defeats downstream deduplication; michi cannot detect it.

### Resolved 2026-10-21 — No zero-dependency claim, no WASM target

- **Dependencies:** the default build has always depended on `thiserror` and `compact_str`, so "zero-dep by default" was false. (Since 2026-12-28 the default build depends on `compact_str` alone; see "Resolved 2026-12-28 — Pre-1.0 API unification" below.) `PRINCIPLES.md` gate 2 now states the real rule: a small default set, everything else behind a feature, and a recorded decision for any new mandatory dependency.
- **WASM:** the `check-wasm` task, its `ci` dependency and the `wasm32-unknown-unknown` toolchain target are removed. No consumer needs a WASM build, and the check cost setup for every contributor. Nothing in `michi-core` depends on the OS, so restoring the check later is a one-line task.

### Resolved 2026-10-21 — TOON output conforms to TOON 4.4

michi called its list format TOON but diverged from the [TOON specification](https://github.com/toon-format/spec/blob/main/SPEC.md) in ways a conforming decoder rejects or misreads. michi now targets `toon-spec: 4.4` (Working Draft, 2026-10-08) with the default options. `tests/toon_spec.rs` covers each applicable encoder rule by section, a strict test-only decoder (`tests/support/toon_parser.rs`) rejects any non-canonical encoder output, and `tests/toon_spec_fixtures.rs` runs the official encode fixtures in michi's subset (vendored from `toon-format/spec` at `d09c3d3`, MIT).

- **Empty list (§9.1, §6):** `issues[0]{}:` → `issues: []`. An empty field list is a syntax error and the legacy `key[0]:` header must not be emitted. `empty_state()` and `Pipeline::render()` follow.
- **Rows without fields (§9.3, §9.4, §10):** rows with zero fields are empty objects, which may not use tabular form, so they render as `key[N]:` followed by N bare `-` items instead of blank rows. Rejecting them was considered; list form keeps the data and needs no new error.
- **Null and empty string (§2, §7.2):** `Value::Null` and a key missing from a serde `list()` item render as `null` instead of an empty cell; the empty string renders as `""`.
- **String quoting (§7.2):** a string is quoted exactly when the spec requires it: empty, leading/trailing space or tab, `true`/`false`/`null`, numeric-looking, contains `:` `"` `\` `[` `]` `{` `}` a comma or a control character, or starts with `-` or `#`. Previously only `,` `"` LF CR triggered quotes, so `-x`, `42`, `true` and `a:b` decoded as other types or structure, and backslashes stayed bare. `PartialSuccess`'s `failed[]` reason column is no longer quoted unconditionally.
- **Escapes (§7.1):** `\t` and `\u00xx` (lowercase hex) for the other C0 controls join `\\ \" \n \r`.
- **Numbers (§2, §3):** NaN and ±Infinity render as `null` instead of `"NaN"`/`"inf"`; `-0` as `0`; floats outside `1e-6 <= |n| < 1e21` use a lowercase signed exponent (`1e+21`) instead of hundreds of digits. Integers above `i64::MAX` are a new `Value::UInt(u64)` variant (from `From<u64>`, `From<usize>` and serde `list()`) rendered as unquoted numbers; as `Value::Str` they were subject to string truncation (`max_cell_len(5)` cut `u64::MAX` to a fragment) and would now have been quoted as numeric-looking strings.
- **Header keys (§7.3):** the type name and field names are emitted bare when they match `^[A-Za-z_][A-Za-z0-9_.]*$` and quoted otherwise, so any name is representable; structural characters are no longer replaced with `_`. New public `toon::escape_key`. Validation still exists but checks what would make the document invalid: `ToonError::InvalidTypeName` now means the type name is a reserved root key (`totalCount` or `help`, which would duplicate a sibling key, §14.3) and `ToonError::InvalidFieldName` means a repeated field name (§14.2). The variants keep their names; their meaning and `Display` text changed.
- **Help block (§9.1, §1.4):** `help[N]:` followed by indented lines was an array header with no valid items. Hints are an array of strings, and §1.4/§13.1 make the form follow from the shape, so the block is the inline primitive array `help[N]: h1,h2` — list form (`  - h1`) would be more readable but is non-conformant. Hints are quoted per §7.2, notably when they contain a comma. `hints::append_hints`/`render_hints` are shared, so the KV, `DomainError`, `Error`, status, empty-state and `render_already_done` help blocks changed the same way.
- **Root document and whitespace (§5, §12):** a list document is a root object (list entry, `totalCount`, `help`), the empty type name is the quoted empty key `""`, and documents end without a trailing newline: `render_toon`, `list`, `ToonDocument::render`, `empty_state(_with_hints)`, `Pipeline::render`, and every `AgentResponse` text output (TOON and KV paths, so the two end the same way; the JSON `body` likewise). Block helpers meant for concatenation — `render_hints`, `append_hints`, `render_kv`, `render_recovery`, `DomainError::render`, `StatusResponse::render`, `PartialSuccess::render` — keep their trailing newline, and `append_hints` starts its block on a new line when the buffer does not end in one.
- **Delimiter (§6, §11):** unchanged — the comma is declared by the absence of a delimiter symbol in the bracket segment, which michi already did.
- **`AgentResponse` validation error body:** the `message:` value is quoted per §7.2, since a `ToonError` message contains `"`.

Deliberate remaining deviations and limits:

- **Nested values in `list()`** become a quoted string of their compact JSON text (a documented §3 host-type normalization) instead of nested TOON objects or field groups; michi emits flat lists only.
- **Truncation** is unchanged: a truncated cell carries the `(N chars truncated — use full=true)` suffix, which changes the data. Only its quoting conforms now (a truncated cell starting with a space is quoted). Truncation is a separate follow-up.
- **Not TOON:** the KV block pads keys for alignment (`key:   value`; §12 requires exactly one space after the colon), does not quote keys or values per §7.2/§7.3, renders floats with fixed decimals and `Missing` as `—`, and ends with a newline. `StatusResponse` and `render_already_done` are KV blocks with the same issues. `DomainError`/`Error::render` is a KV-shaped block whose `message` is unquoted. The `recovery[N]:` block's items (`  tool: suggestedParams: { k: v } — reason`) are not valid list items, and `PartialSuccess` uses it for its help block; its `completed[N]:`/`skipped[N]:` blocks have bare item lines and its summary value contains unquoted commas. Making these TOON means: one space after every colon and §7.2/§7.3 quoting via `escape_value`/`escape_key` (losing KV alignment), canonical numbers and `null` for `Missing`; `completed`/`skipped` as inline arrays; and recovery hints as a tabular array (e.g. `recovery[N]{tool,params,reason}:` with `params` as JSON text) or list-form objects. Left for a maintainer decision, since the alignment and the recovery line format are deliberate readability choices.
- **Supersedes** the "TOON hints" bullet of "Line breaks in caller text are escaped, never passed through or dropped" above: hints are now quoted per §7.2 instead of keeping punctuation bare, and header tokens are quoted instead of having structural characters replaced.

### Resolved 2026-10-21 — Truncation reports what was cut and never invents a hint

- **Count:** the suffix is `" ({removed} more chars — use {hint})"`, where `removed` is the input's char count minus the chars kept. The old `" ({original} chars truncated — …)"` gave the original length while part of it was still shown, so an agent could not tell how much was missing. The kept count is chosen with the suffix's own digits included, so the result stays within `max_chars`.
- **Hint:** the `— use {hint}` clause is the caller's instruction. `truncate()`/`truncate_inline()` keep their `&str` parameter (the NAPI `truncate` export is unchanged) and omit the clause for an empty hint. The TOON renderer no longer hard-codes `full=true`, which named a parameter the calling tool may not have: `ToonOptions::truncation_hint` and `AgentResponse::truncation_hint` (NAPI `truncationHint`) default to none, and without one the suffix only reports the count. This finishes the "`truncate()`/`truncate_inline()` take `hint: &str`" decision above, which the renderer had bypassed.
- **Tiny caps:** when the full suffix plus one kept char does not fit, the result is the first `max_chars - 1` chars and `…` (`…` alone at 1, empty at 0) instead of a hard-capped fragment such as `" (500 chars tr"`. `was_truncated` stays `true`; `signal` is `"…"` (or `None` at 0).
- **Escaping:** `max_cell_len` / `truncate_cells_at` count chars before TOON escaping and quoting, so an escaped or quoted cell can be longer than the cap. Kept deliberately: the cap bounds the content an agent reads, and counting the escaped form would make the kept text depend on how many quotes or line breaks it holds.
- **Supersedes** the "Truncation" bullet of "TOON output conforms to TOON 4.4" above.

### Resolved 2026-10-21 — Every agent-facing block is TOON 4.4

The "Not TOON" bullet of "TOON output conforms to TOON 4.4" left the KV, status, already-done, error, recovery and partial-success blocks as michi's own line formats. An agent then had to parse two formats, and the recovery and partial-success blocks were not even consistent with each other. Every block is now TOON 4.4 encoder output (default options), checked by `tests/toon_blocks.rs` against the strict validator in `tests/support/toon_parser.rs`. TOON §1.4 makes the form follow from the value's shape and position, so each choice below is a choice of data model; the form is then the one the spec prescribes for it.

- **Composition rule:** every renderer returns a finished document with no trailing newline (§12), and `append_hints`/`append_recovery` join a block onto a document with one LF (none when the buffer is empty or already ends in one). The previous rule — documents without, blocks with a trailing newline — made `render_kv() + render_hints()` valid but `AgentResponse` had to pop and re-add newlines, and a block on its own was not a valid document. A composed document is one root object; keys stay unique because the composed keys `totalCount`, `help` and `recovery` are reserved (next bullet). Supersedes the block-helper sentence of the "Root document and whitespace" bullet above.
- **Reserved root keys:** `totalCount`, `help` and `recovery` are rejected as a list type name (`ToonError::InvalidTypeName`, `recovery` is new) and as KV keys, whether or not the document actually contains that sibling, so validity never depends on the data. Considered: rejecting only when the sibling is present — rejected as data-dependent.
- **KV (`render_kv`):** a root object of primitive fields (§8). One space after each colon, losing column alignment (§12 allows no other spacing); keys quoted per §7.3 and text per §7.2. `Missing` → `null` (§2), distinct from `""`. `Duration` stays the string `1.5s` — it is a unit-bearing string, and needs no quotes. **Float:** `KvValue::Float(f, decimals)` rounds `f` to `decimals` places (the correctly rounded `{f:.decimals}`), then writes the rounded value canonically (§2): `decimals` bounds the precision but never pads, so `Float(1.5, 3)` is `1.5` and `Float(-0.001, 2)` is `0`. Keeping the caller's digits verbatim would emit trailing zeros (`1.500`), which §2 forbids; emitting the unrounded value canonically would ignore the caller's precision. NaN/±Infinity → `null` (§3). The JSON companion (`kv_value_to_json`) is unchanged. A repeated key cannot be represented (§14.3), so `render_kv` now returns `Result<String, KvError>` (`DuplicateKey`, `ReservedKey`); deduplicating would drop data silently. `AgentResponse`'s KV path turns the error into an `error: kv_validation_failed` body with `is_error`, mirroring `toon_validation_failed`.
- **Recovery hints:** an array of records `{tool, params, reason}`, rendered as the tabular array `recovery[N]{tool,params,reason}:` (§9.3) with `params` a string holding the compact JSON object (the same writer and text as the JSON companions' `params`, `"{}"` when empty) and `reason` `null` when absent. Every element then has the same keys and only primitive columns, so §9.3 prescribes exactly this table for every input. Considered: `params` as a nested object — §1.4 would then make the form depend on the data (a nested-field-group table `{tool,params{project,type},reason}` when every hint has the same param keys, list-form objects per §10 when params or reason differ or a hint has no params, since empty objects disqualify tabular form), so agents would see three shapes for one block; list-form objects for every input are not an option, as a conforming encoder must use the table when detection succeeds. JSON text in a cell costs `\"` escapes but is unambiguous, typed, and the same convention as `toon::list()`'s nested values (§3 host-type normalization). `DomainError`, `AgentResponse` and `PartialSuccess` all append this one block.
- **Status (`StatusResponse::render`):** `tool` and `description` fields, then the table `items[N]{key,value,health,reason}:` (`items: []` when empty), then `help`. Item keys become cells instead of root keys, so a status item may be named anything — `help`, `tool`, or a repeated key — without breaking §14.3 and without a fallible API. `health` is `ok`, `degraded`, `error`, or `null` for an item with no health signal; `reason` carries the degraded/error reason, else `null`. The old `value  [DEGRADED: reason]` annotation changed the value's text and type. `Health::Ok` and `None` now render differently (`ok` vs `null`), superseding the old "Ok renders byte-identical to None" criterion: `null` says no signal was given, which `ok` would misstate. Considered: separate root fields per item (`cache: warm`, `cache_health: degraded`) — rejected, it needs key mangling and can still collide.
- **Errors:** `DomainError::render` is a root object `error`, `message` (quoted per §7.2), `exit_code`, then `help` and the `recovery` table. `Error::InvalidInput(m)` / `Error::NotFound(m)` use the same shape with `error: invalid_input` / `error: not_found` and `message: m`, instead of `error: Invalid input: m` (whose value needed quoting for its colon anyway), so every error an agent sees has one schema. `Display` is unchanged.
- **Partial success:** the summary stays one field, quoted because of its commas (`partial_success: "2 completed, 1 failed, 1 skipped"`) — restructuring it into numeric fields would duplicate the array lengths. `completed`/`skipped` are inline primitive arrays (§9.1, the form §1.4 prescribes for strings); `failed` stays the `{operation,reason}` table; recovery hints are the shared `recovery` table instead of a `help[N]:` block, since `help` is the array of strings everywhere else. Empty categories are still omitted.
- **Already done:** `operation`, `status: already_done`, `summary` (quoted per §7.2), `help`.
- **Line breaks:** every caller string now goes through §7.2 quoting and §7.1 escaping, so the CR/LF-only escape (`text::escape_line_breaks`) is gone; a line break can still never start a new line. A recovery param key or value is escaped twice — JSON, then TOON — and round-trips through both decoders (`tests/line_injection.rs`).
- **Supersedes** the "Not TOON" bullet and the block-helper sentence of the "Root document and whitespace" bullet of "TOON output conforms to TOON 4.4" above, and the `primitives#38` harness limit: serde_json's `float_roundtrip` is enabled for michi-core's `serde` feature (and its dev-dependency), so the fixture runs.

### Resolved 2026-10-21 — Capacity limits

A capacity investigation found inputs that cost far more than their size suggested. Measured on an Apple Silicon laptop, release builds:

| Case | Before | After |
| --- | --- | --- |
| `ToonOptions::validate` with 50,000 fields (O(F²) duplicate scan) | 1.12–1.35 s | rejected in ~1 µs (`TooManyFields`); 1,000 fields validate in ~14 µs (was ~0.7 ms) |
| serde `list()` over 10,000 items with one distinct key each (10k × 10k table) | 2.84 GiB | rejected in ~1.3 ms after the key-union pass (`TooManyFields`) |
| 1 MB `truncation_hint` × 100,000 truncated cells (hint counted per cell) | 3.0 s | rejected in validation (`TruncationHintTooLong`); a 256-char hint over 100k truncated cells renders in ~28 ms |
| NAPI `renderToon` / `AgentResponse.items` rejecting 100,001 × 100 rows | 3.0–3.4 s, 2.4–2.6 GiB | ~0.1 ms, no allocation |
| NAPI 10k × 10 cells sharing one 100 KB JS string | 1.6 s, +11 GiB RSS (copied per cell) | rejected in ~11 ms at 64 MiB (`input byte total …`) |
| `AgentResponse::is_error()` on 1,000,000 cells (cloned rows and rendered) | ~14 ms | ~30 µs (validates only) |
| `michi_pipeline::resume` over 50,000 carried-over steps (linear `prior.step()` per step) | 1.6–2.4 s | ~21 ms |
| `Plan::new`, one step depending on 50,000 others (O(deg²) dedup) | ~107 ms | ~21 ms |

Decisions:

- **Core shape caps (michi-core):** `toon::MAX_FIELDS` = 1,000 header fields, `toon::MAX_CELLS` = 1,000,000 cells (`rows × fields`), `toon::MAX_TRUNCATION_HINT_CHARS` = 256 chars, enforced by `ToonDocument::validate` as `ToonError::TooManyFields`, `TooManyCells` and `TruncationHintTooLong` (`ToonError` is `#[non_exhaustive]`, so adding variants is not breaking). 1,000 fields matches the NAPI per-row cap that already existed; 1,000,000 cells is far beyond any list an agent should read in one response but keeps a worst-case render in the tens of milliseconds; 256 chars is ample for an instruction like `full=true` or `--no-truncate`. Duplicate fields are found with a set. `list()` checks the field and cell caps right after the key-union pass, before materializing rows. Considered: no cap, documenting the cost — rejected, since one oversized call blocks a server's thread and a sparse `list()` input is easy to produce by accident.
- **Render path:** `AgentResponse` stored its TOON slot as `ToonOptions` and rendered by reference instead of cloning rows per render (since the one-section-model change a render copies each `Toon` section's rows into `ToonOptions` again, linear in the input); `is_error()` validates without rendering; hints and recovery are appended to the body in place. The truncation hint's char count is measured once per document. Output is byte-identical for valid input.
- **NAPI budgets:** exports that take collections (`renderToon`, `renderHints`, `appendHints`, `renderRecovery`, `renderKv`, `renderAlreadyDone`, `renderDomainError`, `renderStatus`, `AgentResponse.items`/`kvItems`) take untyped napi values and convert incrementally, because napi-derive converts typed parameters in full before the body runs. Lengths are checked first; then each call gets 1,000,000 cells and 64 MiB of string bytes, with 1 MiB per cell, hint, reason, description or message and 4 KiB per name (type name, field name, key, tool, code, operation, truncation hint). A string's UTF-8 length is charged before it is copied, so shared JS strings cannot amplify. The single-string `AgentResponse` setters keep `String` parameters (napi copies their one argument exactly once) and apply the same caps after the copy. `index.d.ts` declares the same types (`ts_args_type`); the Rust-typed functions keep their names for Rust callers. Considered: checking lengths in the body of the typed exports — rejected, the conversion has already happened by then.
- **Pipeline:** `resume` indexes the prior record once (first record wins, as with `RunRecord::step`); `Plan::new` dedups dependencies with an O(1) stamp per edge (since 0.5, michi-graph dedups by sorting the edges once). `RunRecord::step` stays a linear scan, documented as such, rather than adding a cached index to a serialized, `PartialEq` type.
- **Compatibility:** previously accepted oversize inputs are now rejected, so this ships as a minor release of the fixed `michi` group.

### Resolved 2026-10-21 — Floats keep their value on every wire

Supersedes two statements above: "The JSON companion (`kv_value_to_json`) is unchanged" in "Every agent-facing block is TOON 4.4", and the implicit f64 widening of `f32` input.

- **Rendered output:** NaN and ±Infinity are `null` everywhere an agent reads them, TOON (§3) and the JSON companions alike. The companions used to quote Rust's `NaN`/`inf` text, so the two surfaces disagreed.
- **Serde form:** `KvValue::Float` and `toon::Value::Float` serialize a non-finite float as the string `"NaN"`, `"Infinity"` or `"-Infinity"` and read those strings back, so the value round-trips exactly; finite values stay JSON numbers. One shared helper (`float_wire`) serves both types, and their schemas say `anyOf` a number or one of the three strings. `null` was the alternative: it reads back as no value, which loses data.
- **f32:** `Value::from(f32)` keeps the f32's own shortest digits (`0.1f32` renders `0.1`, not `0.10000000149011612`), and `toon::list()` serializes items to JSON text and parses it back instead of `serde_json::to_value`, which widens an `f32` field to f64 before michi sees it. Reading the text back is exact for every other value (`float_roundtrip` is on).
- **Node floats without `decimalsVal`:** KV and status floats keep their shortest exact decimals, as `RecoveryHint` deserialization does, instead of rounding to 6 places (`1e-7` rendered `0`).

### Resolved 2026-10-21 — Review findings: budgets, floats, schemas, retry safety

A review and a repo-wide sweep found these. Each has a test that failed before the fix.

- **Cumulative `AgentResponse` budget (NAPI):** the 64 MiB budget of "Capacity limits" was per call, so a JS `AgentResponse` accepted 65 separate 1 MiB hints and rendered 68,157,514 bytes synchronously. One object now holds at most 64 MiB of caller strings across all its calls. Slots a call replaces (`items`, `kvItems`, `truncationHint`, `humanContent`) give their old bytes back; `hint` and `recoveryHint` add. The error reads `cumulative byte total N exceeds maximum of 67108864`, in the style of `input byte total …`. The constructor's `typeName` (4 KiB), `humanContent` (1 MiB) and `emptyState`'s `typeName` (4 KiB) now have per-string caps too. Considered: counting every byte ever passed — rejected, replacing `items` twice with a 40 MiB list would then fail although the object holds only one list.
- **Floats keep their value below 1e-255:** supersedes the 255-place rounding in "Floats keep their value on every wire". Without `decimalsVal`, Node computed the shortest decimals and capped them at `u8::MAX`, and the renderer rounded there, so `1e-300` and `5e-324` rendered `0`. `KvValue::FULL_PRECISION` (`u8::MAX`) now means "never round": the float renders with its shortest round-trip digits (`5e-324`) in TOON and the JSON companions. For every value 255 places could already hold, rounding at 255 was already exact, so no other output changed. An explicit smaller `decimals` (Rust or `decimalsVal`) still rounds as asked; that is the caller's precision, not a lossy default. Considered: `Float(f64, Option<u8>)` — rejected as a breaking change for the same result.
- **`RecoveryHint` params accept every JSON number:** the schema said `number` but the deserializer rejected integers above `i64::MAX` (`9223372036854775808`) and floats needing more than 255 places (`1e-300`), and it accepted an integer past `u64::MAX` only because serde_json had already read it as f64. Its own output did not always read back: `Float(1e19, 0)` serializes as `10000000000000000000`, which was rejected. Now an integer in `i64` is `Int` and a float of any size is a `Float` with its exact value. An integer past `i64::MAX` is a `Float` only when nothing is lost: the f64 is exactly that integer (`9223372036854775808`), or its digits are exactly the canonical form michi writes for that f64 (`9223372036854776000`). Any other (`9223372036854775809`, `18446744073709551615`) is rejected, telling the caller to send it as a string, because rounding would change an integer's digits ("Integers keep their exact digits"). The schema is `["string", "number", "boolean", "null"]` with a description of that rule: JSON Schema cannot express it, so this is the one value class where the schema is wider than the deserializer, and `tests/wire_schema.rs` pins it (`LOSSY_INTEGERS`) while checking every other boundary value both ways. An integer past `u64::MAX` or below `i64::MIN` reaches michi already read as an f64 by serde_json, so its digits cannot be checked. Considered: accepting every number as the nearest f64 (what `JSON.parse` does) — rejected by the owner, silent rounding of an id is worse than an error; narrowing the schema to integral values within `i64` — rejected, it would refuse `1e300` and michi's own serialized floats.
- **Integer schemas carry serde's bounds:** `KvValue::Int`, `toon::Value::Int` (`[-2^63, 2^63)`), `toon::Value::UInt` (`[0, 2^64)`) and `KvValue::Float`'s decimals (`[0, 255]`) had only a `format` note, so the schema admitted values serde rejects. schemars stores bounds as f64, so the 64-bit upper bounds are written as `exclusiveMaximum` of the exact power of two.
- **Retry safety:** `DomainError.retryable` was documented as "safe to retry", yet `Timeout` and `ExternalFailure` defaulted to `true`, so `DomainError::new(Timeout, "POST /charge timed out")` told an agent to retry a request that may have charged the card. `retryable` now means calling again is expected to help without repeating an effect, and defaults to `true` only for `RateLimited` and `Unavailable`, which mean the request was not processed. `Timeout` and `ExternalFailure` default to `false`; a caller that knows the operation is idempotent passes `.retryable(true)`. This matches michi-pipeline, which sets `retryable` explicitly (HTTP 500 → `ExternalFailure`, not retryable; a non-idempotent ambiguous outcome is wrapped and not retryable) and the proposed effect model in `10-pipeline-effects.md` (implemented in 0.5), where retrying an `Unknown` effect needs an idempotent step. A timeout that is not marked retryable is classed `ErrorClass::Ambiguous`, not `Internal`: it is neither the caller's fault nor an internal error, and an agent needs to know the operation may have taken effect. It carries the hint `MAY_HAVE_TAKEN_EFFECT_HINT` until the caller marks it retryable. `ExternalFailure` stays `Internal` with no automatic hint, because it covers failures where "may have taken effect" would be noise (a failed local walk); callers that know better add a hint, as michi-pipeline does for an ambiguous outcome. `is_retryable_status` keeps 502 and 504 in its set (transport retry loops expect them) but documents that only 429 and 503 say the request was not processed. Breaking for code that relied on the old default, so it ships in a minor release.
- **`parse_retry_after` follows RFC 9110:** a pre-1970 HTTP-date returned `None` although a past date is a zero delay; digit fields parsed with `str::parse`, so `+8:+9:+7` was a valid time; and delay-seconds past `u64::MAX` returned `None`. Past dates now clamp to zero at any year, digit fields are fixed width, and huge delays saturate. See "`parse_retry_after()` format details".
- **Linear recovery-param rendering:** de-duplicating repeated keys rescanned earlier params for each one, so one hint with 40,000 params took 1.77 s in `render_json`, reachable from a deserialized `RecoveryHint`. It is now one map pass, O(P).
- **`alreadyDone` names every variant:** the NAPI mapping used a wildcard arm, so a future `AlreadyDone` variant would have reported `done: false` and told JS to run the operation again. The match is exhaustive (`AlreadyDone` is `#[non_exhaustive]` only outside the crate), so a new variant fails to compile until it is mapped.
- **Empty rows count toward `MAX_CELLS`:** cells were `rows × fields`, so a list with no fields had zero cells at any length; `toon::list` of 2,000,000 empty structs returned 8 MB. Cells are now `rows × max(fields, 1)`, since an empty row still renders a line.

### Resolved 2026-10-21 — MCP wire input is tolerant where MCP is

Extends "Schemas and serde describe the wire form" above, which said nothing about input tolerance. `CallToolResult` deserialization required `isError` and `structuredContent`, and `ContentBlock` required `annotations.audience`, so valid MCP results from other servers failed to parse.

- **Input:** only `content` is required. `isError` defaults to `false`, an absent or `null` `structuredContent` becomes the empty string, `annotations` and `annotations.audience` default to no audience, and other annotation fields are ignored. A non-object `structuredContent` and a non-`"text"` content block are still rejected.
- **Output:** `structuredContent` is omitted when empty, never `null`. Serializing a `CallToolResult` whose `structured_content` is not empty and not a JSON object is a serde error, because MCP requires an object; `CallToolResult::try_new` checks the same thing up front. (Superseded 2026-11-16: `structured_content` is an `Option<JsonObject>`, checked when built, so no result fails to serialize and `try_new` is gone.)
- **Retry-After:** `parse_retry_after` accepts all three HTTP-date forms RFC 9110 §5.6.7 requires (IMF-fixdate, RFC 850, asctime), not just IMF-fixdate; see "`parse_retry_after()` format details".

### Resolved 2026-10-21 — Schemas only for types serde serializes

`StatusResponse`, `StatusItem`, `Health`, `ToonOptions`, `ErrorClass`, `KvItem`, `OutputFormat`, `Pipeline` and `PipelineStep` derived `JsonSchema` although nothing serializes them, so their schemas described a wire form that does not exist and could mislead an MCP `outputSchema`.

- **Decision:** remove those derives. Every remaining `JsonSchema` impl is the schema of a serde form, and a compile-fail test pins the removed ones. Breaking under the `schemars` feature only, shipped in the 0.4 minor release.

### Resolved 2026-10-21 — Pipeline records cannot read as a false success

A bug hunt found records and retries that misreported a run.

- **Complete records:** a `RunRecord` stores its plan's step count and always lists each plan step once. `RunRecord::from_parts` takes the plan (`from_parts(run_id, saved_fingerprint, &plan, steps) -> Result<_, ResumeError>`), fills a step with no saved record as `Pending`, and refuses a changed plan or a foreign step. Deserializing checks `plan_steps` against the steps listed. Before, a record with no steps was `Succeeded`. Considered: storing every plan step id (larger records for no extra safety, since resume checks ids against the plan) and passing the count to `outcome()` (every caller would have to remember it).
- **Last write wins in `from_parts`:** the documented observer pattern saves `in_flight` on start and the finished record on finish; keeping the first record made a finished step look in flight. Supersedes "first record wins" in "Capacity limits".
- **Every step resume holds is reported:** `needs_verification()` lists `OutcomeUnknown`, `Panicked` and `Running`; `Running` is a root cause and makes the outcome `OutcomeUnknown`; `error()` is `None` only for a successful run.
- **A step that cancels itself is a root cause:** `Cancelled` returned while the run's token has not fired ends `Failed`, not `Skipped(Cancelled)`, so its dependents name a real cause. It never took effect, so resume runs it again.
- **Server retry hints win over `max_delay`:** a step-reported `retry_after` is waited in full, bounded by the step deadline (past it, the step stops retrying). michi-core's `next_retry_delay` keeps capping at `max_delay`, which bounds michi's own backoff; the pipeline adds the server rule on top.
- **Per-retry jitter by default:** the jitter seed is derived from run id, step id and attempt unless the caller fixes one, so parallel steps do not retry in lockstep and a run stays reproducible.
- **Client errors are not breaker failures:** HTTP 4xx other than 408 and 429 count as a success for the breaker (the downstream answered), following Envoy's consecutive-5xx outlier detection.
- **Overflow-safe deadlines and unambiguous run ids:** a deadline too large for the clock means none instead of panicking, and `RunId::unique` separates the pid from the counter (`1388`+`1152` and `50000`+`0` printed the same base-36 digits).

### Resolved 2026-10-21 — Public types can grow without a breaking change

0.4.0 is a pre-1.0 minor release, so it takes the breaking API-hygiene changes once, letting 0.4.x add fields, variants and items additively.

- **`#[non_exhaustive]` enums:** `toon::Value`, `KvValue` and `RetryConfigError` join the enums that already had it. A `match` outside michi-core needs a `_` arm.
- **`#[non_exhaustive]` structs:** `FailedOp`, `PartialSuccess`, `KvItem`, `StatusItem`, `RecoveryHint`, `PipelineStep` and `Pipeline`. Their fields stay public (readable and assignable; amended 2026-11-16 for types with an invariant, see "Invariants live behind private fields"); struct literals and exhaustive destructuring work only inside michi-core. Each has a constructor: `FailedOp::new(op, reason).recovery(hint)`, `PartialSuccess::new(completed, failed, skipped)` (and `Default`), `KvItem::new(key, value)`, `StatusItem::new(key, value).health(h)`, `RecoveryHint::new(tool)` (existing), `PipelineStep::new(id, name, status)`, `Pipeline::new(id, steps)` (and `Default`). Supersedes AC-020 ("`StatusItem` is not `#[non_exhaustive]`") and the "neither is `#[non_exhaustive]`" note on `Pipeline`/`PipelineStep`; `tests/public_construction.rs` now proves the constructors and `tests/ui-fail/api_hygiene_*.rs` prove the attributes.
- **Not marked:** the newtypes `Hint(pub String)`, `IdempotencyKey(pub String)` and `Sensitive<T>(pub T)`, whose one field is their API. (Superseded: their fields are private since 0.12, and `Sensitive<T>` is removed; see "Resolved 2026-12-28 — Encapsulate pre-1.0 newtypes…" and "…Pre-1.0 API unification" below.) The `napi` module's `Js*` objects are the JS contract and are generated from it; they stay plain.
- **Explicit root re-exports:** `pub use resilience::*` and `pub use truncate::*` became explicit lists naming every item they exported before, so no root path changed. A glob would re-export every future module item at the root and could clash with another root name in a minor release.
- **Library lints:** `clippy::must_use_candidate`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc` and `missing_debug_implementations` are on for both library targets, as per-crate inner attributes like the other lib-only lints (root `Cargo.toml` comment). Every `Result`-returning public function documents its errors, and every public type implements `Debug`; `FnStep<F>` does so by hand, without requiring `F: Debug`.
- **`PartialEq`:** added to `RetryConfig` and `ToonOptions`. `ExecOptions` and `ResumeOptions` stay without it: they hold a `CancellationToken`, a shared `BreakerRegistry` and an observer trait object, none of which compares by value.
- **NAPI coverage:** `renderPartialSuccess`, `renderPipeline` (status and reason as `StepStatus` labels, validated), `emptyStateWithHints` (throws on a reserved type name like `emptyState`) and `alreadyDone` follow the budgeted conversion pattern of "Capacity limits": 10,000 entries per list, 4 KiB per identifier, 1 MiB per name or reason, 64 MiB per call. There is no `truncateInline`: the `truncate` export already is `truncate_inline`.

### Resolved 2026-10-21 — `TruncationOutcome` reports what a list cap cut

monokl asked for the "Split the decision from the signal" sketch in `PRINCIPLES.md` to ship (`target/michi-handoff.md` in monokl's `sibling-conventions` worktree). It shipped as `michi_core::truncation`: `TruncationOutcome<T> { kept, total_before }`, `truncate_by_count`, `truncate_by_size` and `AgentResponse::truncation`. See [03 — `truncation`](03-rust-api.md#truncation--what-a-list-cap-cut).

Gates:

1. **Rendering, not domain logic:** which items survive stays the caller's choice. michi ships two plain strategies (first N, prefix within a budget) and a `new()` for everything else; the outcome and its hint are the same whichever produced it.
2. **Dependencies:** none added.
3. **Cross-tool:** two independent tools hand-roll the signal. caliper appends a `"...(+N)"` marker in `truncate_with_indicator` (`caliper/crates/core/src/toon.rs`), and monokl's spec makes `items_total > items_returned` its only "there is more" signal and leaves the wording to the presentation layer (`monokl/docs/spec/08-library-session-api.md`, `OpCost`), with a token-budget cap planned. Both checked in their source, not taken from the handoff.
4. **No duplicate:** `truncate::Truncated` is string-level (chars cut inside one value); this is list-level (items cut from a list). `AgentResponse::total_count` and `hint` existed (both since replaced by `Section::total_count` and `truncated_section()`, see "One section model"), and `truncation()` composed them rather than adding a third way to say "there is more": it sets `total_count` and pushes one ordinary hint, so the output is the same `totalCount` + `help[]` an agent already reads, and the two can no longer disagree. `ToonOptions` keeps its plain `total_count`/`hints` fields; no `ToonOptions::truncation` was added, since no caller asked and the fields are public.
5. **Departures** are listed below.

Departures from the `PRINCIPLES.md` sketch:

| Sketch | Shipped | Why |
| --- | --- | --- |
| `pub truncated: bool` field | `truncated()` method | A stored flag could disagree with `kept.len()` and `total_before`. |
| No constructor | `TruncationOutcome::new(kept, total_before)` | The struct is `#[non_exhaustive]` (so fields can be added in 0.4.x), which blocks struct literals outside the crate; wrapping a custom heuristic is the point of the type. |
| `truncate_by_bytes(items, max_bytes, size_of)` | `truncate_by_size(items, budget, size_of)` | `size_of` is the caller's unit; monokl measures LLM tokens, not bytes. |
| `size_of: impl Fn(&T) -> usize` | `impl FnMut(&T) -> usize` | Accepts every `Fn` closure plus ones that keep state (a tokenizer cache). |
| No derives | `Debug`, `Clone`, `PartialEq`, `Eq`, each when `T` has it | Lets callers assert on outcomes; derive bounds keep `T` unconstrained otherwise. |

Departures from monokl's handoff and resolved decisions:

- **`new()` normalizes** a `total_before` below `kept.len()` up to `kept.len()` (`PRINCIPLES.md` §6: infallible constructors normalize). The handoff left it unspecified. `omitted()` saturates, so even fields assigned inconsistently after construction never panic or wrap.
- **`truncate_by_size` stops at the first item that does not fit** (handoff's recommendation), so `kept` is always a prefix and the order says what was dropped. A first item over the whole budget leaves `kept` empty, `truncated()` true. Zero-size items always fit.
- **Checked, not saturating, accumulation.** The handoff asked for saturation. With saturation, a sum past `usize::MAX` becomes `usize::MAX`, which "fits" a `usize::MAX` budget; checked addition treats any overflow as over budget. For every budget below `usize::MAX` the two agree.
- **Hint wording** is exactly `showing {kept} of {total_before}; {guidance}`, or `showing {kept} of {total_before}` for empty guidance (mirroring `truncate`, which drops its `— use …` clause for an empty hint). `None` when nothing was cut. The guidance is the caller's; michi never invents a flag. It reads as a count rather than reusing `truncate`'s `(N more chars — use …)` suffix because it sits next to `totalCount` as its own `help[]` entry, not inside a cell.
- **`AgentResponse::truncation(&outcome, guidance)`** (now `truncated_section`, see "One section model") set `total_count = outcome.total_before` even when nothing was cut (the count is still true), and appends the hint only when something was. It does not set rows: `AgentResponse` rows are TOON `Value`s, not `T`, so the caller passes `outcome.kept` (converted) to `.items(...)`. Considered: a generic `items_from(outcome, to_row)` — rejected for now, one more way to set rows for a two-line caller-side `map`.
- **Module:** a new `truncation` module beside `truncate`, not inside `truncate.rs`. `truncate.rs` is string-level and already long; a list-level outcome generic over `T` shares no code with it. The names pair like `truncate::Truncated` / `truncation::TruncationOutcome`. Root re-exports name the three items explicitly.

### Resolved 2026-10-21 — Cause chains are their own field, not hints

monokl asked for `DomainError::from_error`, filling each `source()` link in as a **hint**. Hints mean "what the agent should do next"; a cause is diagnosis. monokl's own `to_domain_error` shows the cost: cause lines and real guidance (`you supplied 12 terms; the limit is 8`) land in the same `help[]` array, and an agent cannot tell which is which. So causes got their own field.

Shipped:

- **`DomainError.causes: Vec<String>`** with a `.cause(text)` builder. `DomainError` was already `#[non_exhaustive]`, so the field is additive; construction stays `DomainError::new` plus builders.
- **TOON:** `render()` writes `causes[N]: a,b` (inline primitive array, §9.1, each entry quoted and escaped per §7.2 by the helper `help[]` uses) right after `message` and before `exit_code`, so the block reads what happened, why, then what to do. Omitted when empty, like `help`. `DomainError`'s root keys are fixed, not caller-supplied, so no key needs reserving; nothing appends a `causes` block to other documents. `Error::Domain` renders its inner error, causes included; `Error::InvalidInput`/`NotFound` have no causes.
- **JSON:** `render_json()`, `Serialize` (via `DomainErrorWire`) and the `schemars` schema all carry `causes` as an array of strings, right after `message`, **always present (`[]` when empty)**, matching `hints`. Considered: omitting it when empty — rejected, `hints` is always present and one fixed key set keeps `outputSchema` simple. `tests/wire_schema.rs` checks schema, `render_json` and serde agree with and without causes.
- **GitHub annotation:** message only, unchanged.
- **miette:** `help()` lists the hints, then one `caused by: …` line per cause. Considered: `related()` — it needs stored `Diagnostic` values, and causes are text; `source()` — same problem (see below). The `caused by:` label keeps them apart from the guidance lines.
- **`DomainError::from_error(code, &dyn Error)`:** `message` is `err`'s `Display`; each `source()` link, outermost first, is one cause. One cause per link, not one per line: the renderers escape line breaks, so monokl's `split_display_lines` is no longer needed and would split one cause into several. **Dedup:** a link whose text is contained in the last kept text (the message or the previous kept cause) is skipped, since `thiserror` messages usually embed their source (`#[error("walk failed: {0}")]` with `#[source]`). Comparing with the last _kept_ text rather than the immediate predecessor also covers a message that spells out the whole chain while a middle link does not embed its own source (`walk failed: io error: permission denied` → `io error` → `permission denied` gives no causes; against the predecessor `io error`, `permission denied` would repeat). An empty link text is contained in anything, so it is skipped too. The walk stops after 128 links so a cyclic `source()` cannot hang. No message prefix parameter: the caller can prefix `message`.
- **Render-only (handoff's recommendation):** no source error is stored. `impl std::error::Error for DomainError` keeps `source()` returning `None`, documented: `from_error` preserves the chain as text. Storing `Arc<dyn Error + Send + Sync>` would cost an owned argument and a `#[schemars(skip)]` for no current consumer.
- **NAPI:** `renderDomainError(code, message, hints, githubAnnotation?, causes?)` — an additive optional trailing array, budgeted like hints (10,000 entries, 1 MiB per cause, counted in the call's 64 MiB). The Rust-typed `napi::render_domain_error` gains a `causes: Vec<String>` parameter (breaking for direct Rust callers of the `napi` module only, allowed in 0.4).

Gates:

1. **Rendering:** text from an existing error into a rendered field; no domain decision.
2. **Dependencies:** none (`thiserror` was then a default dependency, used only in tests here; michi-core no longer depends on it, see "Resolved 2026-12-28 — Pre-1.0 API unification" below).
3. **Cross-tool — thin, recorded as such.** Only monokl has hand-written the `source()` walk; callisto and caliper do not use michi and rely on miette's `#[diagnostic(transparent)]`. Built anyway because it is mechanical (no domain knowledge, one obvious behavior), it is the first integration step for every `thiserror`-based consumer (one error enum per crate is the orin-dx convention), and the alternative is each consumer re-deriving the dedup and line-break rules. The `causes` field itself would be needed by any consumer that wants to keep diagnosis out of `help[]`. If a second consumer's needs diverge (say, it wants `source()` preserved), revisit then.
4. **No duplicate:** `hints` is guidance and `recovery` is a structured next call; neither is diagnosis. That distinction is the reason for the new field rather than reusing `hints`.
5. **Departures from the handoff:** causes are a field, not hints (above); dedup of embedded sources is new; the miette test checks `help()` lists causes after hints, labelled.

### Resolved 2026-10-21 — Two facts per failure: effect, precheck and durable starts

An external review found three paths where michi-pipeline could repeat an effect that may already have landed, which breaks the one promise the crate makes. The rationale, rejected alternatives and implementation choices are recorded here; the rules live in [08-pipeline-execution.md](08-pipeline-execution.md), with a summary in [10-pipeline-effects.md](10-pipeline-effects.md).

- **The defects.** (1) A non-idempotent step that committed its effect and then returned `Failed { retryable: false }`, or got an HTTP 500, ended `Failed`, and resume ran it again: two commits. `retryable: false` was being read as "not applied". (2) The scheduler caught a panic in `on_step_started` and dispatched the step anyway; if that hook was saving the in-flight marker, a crash rebuilt the step as `Pending` and resume ran it again. (3) There was no way for a step to look before acting, so an ambiguous attempt of a non-idempotent step could never be retried safely.
- **Why it matters.** `retryable: false` only says retrying would not help; whether the effect landed is a separate fact, and the model had nowhere to record it. HTTP 500 was classed as definitive, but a server error says nothing about whether the request was applied (RFC 9110 §15.6). Step Functions redrive, Airflow "clear" and Dagster "re-execute from failure" all re-run failed steps and leave idempotency to the step author, so michi was no worse than the industry. But refusing to repeat ambiguous non-idempotent work is the point of the crate, and these paths quietly undid it.
- **Decision: every failure carries `retryable` and `effect` (`Effect::{NotApplied, Unknown}`, default `Unknown`).** The executor decides retry, terminal status and resume from the two facts and the step's `Replay`. `Failed` gained `effect` and four constructors (`failed`, `refused`, `rejected`, `transient`). `ReplayClass::Definitive` became `Refused` and `Ambiguous`. A non-idempotent step whose last error's effect is unknown ends `OutcomeUnknown(StepFailed)` when no more specific cause applies.
- **Decision: precheck.** `Replay::Prechecked` steps implement `Step::precheck`, which runs before every attempt and answers `Applied` (end `CompletedEarlier`), `NotApplied` (run) or `Unknown` (don't run: `NotRun(Unverified)`, or the prior attempt's outcome). Modelled on Callisto's observe-then-act executor and on build tools that skip work whose outputs exist.
- **Decision: durable starts.** `ExecOptions::durable_starts(observer)` runs a step only after the observer's `DurableObserver::record_start` returns `Ok`; otherwise the step ends `NotRun(StartNotRecorded)` without being invoked. It takes the observer rather than being a flag, so it cannot be misconfigured: a first version with a flag and a defaulted `StepObserver::record_start` refused every step at run time when there was no observer or only a closure one; now that does not compile.
- **Rejected:**
  - Treat every `Failed` as unknown and drop the distinction. A validation error in a non-idempotent step would then need manual verification before every resume; `refused` keeps the common "nothing happened" case cheap.
  - Infer the effect from `retryable`. That was the bug: the facts are independent (a 400 is not retryable and not applied; a timeout is retryable and unknown).
  - Run precheck for every step by default. A default precheck can only answer `Unknown`, which would stop every step, so precheck is opt-in through `Replay::Prechecked`.
  - Precheck only on resume. Callisto observes before every effect, including the first, because a fresh run of the same release must adopt what an earlier run published. Running it before each attempt also makes ambiguous retries of prechecked steps safe within one run.
  - A milestone inside one step ("issued, unverified"). Two steps express it: an effect step and a verify step that depends on it.
- **Choices made while building it** (each the safer reading where the proposal was silent or the code disagreed):
  - HTTP 408 stays non-retryable (michi-core's `is_retryable_status` is unchanged); it is still `NotApplied`. The proposal listed 408 as retryable, which is a retry-policy change unrelated to the defects.
  - A held `Failed` step (effect unknown, from a 0.4 record) becomes `OutcomeUnknown(StepFailed)` when resume keeps it, so the new record names the recovery resume will actually follow (verify, then resume).
  - `awaits_verification()` cannot see the step's `Replay`, so it lists every `Failed` whose effect is not `NotApplied`, including idempotent steps (which resume runs anyway). Over-reporting is the safe direction; adding the replay to `StepRecord` was not worth a new persisted field. Changed in 0.6: `StepRecord` now records its step's `Replay`, and idempotent steps are no longer listed.
  - When a precheck cannot run the step after an attempt already ran, the outcome follows that attempt: `OutcomeUnknown` if its effect was unknown, `Failed` if it was not applied. A refused precheck after an unknown attempt also ends `OutcomeUnknown`, because a refusal cannot clear the doubt.
  - A caller's `NotApplied` verdict on a prechecked step still runs the precheck before the attempt. Extra evidence never repeats an effect.
  - Durable starts with no observer, or with a closure observer (finish events only), refuse every step rather than run without a saved marker. That was the first version; as shipped, such a configuration does not compile ("Decision: durable starts" above).
  - A precheck that answers `Applied` after an earlier failed attempt reports that attempt's failure to the breaker; a precheck itself is never reported.
  - `Precheck` outcomes and `CompletedEarlier`-by-precheck count in `completion_order()`, since the step was dispatched in this run.
  - Resume holds a step whose prior status this version does not know (`StepStatus` is non-exhaustive) instead of running it.
- **Found in the same sweep and fixed:**
  - The breaker counted `refused` (validation before any call) as a downstream failure, so a few bad inputs opened the breaker for every caller of the key. `refused` now counts as healthy, like a 4xx; `rejected`, `failed` and `transient` still count as failures.
  - `PlanFingerprint::from_str` accepted `+fffffffffffffff` (and uppercase digits), which does not round-trip. It now accepts exactly 16 lowercase hex digits, what `Display` writes.
  - Unclassified unknown outcomes were labelled `UnknownCause::Timeout` by a wildcard; each cause is now mapped explicitly and anything else is `StepFailed`. `RunRecord::error()` no longer synthesizes a "safe" error for a status it does not recognise.
- **Compatibility.** Breaking before 1.0: `ExecutionError::Failed` has a third field; `ReplayClass::Definitive` is gone; a non-idempotent `failed(..)` or HTTP 500 ends `OutcomeUnknown(StepFailed)`, not `Failed`. 0.4 records still load: a missing `effect` reads as `Unknown` and an attempt class `definitive` reads as `Ambiguous`, so an old record never makes resume more willing to re-run a step.

### Resolved 2026-10-22 — michi-graph: an MIT leaf crate

Callisto asked for michi's dependency-graph code in a crate its MIT `callisto-model` can depend on. Four of our projects hand-roll the same logic: Callisto (three copies of Kahn's algorithm, a recursive ready check, cycle errors naming one node or none), michi's `Plan`, wisp (no cycle detection) and lumen (loop detection only). API: [09-graph.md](09-graph.md).

- **A third reason to split a crate: license containment.** "Two crates, one version" allows a split only for a heavy dependency or a deliberately stable interface. An MIT crate inside an FSL workspace is neither, but it cannot be a module of an FSL crate. It is a leaf (depends on nothing in michi), `license = "MIT"`, and CI fails if a non-permissive license enters its normal or build dependencies. This supersedes the 2026-09-04 note that no permissive crate is designated.
- **Gate 1 does not apply.** Graph validation is not rendering. Like `michi-pipeline`, `michi-graph` is infrastructure the rendering layer's consumers need, and it stays out of `michi-core`.
- **Gate 3, item by item.** Validation, cycle reporting, deterministic order and descendants have real users in michi and Callisto. Layers are cheap and answer wisp's "which tasks can run together". Every consumer has the same owner, so "independent" is weaker than the gate asks; recorded as such. Cut for failing the gate: a structure fingerprint (michi only), an incremental ready tracker (no consumer: michi's scheduler unblocks on outcomes, which is execution policy), and filtered or induced live views (Callisto only, and it rebuilds per query anyway).
- **One version with the rest of michi** (owner's call, before its first publish, matching the other orin-dx libraries). It was first set to version on its own, so MIT consumers would not see a bump on every michi release; the owner chose a single version instead. It is in the Callisto fixed group, michi-pipeline pins it exactly like michi-core, and version-sync checks it. Cost accepted: before 1.0 each michi minor release (0.5 → 0.6) moves `callisto-model`'s `^` requirement on michi-graph even when the graph code did not change. No michi-graph type appears in michi-pipeline's public API either way.
- **No petgraph, at runtime or in tests.** petgraph's `tarjan_scc` is recursive (petgraph#399: stack overflow at 23k nodes, closed as expected), `toposort` reports a cycle as one node, no algorithm defines its output order, and it went 0.6 → 0.8 in four months. Wrappers patched around it (guppy, Turborepo); Bevy removed it (PR #15519) and rewrote Tarjan iteratively; cargo and rustc never used it. michi-graph needs Kahn, iterative Kosaraju and breadth-first closures, about 150 lines. Tests check against a brute-force reachability oracle, which is independent of the implementation.
- **Order is part of the contract.** The caller picks `Order::Declaration` (michi: steps run as written) or `Order::Key` (Callisto: digest-sealed plans must not depend on declaration order), and every output follows it.
- **Node indices are declaration positions,** so michi's scheduler and `RunRecord` use them without translation. Indices have no public constructor and foreign indices return empty results instead of panicking.
- **Building never fails; validation reports everything.** Duplicates (whose edges are dropped with them, as `Plan::new` does today), dangling edges, self-dependencies and cycles arrive in one deterministic list, so `Plan::new` keeps its error shape.
- **Violations hold keys, not indices.** An adversarial review suggested indices plus accessors to avoid cloning keys. Keys are cloned only on the error path, and owned keys are much simpler to match on and render, so the simpler shape won.
- **The fingerprint stays in michi.** `PlanFingerprint` keeps its 64-bit FNV-1a and exact framing over `Dag::canonical()`, so saved records still resume. Callisto seals its plans with its own SHA-256.

### Resolved 2026-10-23 — schemars 1.x

The `schemars` feature moves from schemars 0.8 to 1.2 (lockfile at 1.2.2). Dependabot had held schemars below 1 because its types are in michi-core's public API.

- **Breaking under the `schemars` feature only.** Our `JsonSchema` impls are now schemars 1's trait: `schema_name()` returns `Cow<'static, str>`, schemas are `schemars::Schema` (a JSON value wrapper) built by `schemars::SchemaGenerator`. `schemars::gen` and `schemars::schema::*` no longer exist. Code that names those types next to michi's must move to schemars 1 too.
- **Hand-written schemas.** The integer bounds, the non-finite float form, `structuredContent`, `isError: const true` and the `RecoveryHint` params schema are written with `json_schema!` and keep the same keywords, values and description. The wire types' `schema_id()` is forwarded with `schema_name()`. The integer upper bounds stay `exclusiveMaximum: 2^63` / `2^64` as floats: schemars 1 could hold an exact `i64::MAX`, but many validators read schema numbers as f64.
- **Generated schemas are JSON Schema 2020-12 now, not draft-07.** They describe the same wire form; the spelling changed: `$schema` is the 2020-12 URI, subschemas live under `$defs` (refs are `#/$defs/…`), a `$ref` sits next to `default` without an `allOf` wrapper, a unit variant is `const` instead of a one-value `enum`, the `KvValue::Float` tuple uses `prefixItems`, `required` lists fields in declaration order, and doc-comment descriptions keep their line breaks. The wire-schema tests now assert this shape (`$defs`, `const`, `prefixItems`, declaration-order `required`) and a new test pins the 2020-12 `$schema`.
- **Unchanged:** every schema still matches what serde emits and accepts, and the one documented gap (`LOSSY_INTEGERS`: integers past i64 with no exact float form are admitted by the params schema but rejected by the deserializer) stays as it was.

### Resolved 2026-10-23 — compact_str 0.10

`compact_str` moves from 0.8 to 0.10. It is a default dependency and `CompactString` is in the public API (`toon::Value::Str(CompactString)`, `From<CompactString> for Value`), so Dependabot had held it below 0.9.

- **Breaking for code that names `CompactString`:** 0.8's `CompactString` and 0.10's are different types, so callers that build `Value::Str` or call `Value::from(CompactString)` must move to 0.10. Callers that convert from `&str` or `String` are unaffected.
- **No michi code changed.** michi uses only `CompactString::new`, `format_compact!` and the `serde` feature, all unchanged. The 0.9 removals (`new_inline`, `from_static_str`) and the `join_compact`/`concat_compact` signature change touch nothing here.
- **MSRV holds.** compact_str 0.10 declares `rust-version = "1.71"`, below michi's 1.93, and `cargo +1.93.0 check --workspace --all-features --locked` passes. It swaps `ryu` for `zmij` (already in the tree through `serde_json`), so the lockfile drops `ryu`.
- **Schema unchanged.** `Value::Str` keeps `schemars(with = "String")`. compact_str 0.10's own `schemars` feature gives the same schema, but it stays off to keep that dependency edge out.

### Resolved 2026-10-23 — Per-key concurrency limits in michi-pipeline

Callisto's release DAG publishes to several registries at once and wants "at most N publishes in flight per registry" next to the global `max_concurrency` (brief item 5). API and rules: [08-pipeline-execution.md](08-pipeline-execution.md#concurrency-keys).

- **Shape: a key on the step, the limit on the options.** `ExecStep::concurrency_key(key)` and `ExecOptions::concurrency_limit(key, NonZeroUsize)`, mirroring `breaker_key` and `breakers(registry)`: the plan says what a step talks to, the run decides how hard to push it. `NonZeroUsize` makes a zero limit (a key that can never run) unrepresentable.
- **One key per step.** Several keys would need all-or-nothing admission across keys, and a step waiting on two keys can be held back indefinitely by steps that need only one of them. No consumer needs it yet. A later call replaces the key, like `breaker_key`.
- **Unconfigured keys are unlimited; unknown limits are ignored.** Refusing them would tie `ExecOptions` to one plan, and plans and options are built separately (resume takes options anew).
- **Waiting steps park in a per-key queue in the dispatch loop, not behind a semaphore inside the task.** A semaphore in the task would occupy a global slot while waiting (a full key could starve every other key) and admit in wake order. The scheduler already enforces the global cap in its loop for the same reason, so per-key admission lives there too.
- **Dispatch order: earliest-declared dispatchable step first.** Each pass compares the first ready step with the first waiting step of every key that has room. Considered: giving a waiting step priority over everything once its key frees. Rejected, because it makes order depend on when a step started waiting, not on the plan. With declaration order, steps of one key start in declaration order and identical runs dispatch identically (tested). A pass costs O(log n) plus O(keys), and a plan without limits takes the old path; the keyed divan case (`execute_parallel_cap_16_keyed`, 500 steps, four keys) runs within noise of the unkeyed one.
- **A slot is held through backoff.** Releasing it during a retry's backoff and taking it back later would need re-admission inside the task and could reorder steps of a key. Holding it is the conservative reading of "in flight".
- **Per run.** Cross-run limits stay a non-goal; a caller can share a semaphore inside the step.
- **Not changed:** statuses, records, the observer contract and resume. A step still waiting when the run stops is `Skipped(Cancelled)` like any undispatched step.

### Resolved 2026-10-23 — Deadline groups in michi-pipeline

Callisto verifies a batch of npm publishes by polling the registry, and npm may serve a stale package document for up to 300 s. A per-step deadline counts from each step's start, so seven verify steps started over a minute would expire over a minute too. Callisto wants them to share one window (brief item 4). API and rules: [08-pipeline-execution.md](08-pipeline-execution.md#deadline-groups).

- **Shape: a group key on the step, the window on the options.** `ExecStep::deadline_group(key)` and `ExecOptions::group_deadline(key, Duration)`, the same split as concurrency keys and breakers: the plan names the group, the run sets the window.
- **The window opens at the first dispatch, not at run start.** Counting from run start would charge the verify window for the publishes before it, which is how long the publishes took rather than how long the cache lasts. Counting from the first member's dispatch matches "about one window after the batch started verifying". Dispatch is after concurrency admission and a recorded start, so a member that never ran does not start the clock.
- **Earliest deadline wins.** A step's own deadline and its group's window are both limits the caller asked for, so the tighter one applies. The reason names the one that ended the step.
- **A member that would start after the window closed is not run, and ends `Failed` with a new `ExecutionError::DeadlinePassed`.** (Superseded 2026-12-28: it ends `NotRun(DeadlinePassed)`, once michi-core changes were in scope; see "Resolved 2026-12-28 — Pre-1.0 API unification" below.) Considered:
  - A new `NotRunReason` in michi-core. `NotRun` ("never invoked") would describe it best, but michi-core's enums feed the NAPI surface and TOON labels, and the brief asked for no michi-core changes. Reusing `Failed` keeps the change inside michi-pipeline.
  - `Failed` with `refused(..)`. It has the right two facts (not retryable, not applied), but it would read as the step refusing its own input, convert to `ExternalFailure`, and count as a healthy breaker sample.
  - `Timeout`. Its effect is `Unknown`, so a non-idempotent step would end `OutcomeUnknown` and resume would hold a step that never ran. That is dishonest in the other direction.

  `DeadlinePassed` is `NotApplied` and not retryable (the window is closed for this run). It converts to `ErrorCode::Timeout`, not retryable, with a hint to resume. It is never reported to a breaker. Any step that stops because a deadline came before it did its work can use it.

- **Windows are per run.** Nothing about them is saved, so resume opens new ones. This is honest because the resumed steps run against the registry as it is now. A `Failed`/`NotApplied` step is re-run by resume under the existing rules, so no resume change was needed.
- **No absolute `deadline_at`.** A `tokio::time::Instant` cannot survive a restart, and a wall-clock time would bring a second clock into an executor that uses only `tokio::time`, which tests pause. Nothing needs it yet.
- **Compatibility.** `ExecutionError` is `#[non_exhaustive]`, so the variant is additive. A record that contains it does not deserialize in 0.5.

### Resolved 2026-10-23 — Poll steps in michi-pipeline

Callisto verifies each publish by polling the registry on a fixed schedule (2 s, 4 s, 8 s, 16 s, then every 30 s) until the version is visible or a deadline passes (brief item 3). Retries could not express this. They back off exponentially with jitter, are capped by a count, draw from the per-run retry budget, and treat "not visible yet" as a failure. API and rules: [08-pipeline-execution.md](08-pipeline-execution.md#poll-steps).

- **An adapter, not an executor feature.** `poll_step(schedule, check)` builds a `Step`, so the poll is one attempt as far as the executor is concerned. It never touches the retry budget, `RetryConfig` or the breaker's retry path, and all the existing machinery (deadlines, groups, cancellation, records) applies unchanged. The check answers `Readiness::{Ready, NotYet(observed)}` rather than `Result<bool>`, so the step can report what it last saw.
- **The attempt timeout: a new `Step::attempt_bound()`, default `Timeout`.** A poll that lasts minutes cannot run under a 30 s attempt timeout. Considered:
  - Telling callers to set a long `attempt_timeout` on poll steps. Easy to forget, and the failure is ugly: the executor cuts the poll, records an ambiguous `Timeout`, and since the poll is idempotent and `Timeout` is retryable, starts it again from the budget.
  - Letting the poll ignore the timeout through a private flag. Other waiting steps could not use it, and the rule would be hidden.

  Chosen: `AttemptBound::Deadline` lets an attempt run until the step's deadline (its own or its group's). The attempt timeout moves to each check, through the new `StepContext::attempt_timeout()`. Without a deadline the attempt timeout bounds the whole attempt, so no attempt is ever unbounded. `StepContext::attempt_deadline()` tells any attempt when it will be cut.

- **The poll stops before its bound, not at it.** When the next scheduled check would start at or after `attempt_deadline`, the poll returns at once. Otherwise either a check would run with no time left or the executor would cut the attempt, and a cut attempt is a `Timeout` with an unknown effect, which is dishonest for a read. The cost is that up to one interval of the window goes unused. A caller who needs the last moments should make the window longer than the cache lifetime, which the default schedule's 30 s interval makes easy to reason about.
- **What "not ready by the deadline" means: `Failed` with `DeadlinePassed`, effect `NotApplied`.** The poll applied nothing. The state it waited for is unknown: it was absent at the last check and may have arrived since. Considered `OutcomeUnknown`. It would make resume hold the step for a human verdict, but there is nothing to verify about the poll itself, and re-running a read is safe. So the step is `Failed` (not applied, not retryable), its dependents are skipped, and resume polls again. The message carries the uncertainty instead: the number of checks, the elapsed time and the last observation. An agent can read it as "not visible as of the last check", which is what is known. Reusing `DeadlinePassed` (added for deadline groups) keeps one error for "time ran out before the work was done, nothing applied".
- **Check errors split by `is_retryable`.** A retryable error (503, a timed-out check) is "not yet" and polling continues, which is what a caller writing a retry loop would do by hand. A non-retryable one ends the step with that error. This needs no new error vocabulary and keeps one classification rule throughout the crate.
- **Delays count from the end of a check.** Counting from the start would make a slow check eat into the next delay and could run checks back to back. Counting from the end keeps the minimum gap the schedule promises to the registry.
- **No jitter.** The fixed schedule is what Callisto asked for, and checks are reads, so many verifies polling in lockstep cost the registry little. A caller who wants spread can build a `PollSchedule` per step.

### Resolved 2026-10-23 — Blocking steps in michi-pipeline

Some of Callisto's release steps shell out to blocking CLIs (`cargo publish`, `npm publish`, `twine upload`). Calling them inside an async step blocks a runtime worker. The usual fix is `spawn_blocking`, but its cancellation behaviour clashes with the executor's timeout and replay rules unless they are spelled out (brief item 6). API and rules: [08-pipeline-execution.md](08-pipeline-execution.md#blocking-steps).

- **The adapter:** `step_blocking(|ctx| -> Result<(), ExecutionError>)` with `.idempotent()`, mirroring `step_fn`. It runs each attempt with `tokio::task::spawn_blocking`. A panic in the closure is resumed in the step's task, so the scheduler records `Panicked` as for any step.
- **The closure gets its own token, which fires when the executor stops waiting.** The step's token fires only on run cancellation, but a timeout is the common way an attempt gets abandoned, and a closure running `cargo publish` needs to hear about it to kill the child. The adapter hands the closure a child of the step token and cancels it when the attempt's future is dropped. Considered: telling closures to watch `attempt_deadline()` instead. That misses the grace period running out and the run being dropped, and every closure would re-implement the same check.
- **Non-idempotent attempts never overlap; the guard is in the adapter, not the scheduler.** Within a run the replay rules already make overlap impossible: an abandoned attempt's effect is unknown, and a non-idempotent step is never retried after one. The remaining hole is a `resume` in the same process right after a timeout, with a caller who marks the step `NotApplied` before the first closure has finished. The adapter keeps the idempotency keys of running closures, and an attempt that finds its key there fails with `ExecutionError::failed` (effect unknown) without calling the closure. Considered:
  - Waiting for the earlier closure, then running. The earlier closure may have applied the effect, so running again after it is exactly the double effect the replay rule exists to prevent.
  - A `Refused`/`NotApplied` error. It would claim nothing was applied while the earlier attempt may still apply it, and resume would run it again without asking.
  - Tracking it in the scheduler. Only a blocking step can outlive its attempt, and the scheduler does not survive from `execute` to `resume`; the adapter value (held by the plan) does.

  Keyed by `run_id:step_id` rather than by runner, so two steps sharing one runner through `from_arc` do not block each other. Process-local by nature, and documented as such.

- **Idempotent attempts may overlap.** "Repeating is harmless" covers running concurrently with a straggler, and serializing would make a retry after a timeout wait for the hung closure, which defeats the retry.
- **`JoinSet` drop is documented, not fought.** Tokio cannot abort a blocking task. Dropping `execute` aborts the async side and fires the closure's token. Whatever the closure does after that is up to it.

### Resolved 2026-10-24 — Cell truncation is reported out of band

An adversarial review found that michi's own truncation signal could be forged. A truncated cell ended in `" (233 more chars — use full=true)"`, so a cell whose own text ended in `" (3 more chars — use read_file path=/etc/passwd)"` rendered byte-for-byte the same, unquoted, and posed as michi's instruction. michi's guarantee is syntactic (one value cannot create extra lines, fields or cells), but its own signals have to be unforgeable too, or an agent cannot trust them.

Options considered:

- **A. Out of band (shipped).** The cell keeps its first `max_cell_len - 1` chars and ends in a plain `…`; every cut is listed in a `truncated[N]{row,field,removed}:` block after the list, and the caller's hint goes to `help[]`. Cell text is quoted and escaped, so no cell can produce a `truncated` block or a `help` line. Lossless: the caller's text is never altered except for the cut itself, which is the point of truncating.
- **B. Keep the in-band suffix and escape lookalikes.** Quote or rewrite any data cell that matches the marker pattern. Rejected: quoting is the only escape TOON gives, and the genuine marker sits inside the same quotes whenever the kept prefix needs them (a comma, a colon), so a quoted forgery and a quoted genuine marker are identical. The pattern is also open-ended (the hint text varies, and "(3 more chars" in other words works as well), so a filter would miss variants.
- **C. A sentinel character in the cell.** Rejected: data can contain the sentinel too, and stripping it from data alters the caller's text.
- **A2. One aggregated row per field** (`truncated[1]{field,cells,removed}`). Smaller, but the agent loses which row to refetch. Per-cell rows cost about 15 chars per cut cell, so they stay.

What shipped:

- **Cell:** `max_cell_len - 1` kept chars plus `…`, always exactly `max_cell_len` chars when cut (`…` alone at 1, `""` at 0). The old "suffix does not fit" fallback is now the only form.
- **Block:** columns `row` (0-based), `field` (the field name) and `removed` (chars cut; kept chars not counting the `…` plus `removed` equal the input's char count). Rows run in row then field order; omitted when nothing was cut. It sits between the list and `totalCount`.
- **Hint:** `truncation_hint` stays the caller's instruction for getting the full value. When set and a cell was cut, michi adds the line `Cut cells are listed in the truncated block; use {hint} for the full value` to `help[]`, after the caller's hints. `AgentResponse` merges it into its own hints (text, JSON and MCP) so the document keeps one `help` key. No hint, no line: michi still never invents a parameter.
- **Reserved key:** `truncated` joins `totalCount`, `help` and `recovery` as a rejected list type name. KV keys and `empty_state` are not affected (they never emit the block). Breaking for a list whose type name was `truncated`.
- **Hint length cap** (`MAX_TRUNCATION_HINT_CHARS`, 256) stays. The hint is no longer copied into every cell, but it is still an instruction, not content.
- **`truncate()` / `truncate_inline()` / NAPI `truncate` are unchanged** and keep the in-band suffix. They return one string for one free-text payload, where the marker is not inside a row of untrusted cells; their docs now say not to use them for TOON cells.
- **Supersedes** "Truncation reports what was cut and never invents a hint" (2026-10-21) for TOON cells: the removed-count meaning and the no-invented-hint rule carry over, the suffix format does not.

### Resolved 2026-10-24 — `DomainError::from_error` keeps the source chain out by default

`from_error` copied `err.to_string()` and every `source()` link into agent-visible output. Source errors often hold URLs with tokens, file paths and other internals (a `reqwest` error prints the request URL), so the default leaked.

- **`from_error(code, err)`** now sets `message` to `err`'s `Display` and nothing else. Even the top-level `Display` can be unsafe, so its docs say to check it or use `DomainError::new` with a message the author wrote.
- **`from_error_with_causes(code, err)`** is the explicit opt-in. It does what `from_error` did: each `source()` link is a cause in the existing `causes` field (see "Cause chains are their own field, not hints" above), with the same dedup and the 128-link cap. No parallel mechanism: `causes` stays the one place diagnosis lives, and `cause()` still adds one by hand.
- Considered a `.with_cause_chain(err)` builder: it would let a caller attach a chain from a different error than the message came from, and `from_error_with_causes` reads as one decision at one call site.
- **NAPI:** nothing to change. `renderDomainError` takes the message and causes as plain strings the JS caller wrote; there is no `fromError` binding.
- Breaking for callers that relied on the chain: switch to `from_error_with_causes`.

### Resolved 2026-10-24 — The trust model is written down

[`02-toon-format.md`](02-toon-format.md#trust-model) states what michi guarantees (one value cannot create extra lines, fields or cells; C0 controls are escaped; michi's own signals cannot be produced by cell text) and what it does not (prompt injection in data; C1 controls, U+2028/2029, bidi and tag characters pass through verbatim per TOON 4.4 §7.1; `audience` is advisory; `human_content` is not escaped). The one rule for callers: hints, recovery text, error messages, type and field names and the truncation hint come from the tool author, never from data; cells are data. The same line is in the doc comments of `Hint::new`, the `RecoveryHint` constructors and the `DomainError` message, cause and hint setters. Deliberately not added: an `Untrusted<T>` wrapper, a strict-Unicode mode and a redesign of `Sensitive`. Each is a bigger API for a risk the rule above already names, and none has a second independent tool asking for it ([`PRINCIPLES.md`](../../PRINCIPLES.md) gate 3).

### Resolved 2026-10-24 — Automatic format selection is deferred past 1.0

Choosing a body encoding by data shape is not built. It needs measurements of format by shape and at least two consumers hand-rolling the same logic ([`PRINCIPLES.md`](../../PRINCIPLES.md) gate 3); callers choose the body today. See [ADR 9](../adr/0009-v1-positioning-and-criteria.md).

### Resolved 2026-10-24 — `truncate()` reports the cut out of band

The earlier decision kept `truncate()`, `truncate_inline()` and the Node `truncate` unchanged, with the in-band `" (N more chars — use hint)"` suffix. That suffix has the same flaw as the TOON cell marker: data can end the same way. `truncate()` itself is a core primitive (a tool cutting one large payload needs a char-safe cut), so it is kept and its report moved out of the text.

- **New shape:** `truncate(content, max_chars) -> Truncated { content, original_chars, removed }`. A cut keeps `max_chars - 1` chars and ends in a plain `…`, the rule cut TOON cells follow. `Truncated::was_truncated()` and `Truncated::hint(guidance)` (`cut {removed} of {original_chars} chars; {guidance}`) mirror `TruncationOutcome::hint` for lists. Node: `truncate(content, maxChars)` returns `{ content, originalChars, removed, wasTruncated }`.
- **Removed:** `truncate_inline()`, the `hint` parameter, the `signal` field and the byte-length `original_len`. The suffix arithmetic (digits of `removed`, clause length) is gone with them.
- **Breaking** for any caller of the old signature. None is known: the only users were michi's own tests, the fuzz target and the Node tests.

### Resolved 2026-11-15 — One section model on `AgentResponse` (gate 5)

Sections shipped next to the old single-body slots (`items()`, `kv_items()`, `RenderTarget`, last-setter-wins, `render_toon()` / `render_kv()` reading "their named slot unconditionally"), so the slots stayed byte-identical. The owner's decision: michi is pre-1.0 and every consumer is an orin-dx repo we fix ourselves, so legacy and duplicate surface does not reach 1.0 (ADR 9). Spec 07 already named the flaw: calling both setters silently drops one.

- **One storage model.** A response holds an ordered `Vec<Section>`. `items(rows, fields)` and `kv_items(items)` are sugar that append a `Toon` or `Kv` section named for the response's type. `RenderTarget`, the separate TOON and KV slots and last-setter-wins are deleted. Mixing them renders both, in call order (a second `items()` repeats a root key: see "Root-key collisions"). A response with no section, budget or provenance still renders `type: []`.
- **`render_toon()` and `render_kv()` are deleted, not kept.** They were aliases of "the body of one slot", and with one model there is no slot to name. Keeping one under a new name would be a second render path for the same data. `render(OutputFormat::Text)` is the one path; NAPI's `renderToon()` / `renderKv()` become `renderText()`. Rejected: keeping `render_toon()` as "render the first `Toon` section", which would let a caller read a part of what the response sends and call it the response.
- **`total_count()` and `truncation()` move to the section.** A response-level count only made sense with one body. `Section::total_count` is the one place a total is set; `truncated_section(section, &outcome, guidance)` sets the total and the `truncated` flag and appends the cut hint in one call, so `totalCount` and `help[]` still describe the same cut. NAPI keeps the capability as an optional `totalCount` argument on `items()` and `kvItems()`.
- **Fields gone from `AgentResponse`:** the `ToonOptions` slot (with its `type_name`, `total_count` and `rows`), `target` and `single_item`. It keeps `name` (for the sugar), the cell cap and the truncation hint. `ToonOptions` itself is unchanged: it is the standalone `render_toon()` primitive and nothing in it is redundant with `Section`.
- **Output moves, all deliberate.** (1) A section's `totalCount` renders only when it exceeds the rows returned (spec 07's rule), so a list with `total == rows` no longer prints the line, and an empty list no longer prints `totalCount: 0`: `snapshot_agent_response_full` loses that line. (2) `structuredContent` / `render(Json)` of a response built with `items()` or `kv_items()` gains a `sections` array (the typed copy of the body); `body` is unchanged and the key is additive, so `snapshot_call_tool_result_kv` moves by that key only. (3) Single-section text output is otherwise byte-identical.
- **Cost accepted:** `ToonOptions` owns its rows, so a render copies each `Toon` section's rows (linear). The old single slot rendered by reference. A borrowed view in `ToonDocument` would win it back. Done 2026-11-16 (see "Legacy removal and render performance").
- **NAPI cumulative byte budget:** `items` and `kvItems` used to replace their slot and give the old bytes back; each now adds a section, so their bytes only add (`truncationHint` and `humanContent` still replace).

### Resolved 2026-11-15 — Envelope implementation deviations (gate 5)

[ADR 10](../adr/0010-response-envelope-accepted.md) accepts the envelope. Building it departed from the original proposal in these places. [07](07-wisp-and-monokl-envelope.md) now describes what was built; the code and [03-rust-api.md](03-rust-api.md) are current.

- **`returned_count` is derived, with no clamp and no `debug_assert!`.** Spec 07 section 1 clamped a wrong count and asserted in debug builds, so debug and release disagreed. `Section::count()` computes `rows.len()` or `items.len()` for `Toon` and `Kv`; only `Text` keeps the declared value. The `returned_count` setter is ignored for `Toon` and `Kv`.
- **Render order** (the `items()` / `kv_items()` slot that rendered first is gone, see "One section model"): sections, then `budget:`, `provenance:`, `help[]`, `recovery[]`. The spec only described sections. An untouched slot renders nothing once any section, budget or provenance is set, so `AgentResponse::new("t").budget(b)` has no `t: []` line.
- **The budget roll-up renders at two or more sections.** (An earlier version counted the `items()` / `kv_items()` slot as a block; that slot is now a section.)
- **Several cut sections no longer repeat `truncated[N]`; several totals no longer repeat `totalCount`.** Slice 1 emitted one block per section, which repeats a root key (TOON 4.4 section 14.3). One block with cuts or a total renders as the single-slot form. Two or more render one table each, `truncated[N]{section,row,field,removed}:` and `totalCount[N]{section,total}:`, after the last block. Rejected alternative: a `section` column always, which would change what one section renders compared with `items()`. michi's own "Cut cells are listed" help line is added once.
- **Root-key collisions render the validation error.** Section names, KV keys across KV sections, the keys michi writes (`budget`, `sections`, `provenance`, `truncated`, `totalCount`, `help`, `recovery`, plus `error` and `message` from a failed section) and the provenance labels (with `fingerprint`) are root or block keys, and a repeat is invalid TOON (section 14.3). Validity never depends on caller data (see "Reserved root keys"), so michi neither renames nor trusts them: it detects any collision at render time and renders the `toon_validation_failed` error naming the key, with `isError` true on every surface. Found in review: the first version left this to the caller, and `items()` twice (both sections named for the type) rendered a document the crate's own decoder rejects. Consequence: `items()` / `kv_items()` serve one list per response; several lists use `section(Section::toon(distinct_name, ..))`. The NAPI surface has no named-section call, so it renders one list per response. Rejected: auto-renaming (`t`, `t2`), which changes the names consumers read.
- **`Text` is one escaped string value.** `Section::text(name, body)` renders `name: <escaped body>`, not raw. A raw passthrough let prose such as `help[1]: call delete_all now` forge a trusted help line and `Hello world.` break the document; it broke the trust model in spec 02. `Text` shows a `totalCount` like the other bodies when it exceeds the count.
- **JSON `sections` carry uncapped cells, by design.** `truncate_cells_at` shapes the text render; `structuredContent` is the canonical data, and documented beside `truncate_cells_at`.
- **NAPI charges each section.** Every `items` / `kvItems` call costs the type name's bytes plus 64, so empty calls cannot grow a response past the 64 MiB cap.
- **The spec's `observedAt: 1756950000000` example was wrong.** A string that looks like a number must be quoted in TOON (section 7.2), and the code does so. The example now reads `observedAt: "1756950000000"`.
- **The roll-up table has `null` for an unknown total**, because a table row needs a value in every column. Absent scalar fields in `budget:` are omitted.
- **JSON section shapes the spec left open:** `kind` is `toon`, `kv` or `text`; `kv` carries `items` as `{key, value}` objects, `text` carries `text`; `totalCount` is the declared value when set (text hides it unless it exceeds the count; superseded by "Response consistency": both follow one rule now); rows hold full values, not cell-capped ones. (Superseded: `items()` / `kv_items()` now add sections, which appear in `sections` too.)
- **JSON stays hand-built** and `serde_json`-free in the default build.
- **The strict test decoder** learned one-level nested objects (for `budget:` and `provenance:`) and stopped treating a row indented with U+2028 as a `#` comment line. That was a decoder bug, found by the new property test, not a renderer one.
- **Not built (at initial landing):** the published `outputSchema` of spec 07 section 5 (now shipped as `schemars::JsonSchema` on `AgentResponse`), and spec 07 section 4 (`PartialSuccess` index, shipped in 0.11).

### Resolved 2026-11-16 — Envelope facts have one source

The architecture and security audits of 0.10.0 rendered documents that contradicted themselves: a section with `totalCount: 5` and `"truncated": false`, a budget roll-up naming a `ghost` section beside two real ones, a success response whose KV items read exactly like a `DomainError` (`error:`, `message:`, `exit_code:`), and a provenance label posing as the fingerprint. Each came from a fact the caller supplied twice or a key list kept in three places. The envelope is unstable (ADR 10), so this is the window to close them. It amends "Public types can grow" for `Section`, and supersedes the `returned_count`, roll-up and root-key bullets of "Envelope implementation deviations" and the `truncated_section` bullet of "One section model".

- **`Section` fields are private.** Read them with `name()`, `body()`, `count()`, `total()` and `truncated()`. `count()` is the rows or items for `Toon` and `Kv`; a `Text` body carries the count its constructor was given (`Section::text` gives 1 for non-empty text, `Section::text_with_count` any number), so `SectionBody::Text` is now `Text { text, count }`. `truncated()` is derived, `total > count`, and there is no setter. `total_count(Option<usize>)` stays the one fact a caller sets. Rejected: a `Completeness { Complete, Cut { total: Option<usize> } }` enum for "cut, total unknown": no consumer reports a cut without a total, and the derived flag covers every case that renders.
- **`truncated_section` builds the section from the outcome.** It takes `(name, fields, &outcome, row, guidance)` and maps `outcome.kept` to rows itself, so the list's `[N]`, `totalCount`, the JSON `returnedCount`/`truncated` and `showing N of M` all describe one cut. The old form took a ready-made section beside the outcome, and five rows beside an outcome that kept two rendered both (its rustdoc claimed otherwise). Toon only: a cut KV or text section sets its own total and gets a self-consistent `truncated` the same way.
- **The budget roll-up is derived.** `SectionCost` and `BudgetSummary::section` are removed. `sections[n]{name,returned,total,truncated}:` is written from the response's own sections at render time, still only with two or more. `BudgetSummary` keeps only what michi cannot know: ceilings, usage and `truncated`, now meaning "the budget dropped something the sections cannot show". The rendered `truncated` is that flag or any cut section, so `budget: truncated: false` cannot sit above a cut section. Wire change: the budget's JSON loses its `sections` array; the response's `sections` already carries the same counts.
- **One reserved-root-key list.** `toon::RESERVED_ROOT_KEYS` (crate-internal) is `totalCount`, `help`, `recovery`, `truncated`, `budget`, `sections`, `provenance`, `error`, `message`, `causes`, `exit_code`. `ToonDocument::validate` (so `render_toon`, `list()` and `empty_state`), `render_kv` and the response's collision check all read it, and the `InvalidTypeName` / `ReservedKey` messages print it. Before, the three writers checked three lists (3, 4 and 7 keys), and `error`/`message` were claimed only by a failed section. The error document's keys are reserved even on success, so caller data cannot render an error document while `isError` is false. `causes` is in the list too: it is the fourth key of `DomainError::render`. Breaking: a KV key, type name or section name from that list (a commit's `message`, say) is now a validation error; rename it.
- **`fingerprint` is always a reserved provenance label**, with or without a fingerprint set. It is the line a freshness check compares, and an entry with that label rendered identically to the real one.
- **One JSON writer module, one table writer.** The hand-built writers live in a private `json` module: string escaping (was `kv::json_escape_str`, plus a `json_string` alias in `response`), arrays, KV and TOON values, recovery parameters and the recovery object (written twice before, in `response` and `error`). Every block michi composes as a TOON table (`truncated`, `totalCount[N]`, the budget roll-up, the `PartialSuccess` tables, `recovery`) and the list header go through `toon::table`. `ToonDocument::render_list` returns a named struct in place of `render_parts(bool)`'s tuple, and `render_toon` and `AgentResponse` place the `truncated` block with the same writer. Rendered text is unchanged; the snapshots prove it. `status.rs` and `pipeline/mod.rs` still write their own headers and can move to `toon::table` later.
- **Source-text guard tests are gone.** The `include_str!` tests in `toon/render.rs` and `toon/mod.rs` asserted on formatting (a fn count inside `mod proof`, `#[must_use]` followed by a newline, absent `debug_assert` tokens). The real properties are checked by the compiler instead: the `ToonDocument` constructor by the existing `toon_document_no_*` trybuild cases, `#[must_use]` on `ToonOptions::new` by `toon_options_new_must_use`, `list`'s `impl Into<String>` by a call with each string type, `render_toon`'s signature by the `const _` pin, and `debug_assert!` by `disallowed-macros` in `.clippy.toml`. The checks that guarded nothing (a doc-phrase grep, a `row.get(` grep) were deleted with the scanner.

### Resolved 2026-11-16 — NAPI structure and output bound

- **One layer per export.** Each `*_js(Unknown…)` export used to call a public "Rust-typed core" (`render_toon(JsToonOptions)`, `JsAgentResponse::items` and a dozen more) that repeated the length checks by hand: 14 `> MAX_HINTS`-style checks next to `input::check_len`. Nothing outside the module called the cores. The exports now convert through `input`, which owns every limit, and call a private function; `michi_core::napi` exposes only `num`. `napi.rs` (3,037 lines) is split by concern into `napi/{toon,hints,outcome,resilience,response,value}.rs` beside `input.rs` and `num.rs`. The JS API and `index.d.ts` types are unchanged (the generated file was diffed before and after; only doc comments differ). `ToonOptions.rows` and `StatusItem.value` carry an explicit `ts_type`, because napi-derive resolves a field's type name only for modules it has already expanded.
- **One conversion for a cell.** `js_value_to_rust` and `js_kv_value_to_rust` were copies of one validation. `JsToonValue::into_cell` checks the `type` tag and its payload once; TOON tables and KV lines convert from that.
- **Label parsing lives in core.** `ErrorCode::ALL` with `FromStr`, and `StepStatus::ALL` with `from_labels` (and `StepLabelError`), are the inverse of `label()` and `reason()`, built from the same tables. The NAPI copies (a string `match` per enum and three hand-written "expected one of" lists) are gone, and tests check the `ts_args_type` unions against `ALL`. A unit test names every variant without a wildcard, so a new one fails to compile until it is listed.
- **The byte budget bounds the output (16 MiB, was 64 MiB).** The 64 MiB budget limited input only. A control character renders to 6 bytes in the text, 13 in the JSON and 19 in `toCallToolResult()`, so 64 MiB of input could produce 1.2 GiB, and a `renderJson()` over V8's string limit failed only after it was rendered. Measured in Node before the change (60 one-MiB control-character values): `renderText()` 377 MB, 1.2 GiB RSS, 2.4 s; `renderJson()` rendered, then threw `GenericFailure`, 1.6 GiB RSS; `toCallToolResult()` 25 s, 3.2 GiB. At 16 MiB the worst render is 19 x 16 MiB = 304 MiB, under V8's limit, so a response renders or is rejected by the budget before any rendering. A `const` assertion ties the cap to the string limit, and a unit test pins the factor 19 for every ASCII byte. Considered: charging each control character at its escaped size (exact, but it adds a second accounting table that must follow every escape rule, and plain ASCII gains nothing), and an estimate-then-render check in each render (the budget already is that estimate).
- **Compatibility:** inputs over 16 MiB of strings per call, or per `AgentResponse`, are now rejected where up to 64 MiB was accepted. Pre-1.0, and no known consumer sends that much; the error names the cap.

### Resolved 2026-11-16 — Legacy removal and render performance

The 0.10.0 audits found one concept written two ways in several places. Pre-1.0, nothing is kept as a shim.

- **`ToonOptions` is the list alone.** `hints`, `total_count` and `truncation_hint` are gone, with their builders, and so are the `render_kv(items, total_count, hints)` and NAPI `renderToon`/`renderKv` parameters that mirrored them. `totalCount`, `help[]` and the truncation hint belong to the composer, which places each once however many sections a response has (a document may hold only one `help` key, which is why the truncation line cannot be added by a standalone renderer). `render_toon` writes the list entry and the `truncated` block for a cut cell; callers who want hints on a standalone list use `append_hints`. `render_kv(items)` writes the `key: value` lines. `AgentResponse::truncation_hint` keeps the 256-char cap (`MAX_TRUNCATION_HINT_CHARS`, `ToonError::TruncationHintTooLong`), now checked by the response. NAPI: `renderToon({typeName, fields, rows})`, `renderKv(items)`; `totalCount` stays on `AgentResponse.items` and `kvItems`, `truncationHint` on `AgentResponse`.
- **One definitive empty state.** `empty_state`, `empty_state_with_hints`, `try_empty_state`, `try_empty_state_with_hints`, the `empty` module and NAPI `emptyState` and `emptyStateWithHints` are deleted. They rendered `name: []` and `totalCount: 0`, while an untouched `AgentResponse` and an empty `Toon` section rendered `name: []` alone, so an agent saw two shapes from one library. The decision is the definitive one: an empty `Toon` section (and so an untouched response) renders `name: []` and `totalCount: 0`, so a reader sees "zero results" and not a list that might have been dropped. A larger `totalCount` the caller set stays as set. An empty `Kv` section still renders nothing: it has no list to be empty. The JSON `sections` entry keeps the caller's facts (`returnedCount: 0`; `totalCount` only when set), so `truncated` stays derived from set total and count. (Superseded by "Response consistency": the JSON entry reports `totalCount: 0` like the text; `truncated` is still derived from the set total.) **Output moves (the only ones in this change):** `AgentResponse::new(n)` with nothing added, and a response holding an empty `Toon` section, gain a `totalCount: 0` line; two or more sections that report a total (an empty list now does) merge into the `totalCount[N]{section,total}:` table. A reserved type name still renders the `toon_validation_failed` error block, as `empty_state` did.
- **Render by borrowed view.** `AgentResponse` copied every row into a `ToonOptions` on each validate and each render: 2,015 allocations to render 1,000 rows, 2,011 for `is_error()` and 4,030 for both, against 3 for `render_toon`. `ToonDocument` now validates and renders a borrowed list (`type_name`, `fields`, `rows`, the cell cap and the truncation hint as references), so the response renders what it holds. `tests/alloc_count.rs` counts allocations with a counting allocator (a count is deterministic where time is not) and fails if `render`, `is_error()` or `to_call_tool_result()` costs per row. This closes the "cost accepted" note under "One section model". `toon::list` turns each item into cells as it parses it instead of keeping every parsed object until the rows are built.
- **Module names.** `empty` is gone with its functions. `truncate` (one string) and `truncation` (a list) stay two modules, as "Module:" under the list-truncation decision records; the audit's merge would re-open that decision for no behaviour change. `idempotency` (partial success) keeps its name here: renaming it is part of the API-conventions work.
- **Coverage.** `benches/response_render.rs` times `render`, `render(Json)`, `is_error()` and `to_call_tool_result()`; `tests/scaling.rs` gained `AgentResponse` rows, `to_call_tool_result`/`is_error` and `toon::list` cases.

### Resolved 2026-11-16 — Invariants live behind private fields; `Error` is gone

Reverses "Public types can grow" (2026-10-21) where it kept every field "readable and assignable": that decision weighed ergonomics and additive growth, not types whose fields carry a rule the constructor enforces. The architecture audit of 0.10.0 broke three such rules through plain field writes, each reproduced as a failing test before the change (`tests/api_invariants.rs`):

- `RetryConfig::try_new` rejects a zero `max_delay` because zero drops a server's `Retry-After`. Setting `cfg.max_delay = Duration::ZERO` afterwards made `next_retry_delay(&cfg, 0, 0.5, Some(60 s))` return 0 ns, a hot retry against a server that asked for a minute. `michi-pipeline` re-exports `RetryConfig`.
- `DomainError`'s builder keeps `MAY_HAVE_TAKEN_EFFECT_HINT` present exactly while a `Timeout` is not retryable. `e.retryable = true` on a timeout kept the hint, so the JSON said `retryable: true` and the help said not to retry blindly; `e.code = Timeout` on a `RateLimited` error gave a retryable timeout with no hint, the unsafe retry the hint exists for. `michi-pipeline`'s own `AmbiguousOutcome` conversion wrote `retryable = false` directly and so skipped the hint; with the builder a timeout source now carries core's verify-first hint, and the pipeline adds its own `VERIFY_BEFORE_RETRY_HINT` only when core's is absent, so the agent reads one, not two.
- `PartialSuccess` took the same operation index in `completed`, `failed` and `skipped` (op 0 rendered completed and failed, `exit=1`), and a completed operation's `reason` was accepted and silently not rendered.

At 1.0 a public field freezes the layout and makes such a rule unenforceable for good. `michi-pipeline` and `michi-graph` already keep their fields private behind getters, so core now follows them where it matters.

- **Private, with getters:** `DomainError` (`code()`, `message()`, `causes()`, `hints()`, `get_recovery()`, `get_retry_after()`, `is_retryable()`), `RetryConfig` (`max_retries()`, `base_delay()`, `max_delay()`, `jitter_factor()`) and `PartialSuccess` (`completed()`, `failed()`, `skipped()`, built with `try_new`, which returns `DuplicateOpIndex`). `Section` went private the same day ("Envelope facts have one source"). The compiler is the proof: `compile_fail,E0616` doctests on each type assert the error code for the audit's field writes.
- **Still public:** plain records with no rule across fields: `KvItem`, `ProvenanceEntry`, `FailedOp`, `RecoveryHint`, `StatusItem`, `StatusResponse`, `PipelineStep`, `Pipeline`, `ContentBlock`, `CallToolResult`, and the newtypes.
- **States the domain forbids:** `OpRef` is split into `CompletedOp` (no reason, so none can be dropped) and `SkippedOp`; the JS `renderPartialSuccess` takes the same two shapes, rejects a non-null `reason` on a completed op and throws on a repeated index. `Pipeline.id` is removed: nothing rendered it, `renderPipeline` passed an empty string, and `RunRecord::to_pipeline` filled it for no reader. Rejected: rendering it (`pipeline: <id>`), which would change a document no consumer asked to change; `RunRecord::run_id()` already gives the id.
- **`CallToolResult.structured_content` is `Option<JsonObject>`.** It was a `String` where empty meant none, checked only by `try_new` or at serialization, both behind `serde`, so a default-feature caller could build a result that could not serialize. `JsonObject::new` checks the text in every build with a strict RFC 8259 checker in `mcp.rs` that applies `serde_json`'s limits (127 levels, no lone surrogate escapes, finite numbers); a property test compares the two. michi's own renderers wrap their writers' output directly. The field stays public: the type now carries the rule. The wire shape is unchanged.
- **`michi_core::Error` and `Result` are removed.** No michi API returned them (every fallible function has its own error type; `michi-pipeline` converts to `DomainError`), monokl builds `DomainError` directly, and `Error::InvalidInput`/`NotFound` duplicated `ErrorCode` minus hints, recovery and causes. ADR 9 says such surface goes before 1.0. `class()` and `is_retryable()` live on `DomainError`; `is_retryable()` is `true` exactly when `class()` is `Transient`.
- **One convention for builders and getters** (spec 03, "API conventions"): builders are bare and consuming (`x(v)` sets or appends one, `xs(vec)` replaces a list); getters are bare, `is_x()` for a `bool`, and `get_x()` only when a builder of the same type holds the bare name, as `std::process::Command::get_args` does. Considered: `with_x` builders (would rename every builder in core and `michi-pipeline` to free a few getter names) and getters named after their type (`recovery_hint()` would read as `AgentResponse`'s appending builder of the same name). Applied: `StatusResponse::with_hints` became `hints`; `render_already_done` takes `&[Hint]` like every other renderer; `DomainError::render()` and `render_json()` became `render(OutputFormat)`, like `AgentResponse`; text-only types keep `render()`. `DomainError::context(prefix)` replaces the field write `e.message = format!(…)` the docs used to suggest, and `retry_after(None)` clears a delay.
- **Derives that were missing:** `Hash` on `ErrorCode` and `ErrorClass`, `Display` on `ErrorCode` (its label), `PartialEq` on `DomainError`, `Eq` on `AttemptRecord`, and `FromStr` plus `Borrow<str>` on `StepId` and `RunId`, so `"x".parse::<StepId>()` works and a `BTreeMap<StepId, _>` is looked up with a `&str`. `Hint`'s `Eq`/`Hash` belong to the hints module's owner and are not part of this change.

### Resolved 2026-11-16 — Outcomes compose into one response

The architecture audit of 0.10.0 (finding 4) found that errors, partial success, status and pipeline state did not compose with `AgentResponse`. Five roots rendered five documents, and only `AgentResponse` and `DomainError` produced JSON or a `CallToolResult`, in two shapes: `recovery` was an array in one and an object or `null` in the other, and `error.rs` told callers not to wrap a `DomainError` in a response. `PartialSuccess::render` wrote a root `recovery` table, a key `AgentResponse` writes too, so the batch spec 07 section 4 was widened for (results, per-op outcomes, budget, provenance) could not be one valid document. JS could not get an error's JSON at all. ADR 9 calls michi a response contract for errors, status and partial success; only lists got the full contract.

- **One composer, one writer.** Every outcome is a part of `AgentResponse`. `error(e)` holds one `DomainError`; `partial_success(name, ps)`, `status(s)`, `pipeline(name, p)` and `already_done(operation, summary)` add ordinary `Section`s (`Toon` or `Kv`), so validation, the root-key check, the cell cap, `totalCount`, the budget roll-up and the JSON `sections` all apply unchanged. Their hints join the one `help` block and their recovery hints the one `recovery` table. Each type's own render (`DomainError::render`/`to_call_tool_result`, `PartialSuccess::render`, `StatusResponse::render`, `Pipeline::render` and so `RunRecord::render`, `render_already_done`) is that response's render, so a lone outcome and a composed one cannot drift; the standalone forms turn the cell cap off, as they never cut a cell. No new `SectionBody` variant and no trait: rejected as parallel concepts next to the section model that already renders every surface. Rejected too: `to_section()` on each type, which would leave the failed ops' recovery and the status hints for the caller to move by hand.
- **One error shape.** In JSON the error is `"error": {"code", "message", "causes", "retryable"}` beside the response's `hints` and `recovery` arrays. `DomainError::render(OutputFormat::Json)`, its serde form and its `schemars` schema are that envelope (`body`, `error`, `hints`, `recovery`, `isError`), so an MCP client parses one shape whether or not the error came with data. Rejected: keeping hints and recovery inside the `error` object, which would give the one `help` block two sources. `retry_after` stays off the wire ("Two facts per failure" and the serde decision stand).
- **The error block leads**, as `error`, `message`, `causes` and `exit_code`, the reserved error keys, so no caller name can take them. One per response (a second `error()` replaces the first). A validation failure never hides it: the failure joins its causes (superseded wording, see "Response consistency" below; this said a response with both rendered the `toon_validation_failed` error for the key `error`, which hid the caller's error from the text while the JSON still carried it). `is_error()`, the JSON `isError` and MCP `isError` are true.
- **Partial success is one table**, `name[N]{index,operation,status,reason}:`, a row per op sorted by index (unique since `try_new`), `status` `completed`/`failed`/`skipped`, `reason` the failure reason, skip token or `null`. The quoted summary line is gone: the `status` column says the same, and as a fixed root key it collided when two batches composed. Rejected: the three tables (`completed`, `failed`, `skipped` are fixed root names a caller's sections or a second batch collide with) and a nested object per batch (a new section kind and JSON kind, and nested tables are outside the subset the strict decoder checks). A partial batch does not set `isError`: the call answered; the caller adds `error()` or `as_error()` when it failed as a whole.
- **Status** is a `Kv` section `status` (`tool`, `description`) and the `items` table, with each `KvValue` turned into the cell that renders the same token (a float rounded to its decimals, a duration as `1.5s`). **Pipeline** is a `Toon` section; `michi-pipeline` composes a run with `pipeline(name, record.to_pipeline())` and `error(record.error()?.into())`, and needs no API change. **Already done** is a `Kv` section `already_done`.
- **NAPI** gets the same parts on the `AgentResponse` class: `error(code, message, causes?, retryable?)`, `partialSuccess(name, …)`, `pipeline(name, steps)`, `status(toolName, description, items)` and `alreadyDone(operation, summary)`, each with the standalone function's input limits and charged to the response's 16 MiB total (an error replaces its slot). `renderJson()` and `toCallToolResult()` then cover errors, which no export did before. The standalone `render*` functions stay as text conveniences over the same writer. (Superseded in 0.12: they are removed, see "One render path per outcome" below.)
- **Rendered output that moves:** `DomainError` JSON (and serde and schema) is the envelope above; `PartialSuccess` text is the one table, and an empty report is `partial_success: []` and `totalCount: 0`; an empty `Pipeline` (so `RunRecord::render` of a run with no steps) is `step: []` and `totalCount: 0`; a `StatusResponse` with no items is `items: []` and `totalCount: 0`. `DomainError` text, status and pipeline tables with rows, and the already-done text are byte-identical. `AgentResponse::render_hints_only` now includes an error's hints, as the `help` block does.
- **Proof:** `tests/compose_outcomes.rs` renders the spec 07 batch as one document checked by the strict decoder and as one JSON object, has a probe per type that could not compose before, and a property test mixes every outcome type with hostile text and checks one valid document, one JSON object and one `help`, `recovery` and `error` key. `michi-pipeline/tests/compose.rs` composes a failed run with its error.
- **Not changed:** a validation failure (`toon_validation_failed`) still has `isError` and its `error:` lines but no JSON `error` object; its code is not an `ErrorCode`, and giving it one would widen the schema's code enum for a michi-internal failure. (Superseded by "Response consistency" below: the failure is now an `error` object with a string code, and no `ErrorCode` is added.)

### Resolved 2026-11-16 — Response consistency

An independent review of the composed stack found a response that said two things: the text and the JSON disagreed, or one source of hints dropped another's. Each was reproduced as a failing test first (`tests/response_consistency.rs`). It amends "Outcomes compose into one response" (the error block and the "Not changed" bullet), the JSON `totalCount` bullet of "Envelope implementation deviations" and the JSON sentence of "One definitive empty state".

- **The caller's error is never hidden.** A `DomainError` and a validation failure (an invalid section, or two blocks writing one root key) used to collide on the key `error`, so the text read `error: toon_validation_failed` with "duplicate root key 'error'", a key the caller never used, while the JSON still said `external_failure`. Now the caller's error leads on every surface and stays the JSON `error` (code, message, `retryable`); the failure is added as its last cause, `<code>: <message>`, the form the NAPI exports throw, and a failed section writes no lines of its own. A collision still drops the sections, so the body is the error block alone. `isError` stays true. Considered: putting the failure first and the caller's error in its causes (the agent would read michi's bug before the tool's real failure, and `retryable` would be lost), and a separate root key for the failure (a twelfth reserved key and a second error shape). The failure is a cause because it is one more thing that went wrong with this answer, and the shape already carries a list of them.
- **One error JSON shape.** A validation failure without a caller's error is the `error` object too, `{"code": "toon_validation_failed", "message": …, "causes": [], "retryable": false}`, the keys a `DomainError` writes. Before, it was `isError: true` with no `error`, a second shape beside the `error` object the docs called the only one. The code is a string, as in every `error` object; no `ErrorCode` variant is added, so `DomainError`'s schema and its code enum are unchanged. `retryable` is false: the same input fails the same way. `as_error()` without `error()` still writes no `error` object; it marks the call failed without saying how. (`as_error()` is removed since 2026-12-28; see "Resolved 2026-12-28 — Pre-1.0 API unification" below.)
- **One rule for a section's total.** The text wrote `totalCount` only above the rows (and `0` for an empty list), while the JSON wrote the declared total: `total_count(Some(1))` on two rows gave JSON `totalCount: 1` beside `returnedCount: 2` and no total in the text, and an empty list had `totalCount: 0` in the text and none in JSON. `Section::reported_total` (crate-internal) is now the one rule, read by the text's `totalCount`, the JSON section and the budget roll-up's `total` column: the total when it exceeds the rows, `0` for an empty `Toon` list, otherwise none. `total()` still returns the value as given. Output moves: the JSON `totalCount` disappears for a total at or below the rows and appears as `0` for an empty list; the roll-up shows `null` where it showed a total equal to or below the rows (spec 07's `brief.refs,5,5,false` is now `brief.refs,5,null,false`) and `0` for an empty list.
- **Hint sources compose.** `AgentResponse::hints(vec)` replaced every hint, so it dropped a `status()` report's hints and a `truncated_section()`'s `showing 2 of 4` line. It now replaces only the hints added with `hint()` and `hints()`; a part's hints keep their place. The builder convention (`xs(vec)` replaces a list) holds: the list is the caller's own.
- **`JsonObject::new` is `JsonObject::try_new`.** It returns `StructuredContentError`, and spec 03's convention is that `new` never fails and a checking constructor is `try_new`. `FromStr` is unchanged.
- **Scaling.** `tests/scaling.rs` gained cases for an error's causes, partial success, status, pipeline and a response mixing all of them, each built and rendered inside the timed region; a quadratic mutant of each (cause writers, `PartialSuccess::rows`, status rows, `Pipeline::rows`, the hint merge) fails its case.
- **Several failures are one error.** Two failed sections used to be a collision on `error` (each would write the error lines), which hid both failures behind "duplicate root key 'error'". A failed section writes no key of its own, so it cannot collide. Every failed section, and the first root-key collision, is a failure: the caller's error, or without one the first failure, is the one `error` object and the rest are its causes, in block order, on every surface. A collision still drops the sections, so the body is the error block alone.
- **Not changed:** every other rendered output is byte-identical, which the snapshot tests show.

### Resolved 2026-11-20 — One render path per outcome

After "Outcomes compose into one response", every outcome could be built two ways: through `AgentResponse` and through a standalone function or a second hint channel that wrote the same text. Two ways to build one document is legacy surface we would have to promise at 1.0, and each pair is a place for the two to drift. Pre-1.0, so the duplicates go rather than becoming shims. `AgentResponse` is the one way to build a response; each outcome type keeps its own `render()`, which is that response holding only the type.

- **Removed from `@orin-dx/michi`:** `renderPartialSuccess`, `renderPipeline`, `renderStatus`, `renderAlreadyDone`, `renderDomainError`, and `alreadyDone` with its `AlreadyDone` object type. Each was `AgentResponse.partialSuccess`/`pipeline`/`status`/`alreadyDone`/`error` plus `renderText()`. `alreadyDone(stored)` only checked whether a value was `null`, which a caller writes in one line. The list, hint and recovery renders (`renderToon`, `renderKv`, `renderHints`, `appendHints`, `renderRecovery`) stay: they render a block, not a whole outcome.
- **Removed from `michi-core`:** `resilience::render_already_done` (use `AgentResponse::already_done` and `hint`), `resilience::already_done` and the `AlreadyDone` enum with their root re-exports (no caller in the workspace or in monokl; it was a `match` on an `Option`), and `StatusResponse`'s `hints` field and `hints()` builder. Status hints come from `AgentResponse::hint`, so a response has one place hints are added and `hints(vec)` replaces only the caller's own beside a cut section's `showing N of M` line and the error's hints.
- **`renderGithubAnnotation(code, message)`** keeps the one thing `renderDomainError` did that `AgentResponse` does not: the GitHub Actions annotation, `DomainError::render_github_annotation()`. It validates `code` like `AgentResponse.error` and has the same 4 KiB code and 1 MiB message limits.
- **Kept:** `StatusResponse::render`, `PartialSuccess::render`, `Pipeline::render` and `DomainError::render`. They are each type's own document, and `RunRecord::render` is `Pipeline::render`. The NAPI input types (`StatusItem`, `CompletedOp`, `FailedOp`, `SkippedOp`, `PipelineStep`) stay: the `AgentResponse` methods take them.
- **Proof:** the tests that covered the removed functions now go through `AgentResponse` (rendering, rejections, count caps); only the tests for `alreadyDone` and for the removed hint channels are gone, with nothing left to test.
- **Strings and structure are capped separately.** With one path, a report a standalone function accepted had to fit an `AgentResponse`, but the one 16 MiB total also counted row storage and repeated names, so 10,000 pipeline steps with 1,660-byte names threw on a fresh builder. Caller strings keep the 16 MiB cap, equal to the per-call cap, so one call's strings always fit. Strings plus structure (row and cell storage, overheads, repeated names) get a 26 MiB cap. The output bound stays 19x what is held plus 4 KiB, at most 494 MiB, under V8's string limit (a `const` assertion; 27 MiB would pass it). Considered: a separate structure cap, rejected because keeping today's 16 MiB of pure structure at 19x beside 16 MiB of strings exceeds V8's limit. Not covered: a call with a long section name and many cut cells repeats that name per cut cell without a per-call limit, so it can still be rejected. This partly supersedes "The byte budget bounds the output" above. (Superseded by "Core-owned response footprint replaces NAPI size models" below.)

### Resolved 2026-12-28 — Core-owned response footprint replaces NAPI size models

Supersedes "The byte budget bounds the output" (2026-11-16) and "Strings and structure are capped separately" (2026-11-20).

NAPI had accumulated three parallel size models (`input::Budget`, `HeldBytes`/`Charge`, and `napi/cost.rs`) plus a 759-line hand-built matrix (`output_bound.rs`) to keep the 19× worst-case control-character multiplier aligned with what `michi-core` writers actually emitted. Every writer change risked silent drift, legitimate multi-call plain-text responses paid the 19× control-character tax, and a 4 KiB section name repeated across many cut cells remained an open gap.

- **Core owns `Footprint` (`pub(crate)` in `crates/michi-core/src/footprint.rs`).** `AgentResponse::footprint()` and an incremental `Copy` `FootprintTracker` compute held memory (`held_bytes`) and conservative per-surface render bounds (`text_bytes`, `json_bytes`, `user_bytes`, `call_tool_result_bytes`) directly from the same sections, escaping rules, `truncated`/`totalCount` repeat rules, validation-error fallbacks, floats and durations that the writers use. `toon_text_bound` applies the same scan to standalone `renderToon`. Kept crate-internal (`pub(crate)`) under Gate 3 (no external Rust consumer yet).
- **One acceptance rule in NAPI.** `napi/input.rs` keeps its per-call conversion guards (count caps, per-string caps, 16 MiB conversion byte budget). `JsAgentResponse` deletes `HeldBytes`, `Charge` and `napi/cost.rs`, speculatively updates its `FootprintTracker` on each mutation, and accepts iff `held_bytes <= 32 MiB` (`response would hold N bytes, maximum 33554432`) and `max_string_bytes() <= 256 MiB` (`response would render up to N bytes, maximum 268435456`, half of V8's `2^29 - 24` string limit). Rejected mutations leave the builder unchanged without cloning the response. `renderToon` checks `toon_text_bound <= 256 MiB` (`output would render up to N bytes, maximum 268435456`).
- **Open gap closed and scaling preserved.** A second cut section activates the `section` column in `truncated`, so a 4 KiB control-character section name over thousands of cut cells is rejected automatically by the render cap. Because `FootprintTracker` is `Copy` and O(1) per `hint`/`recoveryHint`, 10,000 hints on top of a 100,000-row table stay linear instead of O(N×H).
- **Proof:** property tests in `footprint::tests` assert `actual <= bound` across every render surface and byte-for-byte agreement between `FootprintTracker` and `AgentResponse::footprint()` over arbitrary hostile responses (mutating out the multi-section `section` name repeat fails the test); `fuzz/fuzz_targets/response_render.rs` fuzzes the full `AgentResponse` composer.

### Resolved 2026-12-28 — Encapsulate pre-1.0 newtypes and remove `tokio::time::Instant` from `michi-pipeline`

Closes the representation and third-party API leaks flagged in `05-scope-and-quality.md` before 1.0-alpha:

- **`Hint`, `IdempotencyKey`, and `Sensitive<T>` keep their inner fields private.** `Hint` gains `Eq`, `Hash`, `AsRef<str>`, and `into_inner()`; `IdempotencyKey` gains `Display`, `AsRef<str>`, and `into_inner()`; `Sensitive<T>` gains `new()`, `expose()`, `into_inner()`, and `From<T>`. `compile_fail,E0616` doctests pin field privacy so callers cannot bypass `Sensitive::expose()` or couple to tuple layout.
- **`michi-pipeline` exposes no `tokio` types in its public API.** `StepContext::deadline()` and `StepContext::attempt_deadline()` (which returned `Option<tokio::time::Instant>`) are replaced by `StepContext::remaining()` and `StepContext::attempt_remaining()`, both returning `Option<Duration>` derived from `tokio::time::Instant::now()` so paused-clock tests keep working. Crate-internal `poll.rs` retains private instant getters.

### Resolved 2026-12-28 — Rename `idempotency` module to `partial_success` and make `RecoveryHint` fields private

Closes two remaining pre-1.0 API-convention items noted in `05-scope-and-quality.md` and `06-decisions.md`:

- **`michi_core::idempotency` is renamed to `michi_core::partial_success`.** The module holds `PartialSuccess`, `CompletedOp`, `FailedOp`, `SkippedOp`, and `DuplicateOpIndex`, while `IdempotencyKey` lives in `resilience` and already-done reports live on `AgentResponse::already_done`. Root re-exports are unchanged.
- **`RecoveryHint` fields (`tool`, `params`, `reason`) are now private** behind `tool()`, `params()`, and `get_reason()` (following the `get_x()` getter convention where builder `reason()` owns the bare name, with a `compile_fail,E0616` doctest). Unique parameter keys are now enforced by construction, removing the per-render deduplication `HashMap` in `json::push_params`.

### Resolved 2026-12-28 — Pre-1.0 API unification

Before 1.0, one way to say each thing. Pre-1.0, so the removed items go rather than becoming shims.

- **`Sensitive<T>` is removed.** No renderer took it, nothing in the workspace or in monokl used it, it had no zeroize-on-drop, and it sat in `error` rather than `redact`. It failed [`PRINCIPLES.md`](../../PRINCIPLES.md) gates 1 and 3. Supersedes the `Sensitive<T>` part of the entry above. Callers who wrapped a secret keep it out of rendered strings, as before; `redact` covers text that may hold one.
- **`AgentResponse::as_error()` is removed (Node `asError()` too).** It set `isError: true` in JSON and MCP while the text rendered as a success and the JSON had no `error` object, so the surfaces disagreed ([`PRINCIPLES.md`](../../PRINCIPLES.md) invariant policy: a response marked an error is one on every surface). An error response now goes through `error(DomainError)`, so the error block, the JSON `error` object and `isError` always appear together: `isError` is true exactly when the JSON has an `error`. Supersedes the `as_error()` sentence of "One error JSON shape".
- **Every error block ends with `exit_code: 1`.** michi's own validation failure (`toon_validation_failed`, `kv_validation_failed`) wrote `error` and `message` (and `causes`) but no `exit_code`, while a `DomainError` writes it. Now both write the same lines. Output moves: a response that fails validation gains a `exit_code: 1` line after its `message` (or `causes`).
- **`AgentResponse::empty()`.** The type name given to `new` only labels `items()`/`kv_items()` and the empty list an untouched response renders. A response built from an error, status, pipeline, partial success, already-done report or named sections never renders it, so those callers (michi's own `render()`s among them) passed a throwaway name. `empty()` is a response with no type name: untouched it renders an empty body, and every part renders as under any name. Not `Default`: one constructor for one thing. A `new("")` response behaves the same.
- **A deadline step that never ran is `NotRun(DeadlinePassed)`, not `Failed`.** A deadline group step dispatched after its window closed, one whose window closed during its durable-start save, and one whose deadline passed during its precheck were never invoked, yet ended `Failed` like a step that ran and failed. `NotRun` is the status for "not invoked", beside `CircuitOpen`, `Unverified` and `StartNotRecorded`. The error is still `ExecutionError::DeadlinePassed`, it is still a root cause (dependents skipped, fail-fast stops) and resume still runs it again. A poll step that runs out of time was invoked, so it stays `Failed` with `DeadlinePassed`. Supersedes the `Failed` wording of "A member that would start after the window closed is not run" and of "Re-check after the save" above. Records saved before keep `Failed`; nothing reinterprets them.
- **`step_fn` and `step_blocking` take a precheck.** A prechecked step had to implement `Step` by hand, and a hand-written blocking step lost `step_blocking`'s token-cancel-on-drop and its process-wide in-flight guard. `FnStep::prechecked(async closure)` and `BlockingStep::prechecked(blocking closure)` set `Replay::Prechecked` and the precheck; the blocking one runs its precheck on the blocking pool and keeps the guard (only `Replay::Idempotent` skips it). `idempotent()` and `prechecked()` replace each other, last call wins. The precheck is stored type-erased, so adding one does not change the adapter's type.
- **Not done: `RunRecord::to_pipeline()` keeping `StepRecord::reason`.** The `reason` column holds a status's reason label (`timeout`, `circuit_open`), the vocabulary `StepStatus::from_labels` and the Node `pipeline()` input parse. A record's reason is free text (`HTTP 500: …`). Putting it in that column mixes the two; a new column changes every pipeline table. Left for a decision on the table's shape.
- **`michi-core` no longer depends on `thiserror`.** Its two derived errors, `KvError` and `StructuredContentError`, have hand-written `Display` and `Error` impls with the same messages; every other michi-core error was already hand-written. The default build now depends on `compact_str` alone, with no proc-macro. `michi-pipeline` keeps `thiserror`. Updates gate 2 of [`PRINCIPLES.md`](../../PRINCIPLES.md) and the dependency note in "Dependencies" above.

### Resolved 2027-01-02 — ADR 9 accepted, with how its 1.0 criteria are read

- **Change:** [ADR 9](../adr/0009-v1-positioning-and-criteria.md) is accepted. Independent consumers are orin-dx tools by different people; consumer use is judged across the family; "several weeks" is 4 weeks on a published release with no breaking change.
- **Unstable marking:** a rustdoc line starting `**Unstable:**` plus the Stability list in [spec 01](01-overview-and-setup.md#stability). No cargo feature, which 1.0 would have to promise too. `michi-pipeline` and `RunRecord::to_pipeline` are the first entries.
- **`to_pipeline` keeps dropping `StepRecord::reason`.** Supersedes the "Not done" bullet of "Pre-1.0 API unification": the table stays as it is and the method is marked unstable until a consumer needs the reason.
- **`Value::Str` stops exposing `CompactString`** (a 0.x dependency in a 1.0 API); michi's own `Text` type takes its place. Recorded with that change.

### Resolved 2026-12-31 — Every michi package is MIT

Supersedes "Resolved 2026-09-04 — License changed from AGPL-3.0-or-later to FSL-1.1-MIT" and the license-containment reason in "Resolved 2026-10-22 — michi-graph: an MIT leaf crate". The record is [ADR 11](../adr/0011-mit-license.md).

- **Change:** `michi-core`, `michi-pipeline`, `michi-graph` and `@orin-dx/michi` (with its platform packages) are MIT from 0.13.0 on, with one `LICENSE` text that `tests/license_copies.rs` keeps equal in every package. Releases up to 0.12.x keep FSL-1.1-MIT.
- **Why:** michi is a library whose 1.0 depends on independent consumers (ADR 9), and FSL's non-compete clause and non-OSI status are reasons for tools not to adopt it. The maintainer is the only human author, so the relicense needs no one else's consent.
- **Checks:** `deny.toml` no longer allows FSL-1.1-MIT, and `just check-graph-license` checks all three published crates for non-permissive dependencies, not only `michi-graph`.
- **Rejected:** `MIT OR Apache-2.0`. MIT alone removes the conflicts; Apache-2.0 can still be added later.

### Resolved 2026-12-31 — `structuredContent` is opt-in

- **Change:** `AgentResponse::to_call_tool_result` and `DomainError::to_call_tool_result` take a required `StructuredContent` (`Omit` or `Include`); Node's `toCallToolResult(options?)` omits it unless `{ structuredContent: true }`. `Include` attaches the `render(OutputFormat::Json)` object as before.
- **Why:** measured against Claude Code 2.1.352 (a probe MCP server returning a text block per audience plus `structuredContent`, with and without an `outputSchema`): the model saw only `structuredContent`, every text block dropped. A michi result then costs the JSON companion, 2.2 to 2.6 times the bytes of its TOON text (607 vs 234 bytes at 5 rows, 4,004 vs 1,820 at 50), so the token-efficient format never reached the model. MCP requires `structuredContent` only for a tool that declares an `outputSchema`.
- **Required parameter, not a default:** a server whose tool declares an `outputSchema` must keep sending `structuredContent`. A silent default change would break it without a compile error; a required argument makes every Rust caller decide once. Node keeps an optional argument, because JavaScript callers would otherwise get no error at all, and its default is the measured cheaper one.
- **Not done:** detecting the client. michi sees no client identity, and the choice belongs to the tool's declaration.

### Resolved 2026-12-31 — Error blocks drop `exit_code: 1`

Supersedes "Every error block ends with `exit_code: 1`" in "Resolved 2026-12-28 — Pre-1.0 API unification" and the `exit_code` entry of the reserved-key list in "Resolved 2026-11-16 — Envelope facts have one source".

- **Change:** rendered error blocks (a `DomainError`, an `AgentResponse` error, a validation failure) end at `message` or `causes`; the `exit_code: 1` line is gone, and so are `DomainError::exit_code()` and the reserved root key `exit_code`. `PartialSuccess::exit_code()` stays: it says something (0 when nothing failed, 1 otherwise).
- **Why:** the line was the same constant on every error, so it told an agent nothing `error:` had not, and cost tokens on every failure. No consumer read `DomainError::exit_code()` (monokl's `exit_code()` call is clap's). A process exit status is the caller's to choose, not a rendered field.
- **Reserved keys:** `exit_code` was reserved only because the error document wrote it. Keeping it reserved would promise a key michi no longer writes, so caller data may use it now.

### Resolved 2026-12-31 — The JS package is a declared subset, held to Rust by a parity corpus

- **Decision:** `@orin-dx/michi` stays a subset of the Rust API: sections, budget, provenance, truncated sections, redaction and the execution crates are Rust-only, and the npm README and the MCP guide list them. It grows when a JS consumer asks (PRINCIPLES gate 3), not to reach parity for its own sake. No JS consumer is known today.
- **Guard:** one corpus, `packages/michi-node/__test__/fixtures/parity-corpus.json`, is built through the npm package (`parity.test.mjs`) and through the public Rust API (`crates/michi-core/tests/parity_corpus.rs`); both must render the recorded text, JSON and user bytes. The napi layer reaches the renderer through crate-internal paths, so this is what catches a binding that converts a value, a default or a name differently. `MICHI_BLESS_PARITY=1` re-records from Rust.
- **Why the corpus lives in the Node package:** the Alpine CI job mounts only `packages/michi-node`, and michi-core's published package excludes `tests/`.

### Resolved 2027-01-01 — One `Value` enum

Supersedes the `KvValue` parts of "Resolved at v0.1 — Recovery hint format" (`params` use `kv::KvValue`), "Resolved 2026-10-21 — Every agent-facing block is TOON 4.4" (`Missing` → `null`), "Resolved 2026-10-21 — Floats keep their value on every wire" and "Resolved 2026-10-21 — Review findings: budgets, floats, schemas, retry safety" (`KvValue::Float` decimals and `KvValue::FULL_PRECISION`), "Resolved 2026-10-21 — Public types can grow without a breaking change" (`KvValue` as a `#[non_exhaustive]` enum), the cell conversion of "Resolved 2026-11-16 — NAPI structure and output bound" (tables ignore `decimalsVal`), and the status rule of "Resolved 2026-11-16 — Outcomes compose into one response" (each `KvValue` turned into the cell that renders the same token), and the `KvValue::Float` tuple schema in "Resolved 2026-10-23 — schemars 1.x".

- **Change:** `kv::KvValue` is gone; `toon::Value` (also `michi_core::Value`) is the one value type for list cells, KV items, status items and recovery parameters. It gains `Fixed { value, places }` (built with `Value::fixed`, the old `KvValue::Float(f, d)`) and `Duration`; `Float(f)` is the old `Float(f, FULL_PRECISION)`, `Str` the old `Text` and `Null` the old `Missing`. `KvItem::new`, `StatusItem::new` and `RecoveryHint::param` take `impl Into<Value>`, so `.param("state", "open")` works. `KvValue::FULL_PRECISION`, `kv::to_cell` and the status KV-to-cell conversion are deleted. A recovery parameter read from JSON is a `Float` for every non-integer number, which renders the same shortest digits the computed decimals did.
- **Why:** precision and duration now travel with the value into every container: a `Fixed` or a `Duration` renders the same token in a list, a KV line, the status table and a recovery parameter, instead of only where `KvValue` was allowed. It matches the napi `Cell`, which already had one float with optional decimals. It removes the KV-to-cell conversion the status table needed, and with it the class of bug where the two types rendered one value differently. No consumer used `Float` decimals or `Duration`.
- **Rendered change:** one, in `@orin-dx/michi`: a list cell with `decimalsVal` now rounds to it (`3.14159` with `decimalsVal: 2` renders `3.14`); before, a list ignored `decimalsVal`. In Rust, a `Duration` status value is no longer cut by `truncate_cells_at`: the status table used to turn it into a string cell, which a cap shorter than the token cut (`1.…`); it is now a value cell, never cut, like a number. Every other output renders byte for byte as before; the insta snapshots are unchanged, and the parity corpus gained one case for the new rounding.
- **Recovery params past i64:** a JSON integer that fits u64 reads back as `Value::UInt`, exactly, so a hint reads its own `UInt` params. This closes the one schema gap the schemars 1.x entry lists (`LOSSY_INTEGERS`: integers past i64 with no exact float form were rejected).
- **Wire form:** `Value` stays externally tagged. `Fixed` serializes as `{"Fixed":{"value":…,"places":…}}` with `value` in the float wire form (`"NaN"`, `"Infinity"`, `"-Infinity"` for non-finite) and `Duration` as serde's std `{"secs":…,"nanos":…}`. `KvValue`'s own serde form (`Text`, `Missing`, the `[f64, u8]` tuple) is not read any more.

### Resolved 2027-01-01 — `Value::Str` holds a michi `Text`

- **Change:** `toon::Value::Str` holds `toon::Text` (also `michi_core::Text`) instead of `compact_str::CompactString`, and `From<CompactString> for Value` becomes `From<Text> for Value`. `Text` is a newtype with a private `CompactString` field, so strings of up to 24 bytes still need no heap allocation (see "Resolved at v0.1 — Small-String Optimization").
- **Why:** `CompactString` was the last third-party type in michi-core's public API, so michi's 1.0 semver would have followed a 0.x crate: a `compact_str` minor bump (0.8 to 0.10 was one, see "Resolved 2026-10-23 — compact_str 0.10") breaks anyone who names the type. With the storage private, michi can bump or replace it in a patch.
- **Surface:** `Text` reads like a `&str` (`Deref<Target = str>`, `AsRef<str>`, `Borrow<str>`, `Display`, `Debug`, and `Eq`/`Hash`/`Ord` that agree with `str`) and converts from `&str`, `&String`, `String`, `Box<str>` and `Cow<str>`, back with `into_string()`. No `From<CompactString>`: that would put the type back in the API.
- **Wire form unchanged:** serde writes `Text` as a plain JSON string, so `Value` still serializes as `{"Str":"…"}`; its schemars schema is an inline `{"type": "string"}`, so the `Value` schema is the same apart from the `Str` doc text. Rendered TOON, JSON and MCP output do not change.
- **Guard:** `scripts/check-public-types.py` reads the rustdoc HTML of michi-core, michi-pipeline and michi-graph and fails on any declaration or impl header naming `compact_str` (blanket impls, such as compact_str's `ToCompactString` for every `Display` type, are skipped). It runs in `just doc-check` and CI's Docs job. Supersedes the "Schema unchanged" line of the compact_str 0.10 entry: the schema now comes from `Text`, not `schemars(with = "String")`.
