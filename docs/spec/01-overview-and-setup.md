# Overview & Setup

michi is a Rust library (`michi-core`) of pure agentic response primitives — the formatting and signaling conventions that make tools ergonomic for LLM agents, regardless of protocol or language.

## What it is

AXI (Agent eXperience Interface) is a set of ten design principles for agent-ergonomic tooling that treats token budget as a first-class constraint.

- **Core claim:** "MCP vs. CLI" is the wrong frame — the real question is which design principles make _any_ interface effective for an LLM agent.
- A well-designed interface following these principles measurably beats both naive CLIs and MCP on task success rate, cost, duration, and turn count.

michi encodes the subset of AXI that's pure, language-agnostic computation — the parts worth one canonical, tested implementation instead of ad hoc re-derivation in every tool.

**Seven of the ten principles, as typed Rust:**

| Principle                           | Module(s)                                         |
| ----------------------------------- | ------------------------------------------------- |
| P1 — Token-Efficient Output         | `toon`, `kv`                                      |
| P3 — Content Truncation             | `truncate`, `truncation`                          |
| P4 — Pre-Computed Aggregates        | `Section::total_count`, `status` health summaries |
| P5 — Definitive Empty States        | an empty `Section` / `AgentResponse`              |
| P6 — Structured Errors & Exit Codes | `error`, `idempotency`                            |
| P8 — Content First                  | `status`                                          |
| P9 — Contextual Disclosure          | `hints`, `recovery`                               |

The other three stay out of scope on purpose.

- **P2 (Minimal Default Schemas)** is supported — callers pass exactly the fields they want — but not enforced.
- **P7 (Ambient Context)** and **P10 (Consistent Help)** are session-hook and CLI-framework concerns; they belong in the consuming tool, not a rendering crate.

No protocol knowledge, no async runtime. Pure computation: data in, strings and types out.

- Rust consumers take a direct crates.io or git dependency.
- TypeScript consumers reach it through the `@orin-dx/michi` npm package.

## Why this exists

AXI's principles usually get implemented ad hoc, scattered across tools instead of shared:

- Scattered TypeScript conventions in MCP servers
- Implicit CLI patterns
- Per-tool string formatting that drifts over time

With michi:

- TOON has one canonical, tested implementation shared by every consumer
- `help[]` hints, `totalCount` formatting, truncation signals, and recovery shapes are defined once and can't drift between tools
- Any agent-facing Rust CLI imports the primitives directly
- Any TypeScript MCP server or CLI reaches them through the npm package

Non-agentic tools — build scripts, infrastructure CLIs — never touch michi. The package boundary keeps agentic concepts out of code that doesn't need them.

## What's out of scope, deliberately

- **Display-format Markdown.** michi is the `audience: ["assistant"]` compact surface. Display rendering for `audience: ["user"]` stays in your MCP SDK or application layer.
- **Full MCP protocol knowledge.** No JSON-RPC, no tool registration, no server bootstrapping, no `outputSchema` validation. `AgentResponse::to_call_tool_result` assembles the `content[]`/`isError` shape, plus `structuredContent` when the caller asks for it, from an already-built response — see [04-mcp-and-napi.md](04-mcp-and-napi.md) — but nothing beyond that one assembly step.
- **CLI framework.** No argument parsing, no stdin/stdout handling.
- **HTTP client.** No auth, no request construction — just retry-delay primitives you plug into your own client.
- **Async runtime (in `michi-core`).** Zero tokio, zero async-std in `michi-core`: every function is sync and pure. Async pipeline execution on Tokio lives in the separate `michi-pipeline` crate ([08-pipeline-execution.md](08-pipeline-execution.md)).
- **Full retry implementation.** michi gives you `RetryConfig`, `parse_retry_after()`, `next_retry_delay()`. The sleep-and-re-execute loop is yours.
- **Caching.** Use `moka` or equivalent.
- **Logging / telemetry.** Use `tracing` independently.
- **Schema validation.** Your concern, your type system.
- **MCP server bootstrapping.** `server.tool()`, tool discovery, deferred loading — stays in your SDK.

## Who consumes this, and how

```
Any Rust CLI binary
  Cargo.toml dep on michi-core (crates.io or git)
  Render --format toon via michi_core::toon::render_toon()
  Full access to every module — no NAPI overhead

Any TypeScript CLI
  npm dep on @orin-dx/michi
  --format toon dispatch calls into the NAPI wrapper
  Same output; the NAPI boundary is transparent
  render_for()/renderFor() picks agent vs. human output

Any TypeScript MCP server
  npm dep on @orin-dx/michi
  Renders TOON for the audience:["assistant"] content block
  Assembles MCP content[] from the returned string
```

## Stability

michi is 0.x: any release may break the API, and the changelog says how to move. At 1.0 ([ADR 9](../adr/0009-v1-positioning-and-criteria.md)) the promise covers what consumers use. Items that are intended design but that no consumer has run yet carry a rustdoc line starting `**Unstable:**`, and are listed here; they may still change after 1.0.

Each row's first column names items in code, and `crates/michi-core/tests/stability_list.rs` checks it against the markers both ways: a marker with no row, or a row with no marker, fails the test. The marker says what evidence would make the item stable.

**The npm package**

| Item | Why it is unstable |
| --- | --- |
| `@orin-dx/michi` | No tool uses the npm package yet. The marker is the `**Unstable:**` line in `packages/michi-node/README.md`. |

**`michi-core`**

| Item | Why it is unstable |
| --- | --- |
| `michi-core/schemars` | The feature's JSON Schemas (for MCP `outputSchema`) have no consumer yet. The marker is in the features table of the crate docs. |
| `michi-core/miette` | No consumer reports a `DomainError` through miette yet. The marker is in the features table of the crate docs. |
| `michi_core::mcp` | No consumer builds an MCP `CallToolResult` with michi yet. |
| `AgentResponse::to_call_tool_result`, `DomainError::to_call_tool_result` | The MCP result builders; stable with `mcp`. |
| `OutputFormat::Json` | No consumer reads the JSON rendering yet. `OutputFormat::Text` is stable. |
| `michi_core::audience`, `AgentResponse::render_for`, `AgentResponse::human_content`, `AgentResponse::has_human_content` | No consumer sends user-facing content or renders per audience yet. |
| `michi_core::recovery` | No consumer writes recovery hints yet, and the getter slice shape of `RecoveryHint`'s parameters (`tool()`, `params()`, `get_reason()`) may still change. |
| `michi_core::resilience` | No consumer retries or derives idempotency keys through michi yet. |
| `michi_core::pipeline`, `AgentResponse::pipeline` | No consumer renders a pipeline table yet (and `michi-pipeline` has none either). |
| `michi_core::status`, `AgentResponse::status` | No consumer renders `StatusResponse`, `StatusItem` or `Health` yet. |
| `michi_core::partial_success`, `AgentResponse::partial_success`, `AgentResponse::already_done` | `PartialSuccess`, `CompletedOp`, `FailedOp`, `SkippedOp` and the already-done report (Node `AgentResponse.alreadyDone`) have no caller yet; the op types were widened with the op index per [spec 07](07-wisp-and-monokl-envelope.md) §4 without one. |
| `BudgetSummary`, `ProvenanceBlock` | Part of the multi-section envelope, which shipped before a second independent consumer used it ([ADR 10](../adr/0010-response-envelope-accepted.md)). `Section::toon`, `Section::kv` and `Section::total_count` are used, so `Section` is stable. |
| `SectionBody`, `Section::text`, `Section::text_with_count` | No consumer writes a text section or matches on a section's body yet. |
| `truncate_by_size` | Consumers cap lists by count (`truncate_by_count`), not by size. |
| `redact_secrets`, `redact_url_userinfo` | No consumer calls them directly yet. |
| `DomainError::from_error`, `DomainError::render_github_annotation` | No consumer converts errors or writes GitHub annotations through them yet. |
| `michi_core::toon::list` | No consumer renders `Serialize` types through it yet. |

**`michi-graph`**

| Item | Why it is unstable |
| --- | --- |
| `Dag::ready_by_edge`, `Dag::prerequisite_edges`, `Dag::canonical_edges` | No consumer uses edge kinds yet, and `ready_by_edge`'s argument order changed once already (0.7). |
| `Dag::layers`, `Layers` | No consumer walks a dag by layers yet. |
| `Graph::dangling`, `Graph::duplicates` | No consumer reads these from the graph yet; validation reports both. |
| `Violations::display_with` | No consumer renders violations for a key type without `Display` yet. |
| `UnknownTargets::Ignore` | No consumer keeps prerequisites outside the graph yet. `UnknownTargets::Error` is stable. |

**`michi-pipeline`**

| Item | Why it is unstable |
| --- | --- |
| `michi-pipeline` | No consumer has run a pipeline yet, so the cost of its shape (untyped step outputs, owned steps) is unknown. That covers `ExecutionError`'s variants, `StepObserver`, `DurableObserver`, the `ExecOptions` defaults and `RunRecord`'s `serde` shape (callers persist it, so any change is called out in the changeset and old records are reported, never misread). |
| `michi_pipeline::RunRecord::to_pipeline` | Drops each step's free-text reason: the table's `reason` column holds a status label (`timeout`, `circuit_open`), and a new column would change every pipeline table. Decided once a consumer needs the reason. |

## Cargo.toml

`michi` is a Cargo **workspace** with a virtual root manifest — there is no root package and no `michi` facade crate (the `michi` name on crates.io belongs to an unrelated project). It publishes three crates, `michi-core`, `michi-pipeline` and `michi-graph`, plus the npm package built from `packages/michi-node` (see [ARCHITECTURE.md](../../ARCHITECTURE.md) for the full component table, and [06-decisions.md](06-decisions.md) for why they share one version). The root `Cargo.toml`:

```toml
[workspace]
members = [
  "crates/michi-core",
  "crates/michi-graph",
  "crates/michi-pipeline",
  "packages/michi-node",
]
# fuzz/ is a standalone cargo-fuzz project (nightly only, own lockfile), kept out of the workspace.
exclude = ["fuzz"]
resolver = "2"

[workspace.package]
# No shared `version`: Callisto writes each crate's version itself and keeps michi-core, michi-pipeline and the npm
# package equal through its fixed group (callisto.toml). CI's version-sync job checks they agree.
edition = "2021"
rust-version = "1.93"
license = "MIT"

[workspace.dependencies]
# Exact pin: workspace crates release in lockstep, so a mixed set must never resolve.
michi-core = { path = "crates/michi-core", version = "=0.11.0" }
michi-graph = { path = "crates/michi-graph", version = "=0.11.0" }
thiserror = "2"
compact_str = "0.10"
serde = { version = "1.0.228", features = ["derive"] }
serde_json = { version = "1.0.150", features = ["preserve_order"] }
schemars = "1.2.2"
miette = "7"
tokio = { version = "1", features = ["time"] }
```

`crates/michi-core/Cargo.toml`, where every feature flag lives:

```toml
[package]
name = "michi-core"
version = "0.11.0" # written by Callisto

[dependencies]
compact_str = { workspace = true }

serde = { workspace = true, optional = true }
serde_json = { workspace = true, optional = true }
schemars = { workspace = true, optional = true }
miette = { workspace = true, optional = true }

# napi feature
napi = { version = "3", features = ["napi6", "serde-json"], optional = true }
napi-derive = { version = "3", optional = true }

[features]
default = []
serde = ["dep:serde", "dep:serde_json", "serde_json/float_roundtrip", "compact_str/serde"]
schemars = ["dep:schemars", "serde"]
miette = ["dep:miette"]
napi = ["dep:napi", "dep:napi-derive", "serde"]
```

(Elided: the remaining `[workspace.package]` and `[package]` metadata, `[profile.release]`/`[profile.bench]`, `[workspace.lints]`, `[dev-dependencies]`, `[[bench]]` entries — see the real files for those.)

Default features add no runtime dependency beyond `compact_str`. `thiserror` stays a workspace dependency for `michi-pipeline`.

- `serde` and `serde_json` only enter `michi-core`'s tree through the `serde` feature, which `schemars` and `napi` (typed `structuredContent`, wire-conformant MCP types) turn on — never unconditionally. `compact_str`'s own `serde` feature is enabled by michi-core's `serde` feature only, and `serde_json/float_roundtrip` keeps parsed floats correctly rounded.
- `Value` (`toon::Value`, also at the crate root) fills the role `serde_json::Value` would have for every consumer who doesn't opt in, at zero dependency cost: one scalar type for list cells, KV values, status values and recovery parameters.
- `preserve_order` keeps `toon::list()`'s field order matching each struct's declared order instead of alphabetizing it.
- `schemars` (1.x, implies `serde`) derives `JsonSchema` on the types serde serializes, generating JSON Schema 2020-12; `miette` implements `miette::Diagnostic` for `DomainError`.

Consumers who want to write `use michi::...` rename the dependency: `michi = { package = "michi-core", version = "0.11" }`.

`pipeline`/`fuzzy`/`cache`/`cli` **execution** is not a Cargo feature of `michi-core` at all, and never will be.

- Async execution and terminal layers land as genuinely separate crates when actually built, never as features gated on `michi-core`'s `Cargo.toml`. `pipeline` has landed this way: `crates/michi-pipeline` (`Plan`, `execute`/`resume`, `RunRecord`, `BreakerRegistry`, `CancellationToken`; see [08-pipeline-execution.md](08-pipeline-execution.md)). `fuzzy`, `cache`, and `cli` remain unbuilt.
- `pipeline`'s pure **data model** (`Pipeline`, `PipelineStep`, `StepStatus`, `.render()`) lives in `michi-core` — unconditionally compiled, no feature gate. Orchestration/execution is the separate `michi-pipeline` crate, not a feature of this one. See [ARCHITECTURE.md](../../ARCHITECTURE.md) for the crate-boundary layout and [06-decisions.md](06-decisions.md) for the decision rule behind the split.
- `serde` gates `Serialize`/`Deserialize` on `michi-core`'s own types and enables `toon::list()`.

`napi-build` lives in `packages/michi-node/Cargo.toml`, not here — that's the cdylib crate the actual napi-rs build step compiles.

## Crate layout

```
michi/                           (workspace root — virtual manifest, no package)
  Cargo.toml

  crates/
    michi-core/
      Cargo.toml
      src/
        lib.rs                   # module declarations, explicit root re-exports (incl. resilience and truncate items)
        audience.rs              # Audience — always compiled
        budget.rs                # BudgetSummary and its render/JSON (roll-up derived from the sections)
        error.rs                 # ErrorCode, UnknownErrorCode, DomainError, ErrorClass,
                                  # MAY_HAVE_TAKEN_EFFECT_HINT
        float_wire.rs            # serde wire form for non-finite floats (serde feature, private)
        hints.rs                 # Hint, render_hints(), append_hints()
        idempotency.rs           # CompletedOp, SkippedOp, FailedOp, PartialSuccess, DuplicateOpIndex — NOT keys
                                  # (that's resilience::IdempotencyKey; the module name
                                  # is a known, tracked naming staleness)
        int_schema.rs            # integer JSON Schemas (schemars feature, private)
        json.rs                  # the hand-built JSON writers every structured companion shares (private)
        kv/mod.rs                # render_kv(), KvItem, KvError
        mcp.rs                   # ContentBlock, JsonObject, CallToolResult, StructuredContentError — always compiled
        napi.rs                  # NAPI module root: docs, lints, module list (napi feature only)
        napi/
          cost.rs                # what a held item can cost in output beyond its own bytes
          num.rs                 # JsRanged/JsFloat/JsCount/... numeric-boundary newtype kernel
          input.rs               # bounded, incremental conversion of collection and string arguments; the caps
          value.rs               # ToonValue / KvItem and their one conversion into core values
          toon.rs                # renderToon, renderKv; the StatusItem input of AgentResponse.status
          hints.rs               # renderHints, appendHints, renderRecovery
          outcome.rs             # renderGithubAnnotation; the error, batch-op and pipeline-step inputs AgentResponse takes
          resilience.rs          # parseRetryAfter, nextRetryDelay, isRetryableStatus, truncate
          response.rs            # the AgentResponse class, its cumulative budget, toCallToolResult
        pipeline/mod.rs          # Pipeline, PipelineStep, StepStatus and its reasons — data model + render only
        provenance.rs            # ProvenanceBlock, ProvenanceEntry and their render/JSON
        recovery.rs              # RecoveryHint, render_recovery()
        redact.rs                # redact_secrets(), redact_url_userinfo(), redact_common_shapes() (best effort)
        resilience.rs            # RetryConfig, next_retry_delay(), parse_retry_after(),
                                  # is_retryable_status(), IdempotencyKey
        resilience/budget.rs     # RetryBudget
        response.rs              # AgentResponse builder, OutputFormat, DEFAULT_TRUNCATE_CELLS
        section.rs               # Section, SectionBody (repeatable response blocks)
        status.rs                # StatusItem, StatusResponse, Health
        toon/
          mod.rs                 # ToonOptions, ToonError, render_toon(), list() (serde feature), size limits
          escape.rs              # escape_value(), escape_value_quoted(), escape_key(); canonical numbers
          render.rs              # Value, ToonDocument; string assembly with pre-allocated capacity
          table.rs               # the one writer for michi's own tabular blocks (truncated, totalCount, roll-up, …)
        truncate.rs              # Truncated, truncate()
        truncation.rs            # TruncationOutcome, truncate_by_count(), truncate_by_size()
      benches/
        toon_render.rs, kv_render.rs, response_render.rs
      examples/
        basic_toon.rs, agent_response.rs, domain_errors.rs, readme_quickstart.rs
                                  # cargo run -p michi-core --example <name>
      tests/
        toon_integration.rs, kv_integration.rs, truncation.rs, …
        toon_spec.rs, toon_spec_fixtures.rs, fixtures/   # TOON 4.4 conformance, official fixtures
        toon_blocks.rs, wire_schema.rs                   # every agent-facing block; serde/schema wire forms
        snapshot_tests.rs        # insta snapshots
        proptest_toon.rs, proptest_truncate.rs, proptest_resilience.rs, proptest_mcp.rs
        toon_parser.rs, support/ # test-only TOON parser for round-trip property tests
        ui_fail.rs, ui-fail/     # trybuild compile-fail tests

    michi-graph/                 # MIT, no dependencies, no_std + alloc
      src/
        lib.rs                   # crate docs, re-exports, NodeIx, Order, UnknownTargets
        builder.rs               # GraphBuilder, Decl
        graph.rs, dag.rs         # Graph, EdgeRef, Dangling; Dag (order, layers, ready sets, closures), Layers
        violation.rs             # Violation, Violations, Cycle
        algo.rs                  # index-level algorithms: adjacency, Kahn, Kosaraju, shortest cycles
      benches/graph.rs           # divan: build and validate at large sizes
      tests/

    michi-pipeline/
      src/
        lib.rs                   # crate docs and re-exports
        id.rs                    # StepId, RunId, IdError, MAX_ID_LEN
        plan.rs                  # ExecStep, Plan, PlanError, PlanViolation, PlanFingerprint
        step.rs                  # Step, Replay, StepContext, step_fn, Precheck, AttemptBound
        blocking.rs              # BlockingStep, step_blocking()
        poll.rs                  # PollStep, poll_step(), PollSchedule, Readiness
        exec.rs                  # ExecOptions, ResumeOptions, execute(), resume(), StepObserver, DurableObserver
        scheduler.rs             # the JoinSet scheduler loop and per-step retry loop
        record.rs                # RunRecord, StepRecord, AttemptRecord, RunOutcome
        breaker.rs               # CircuitBreaker, BreakerRegistry, BreakerConfig
        cancel.rs, error.rs      # CancellationToken; ExecutionError, Effect, ReplayClass
      benches/scheduler.rs       # divan: plan build and dispatch overhead
      tests/                     # plan, execute, replay, resume, effects, poll, blocking, serde, …

  packages/michi-node/           # NAPI wrapper (npm: @orin-dx/michi), publish = false
    Cargo.toml                   # cdylib; depends on michi-core with the napi feature
    build.rs                     # napi-build setup
    package.json                 # name: "@orin-dx/michi"
    index.js                     # platform binary loader (generated at build time, not committed)
    index.d.ts                   # TypeScript types (generated at build time, not committed)
    npm/<platform>/              # one package per native target
    src/lib.rs                   # use michi_core as _; (links the exports)
    __test__/                    # node:test NAPI integration tests
```
