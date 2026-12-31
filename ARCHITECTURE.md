# Architecture

This document describes how the `michi` workspace crates fit together.

## Workspace Layout

`michi` is structured as a virtual Cargo workspace (the root `Cargo.toml` has no `[package]`) with three published crates in `crates/` and one unpublished binding crate in `packages/`:

```text
michi (workspace root, virtual manifest)
├── crates/
│   ├── michi-core        # Every sync primitive: toon, kv, hints, recovery, error, redact, status, mcp, audience,
│   │                     #   response (AgentResponse), section, budget, provenance, pipeline (data type), truncate,
│   │                     #   truncation, resilience; napi (feature)
│   ├── michi-graph       # MIT, no dependencies: dependency graphs (GraphBuilder, Graph, Dag), validation, order, layers
│   └── michi-pipeline    # Async pipeline execution: Plan, execute/resume, RunRecord, BreakerRegistry, CancellationToken
└── packages/michi-node   # Node.js NAPI cdylib (@orin-dx/michi), publish = false
```

Dependency direction:

```mermaid
graph LR
    core["michi-core"]
    graphcrate["michi-graph (MIT)"]
    pipeline["michi-pipeline"]
    node["packages/michi-node (@orin-dx/michi)"]

    pipeline --> core
    pipeline --> graphcrate
    node -- "features = [napi]" --> core
```

`michi-core`, `michi-graph`, `michi-pipeline` and `michi-node` version in lockstep (each crate's `version`, kept equal by Callisto), released together as a Callisto fixed group. `michi-graph` is MIT and depends on nothing in michi; `michi-pipeline` keeps `michi-graph`'s types out of its public API. The workspace crates depend on each other through exact `=x.y.z` pins, so a mixed set never resolves.

## Component Overview

michi is a response contract (totals, truncation reports, hints, recovery steps, structured errors, MCP assembly) with TOON as the body encoding; see [ADR 9](docs/adr/0009-v1-positioning-and-criteria.md).

| Crate / Package | Responsibility | Runtime Dependencies |
| --- | --- | --- |
| `michi-core` | All sync AXI primitives. `toon`: TOON list rendering (no public parser) with stack-inlined `CompactString` cells. `truncate`: UTF-8 char-boundary content truncation (`floor_char_boundary`). `truncation`: `TruncationOutcome`, the report of what a list cap cut. `resilience`: retry back-off math, `Retry-After` HTTP date parsing, FNV-1a idempotency keys. Response DTOs: `AgentResponse`, `DomainError`, `StatusResponse`, `CallToolResult`, and the `Pipeline` data type. The public `resilience`, `truncate` and `truncation` items are re-exported at the crate root by explicit list. | `compact_str` (Optional: `serde`, `serde_json`, `schemars`, `miette`, `napi`, `napi-derive`) |
| `michi-pipeline` | Async execution of a validated `Plan` of steps: one `JoinSet` scheduler (sequential or capped parallel, with optional per-key concurrency limits), shared deadline groups, poll steps (`poll_step`) and blocking steps (`step_blocking`), a returned `RunRecord` whose statuses are `michi-core`'s `StepStatus`, `resume` from a record, a keyed `BreakerRegistry`, a per-run `RetryBudget`, `CancellationToken` and a `StepObserver`. Own `ExecutionError` and `PlanError` types, converting into `DomainError` via `From` — not variants of `DomainError`. See `docs/spec/08-pipeline-execution.md`. | `michi-core`, `michi-graph`, `tokio`, `tokio-util`, `thiserror` (optional: `serde`) |
| `michi-graph` | MIT, `no_std` + `alloc`. Deterministic dependency graphs: `GraphBuilder` declares nodes and kinded edges, `Graph` may hold cycles, and validation returns a `Dag` or every violation at once. A `Dag<K, E>` keeps each edge's kind, so `ready_by_edge` can judge edges by kind. Topological order, layers, ready sets, ancestors and descendants, all following one caller-chosen tie-break. See `docs/spec/09-graph.md`. | none |
| `packages/michi-node` | NAPI cdylib shim for `@orin-dx/michi`. Not published to crates.io. | `michi-core` (`napi` feature), `napi`, `napi-derive` |

## Data Composition & Render Flow

`michi` provides two main entry points for formatting output:

1. **`response::AgentResponse` (Fluent Builder)**: Composes TOON lists, KV items, `help[]` hints, and recovery guidance into a unified output buffer. Supports assistant/user audience routing and direct conversion to MCP `CallToolResult`.
2. **Outcome types**: `DomainError`, `PartialSuccess`, `StatusResponse` and `Pipeline` each have a `render()` that is `AgentResponse` holding only that part, so it is the same writer. `DomainError::render_github_annotation()` is the one other target: a GitHub Actions annotation.

```mermaid
flowchart TB
    subgraph primitives["Primitives"]
        toon["michi-core::toon"]
        kv["michi-core::kv"]
        hints["michi-core::hints"]
        recovery["michi-core::recovery"]
        truncate["michi-core::truncate"]
        truncation["michi-core::truncation"]
    end

    toon --> AR
    kv --> AR
    hints --> AR
    recovery --> AR
    truncate --> AR
    truncation --> AR

    AR["michi-core::AgentResponse"]

    AR -->|"render(OutputFormat)"| text["Plain Text CLI / Tool Stdout"]
    AR -->|"render_for(Audience)"| textaud["Audience-Routed Output"]
    AR -->|"to_call_tool_result"| mcpresult["mcp::CallToolResult"]
    mcpresult --> mcpjson["MCP Tools/Call JSON"]

    subgraph standalone["Standalone Renderers"]
        err["DomainError"]
        status["StatusResponse"]
    end

    err --> text
    status --> text
```

## Node.js / NAPI Bridge (`packages/michi-node`)

The Node.js native addon lives in `packages/michi-node` because Cargo requires a separate `cdylib` target definition:

- Public FFI exports, input validation, and bounds checking live in `crates/michi-core/src/napi/` (module root `napi.rs`; numeric newtypes in `napi/num.rs`), compiled only with `michi-core`'s `napi` feature.
- `packages/michi-node/src/lib.rs` links those exports across the crate boundary via `use michi_core as _;`; they register themselves with the addon.
- `napi-derive` uses linker sections (`ctor`) to register native functions across crate boundaries without manual wrapper boilerplates.

## NAPI Boundary Contract

The NAPI boundary (`crates/michi-core/src/napi/`) has a specific constructor discipline that differs from pure-Rust callers:

**NAPI functions always use normalizing constructors (`new()`), never strict ones (`try_new()`).**

- `RetryConfig::new()` normalizes out-of-range inputs silently (clamps `jitter_factor`, floors `max_delay`, etc.). The resilience-domain call sites in `napi/resilience.rs` use it this way; making it fallible there would require either `unwrap()`/`expect()` (banned) or a silent fallback to `Default` (defeats validation).
- Pure-Rust callers and tests may use `try_new()` / `validate()` for explicit error signals.
- JS-facing functions report errors via `napi::Error`, not `Result` propagation — validation that can't be normalized (truly invalid JS input) becomes a JS exception at the boundary, not a Rust panic.

This asymmetry is intentional. The NAPI layer operates in a "be maximally resilient to JS input, fail loudly only for truly unrecoverable cases" mode; the Rust library layer operates in a "signal problems explicitly through types" mode.

**Error output path:** an error is a part of a response. `DomainError::to_call_tool_result` is `AgentResponse::empty().error(e).to_call_tool_result`, and a response with data adds the error with `.error(e)`. Either way `structured_content`, when the caller includes it, has one shape: `{body, error: {code, message, causes, retryable}, sections?, hints, recovery, isError}`. A response is an error only when it holds a typed error or a validation failure.
