# Feature Flags and Upgrading

This guide summarizes how to configure Cargo features across the michi crates and highlights the key API changes when upgrading to `0.11`.

## Feature flag recipes

### Default build: zero proc-macros, no `serde`

```toml
[dependencies]
michi-core = "0.11"
```

With `default = []`, `michi-core` depends only on `thiserror` and `compact_str`. You still get:

- All sync primitives (`AgentResponse`, `Section`, `BudgetSummary`, `ProvenanceBlock`, `toon::render_toon`, `kv::render_kv`, `DomainError`, `StatusResponse`, `PartialSuccess`, `Pipeline`, `truncate`, `truncation`, `redact`, `resilience`).
- `AgentResponse::render(OutputFormat::Json)` and `AgentResponse::to_call_tool_result()` — michi's JSON writer and `JsonObject::try_new` RFC 8259 validator are hand-built and require neither `serde` nor `serde_json`.
- `KvValue` for typed key-value cells without pulling in `serde_json::Value`.

### Adding `serde`, `schemars`, or `miette`

```toml
[dependencies]
# Serialize/Deserialize on core DTOs + toon::list() for any T: Serialize
michi-core = { version = "0.11", features = ["serde"] }

# MCP outputSchema generation (JSON Schema 2020-12 via schemars 1.x; implies `serde`)
michi-core = { version = "0.11", features = ["schemars"] }

# Colorized CLI diagnostic cards via miette::Diagnostic on DomainError
michi-core = { version = "0.11", features = ["miette"] }
```

Combine any of them in one list, e.g. `features = ["serde", "schemars", "miette"]`. Do not enable `napi` in normal Rust binaries; it exists for the `@orin-dx/michi` Node.js cdylib addon and requires a Node toolchain to link.

### Adding async pipelines or dependency graphs

Async execution and dependency graphs are separate crates, never Cargo features on `michi-core`:

```toml
[dependencies]
michi-pipeline = { version = "0.11", features = ["serde"] } # `serde` enables RunRecord persistence
michi-graph = "0.11"                                        # MIT, no dependencies, no_std + alloc
```

All published crates release in lockstep on one version, and `michi-pipeline` pins `michi-core` and `michi-graph` with exact `=` constraints. Always update them together:

```bash
cargo update -p michi-core -p michi-pipeline -p michi-graph
```

## Upgrade highlights (0.8 to 0.11)

Until `1.0`, minor versions (`0.x.0`) may include breaking refinements. The main changes across recent releases:

### `0.11.0`

- **Private fields on invariant-bearing types:** `DomainError`, `RetryConfig`, `TruncationOutcome`, `PartialSuccess`, and `Section` expose getters (`code()`, `message()`, `max_retries()`, `kept()`, `completed()`, `count()`, `truncated()`, etc.) instead of public fields.
- **Unified `AgentResponse` rendering and JSON envelope:**
  - `DomainError::render()` and `render_json()` become `render(OutputFormat::Text)` and `render(OutputFormat::Json)`. Error JSON now uses the unified response envelope (`{"body", "error": {"code", "message", "causes", "retryable"}, "hints", "recovery", "isError"}`) — read `error.code` and `recovery[0]`.
  - `AgentResponse` composes every outcome via `.error()`, `.partial_success()`, `.status()`, `.pipeline()`, and `.already_done()`.
  - Standalone `empty_state*`, `render_already_done`, `StatusResponse::with_hints`, `michi_core::Error`, `michi_core::Result`, and `telemetry` are removed; `ToonOptions` drops `total_count`, `hints`, and `truncation_hint` (use `AgentResponse` + `Section`, or `append_hints` for standalone lists).
  - `PartialSuccess::new` becomes `PartialSuccess::try_new` (rejecting duplicate operation indices with `DuplicateOpIndex`) and renders one sorted table `partial_success[N]{index,operation,status,reason}:`. `OpRef` splits into `CompletedOp` and `SkippedOp`.
  - `CallToolResult::new` takes `Option<JsonObject>` (`JsonObject::try_new(text)?`); `CallToolResult::try_new` is removed.
  - `Pipeline::new(id, steps)` becomes `Pipeline::new(steps)`.
  - `SectionCost` and `BudgetSummary::section()` are removed (michi derives the multi-section roll-up directly from `AgentResponse`'s sections). `AgentResponse::truncated_section` now takes `(name, fields, &outcome, row_fn, guidance)`.
- **Reserved root keys expanded:** `budget`, `sections`, `provenance`, `error`, `message`, `causes`, `exit_code`, and `truncated` join `totalCount`, `help`, and `recovery` across TOON type names, section names, and KV keys.
- **Stronger error redaction:** `DomainError::from_error` and `from_error_with_causes` run `michi_core::redact::redact_common_shapes`.
- **`michi-pipeline`:** `DurableObserver::record_start` runs concurrently for parallel steps (implementations must be thread-safe); `From<ExecutionError> for DomainError` puts fixed text in `message` and redacted, 512-byte-capped step detail in `causes`.

### `0.10.0`

- **One-section model on `AgentResponse`:** added `Section` (`Section::toon`, `Section::kv`, `Section::text`), `BudgetSummary`, and `ProvenanceBlock`. Removed `AgentResponse::render_toon()`, `render_kv()`, `total_count()`, and `truncation()` (replaced by `.render(OutputFormat::Text)`, `Section::total_count`, and `.truncated_section(...)`). In `@orin-dx/michi`, `renderToon()`/`renderKv()` became `renderText()` and `totalCount(n)` moved to the optional last argument of `items()`/`kvItems()`.

### `0.9.0`

- **`michi-pipeline`:** `CircuitBreaker` and `BreakerRegistry::breaker()` became internal; read breaker state via `BreakerRegistry::phase(key)`.

### `0.8.0`

- **Out-of-band truncation:** cut TOON cells end in `…` and report cuts in a `truncated[N]{row,field,removed}:` table (plus an optional `help[]` line via `truncation_hint`). `truncate(content, max_chars)` returns `Truncated { content, original_chars, removed }` with `Truncated::hint(guidance)` instead of appending an in-band suffix.
- **Safer `DomainError::from_error`:** keeps only top-level `Display` (dropping `source()` causes unless you opt into `from_error_with_causes`) and redacts credentials.
- **`michi-pipeline` hardening:** `resume` enforces the stricter of stored vs. current `Replay`, completed steps infer missing/in-flight prerequisites as `CompletedEarlier` (or fail with `ResumeError::ContradictoryRecord`), `ExecOptions::retry_after_cap` defaults to 5 minutes, `RunId::unique` adds 64 random bits, and `step_blocking` guards against overlapping runs process-wide.

For full release-by-release entries, see [`crates/michi-core/CHANGELOG.md`](../../crates/michi-core/CHANGELOG.md), [`crates/michi-pipeline/CHANGELOG.md`](../../crates/michi-pipeline/CHANGELOG.md), and [`crates/michi-graph/CHANGELOG.md`](../../crates/michi-graph/CHANGELOG.md).
