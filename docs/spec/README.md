# michi spec

The technical reference for `michi-core`, michi's sync primitives crate — what it does, how it's shaped, and why.

See the [documentation map](../README.md) for the role of this reference and related design records.

## Reading order

| Doc | Covers |
| --- | --- |
| [01-overview-and-setup.md](01-overview-and-setup.md) | What michi is, why it exists, what's deliberately out of scope, who consumes it, `Cargo.toml`, crate layout |
| [02-toon-format.md](02-toon-format.md) | The TOON grammar — the agent-facing list format |
| [03-rust-api.md](03-rust-api.md) | Every `michi-core` module: `toon`, `kv`, `hints`, `truncate`, `truncation`, `error`, `partial_success`, `resilience`, `redact`, `status`, `recovery`, `response`, `section`, `budget`, `provenance`, `pipeline`, `audience` |
| [04-mcp-and-napi.md](04-mcp-and-napi.md) | The `mcp` module, the NAPI/npm boundary, and the builder-across-FFI problem |
| [05-scope-and-quality.md](05-scope-and-quality.md) | What's formalized vs. what stays in your app, feature flags, versioning, performance, testing |
| [06-decisions.md](06-decisions.md) | Open questions and API design rationale |
| [07-wisp-and-monokl-envelope.md](07-wisp-and-monokl-envelope.md) | Multi-section response envelope: `Section`, `BudgetSummary`, `ProvenanceBlock`, per-op outcomes, `structuredContent` and `outputSchema` (`schemars::schema_for!(AgentResponse)`). Accepted ([ADR 10](../adr/0010-response-envelope-accepted.md)) and implemented in `michi-core` |
| [08-pipeline-execution.md](08-pipeline-execution.md) | `michi-pipeline`: step plans, the replay rule, the status model, the run record, scheduling, cancellation, keyed breakers, the retry budget, the observer and resume |
| [09-graph.md](09-graph.md) | `michi-graph`: the MIT dependency-graph crate — building, validation, order, layers, ready sets, violations, and how `michi-pipeline` uses it |
| [10-pipeline-effects.md](10-pipeline-effects.md) | Companion note to 08 covering the two-fact failure effect model (`Effect`, `ReplayClass`), `Replay::Prechecked`, and `DurableObserver` |

New to the crate? Read 01 → 02 → 03 in order — that's the whole mental model. Read 04–10 as needed.

## User guides

Task-focused walkthroughs live in [`../guides/`](../guides/):

- [MCP tools](../guides/mcp-tools.md) — `CallToolResult`, `outputSchema`, three-surface rendering, and Rust vs. TypeScript parity.
- [Errors, retries, and redaction](../guides/errors-and-redaction.md) — `DomainError`, HTTP retry rules, `Retry-After`, idempotency keys, and redaction scope.
- [Resumable pipelines](../guides/resumable-pipelines.md) — building a `Plan`, replay classes, proxy 503 handling, persistence, verification, and `resume()`.
- [Feature flags and upgrading](../guides/features-and-upgrading.md) — Cargo feature recipes and release upgrade highlights.

## Known gaps

**TOON retrieval accuracy is measured on Claude and one OpenAI model.** On Claude Haiku, Sonnet and Opus 5.5 and GPT-6 Sol TOON matches JSON and Markdown; Gemini and open-weight models, much longer lists and open-ended tasks are untested. See [TOON benchmarks](../toon-benchmarks.md) and [the research note](../research/toon-retrieval-accuracy.md).

**Pre-1.0 stability.** Until 1.0, public types and rendered formats can still evolve in minor releases; see [ADR 9](../adr/0009-v1-positioning-and-criteria.md) and the stability table in [05-scope-and-quality.md](05-scope-and-quality.md#stability-before-10). The multi-section envelope in [07](07-wisp-and-monokl-envelope.md) is marked unstable until more independent consumers adopt it.

**Execution layers are separate crates, not Cargo features.** `michi-core` holds all sync primitives, including the `Pipeline` data model and `render()`. Async pipeline execution lives in `michi-pipeline` ([08-pipeline-execution.md](08-pipeline-execution.md)), and dependency graph validation and ordering live in `michi-graph` ([09-graph.md](09-graph.md)). Future layers (`cli`, `fuzzy`, `cache`) will ship as separate crates if built, never as features on `michi-core`.

## Companion docs

- [`../../PRINCIPLES.md`](../../PRINCIPLES.md) — what belongs in michi and why, plus how work here gets done
- [`../../ARCHITECTURE.md`](../../ARCHITECTURE.md) — the design in prose, one level up from this spec's API detail
- [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md) — how to actually send a PR
- [`../adr/README.md`](../adr/README.md) — durable architectural decisions
- [`../research/README.md`](../research/README.md) — open questions that need evidence
