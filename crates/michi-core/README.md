# michi-core

AXI response primitives for agent-ergonomic Rust tools: TOON lists, key-value blocks, hints, structured errors, truncation, redaction, retry math, and MCP `CallToolResult` assembly.

Every agent-facing block (`toon`, `kv`, `error`, `status`, `recovery`, `partial_success`, `pipeline`, `hints`) renders as a valid [TOON 4.4](https://github.com/toon-format/spec/blob/main/SPEC.md) document, so an agent parses one consistent format. The default build is synchronous and depends only on `compact_str`.

## Install

```bash
cargo add michi-core
```

The crate name `michi` on crates.io belongs to an unrelated project. To import as `use michi::...`, rename the dependency in `Cargo.toml`:

```toml
michi = { package = "michi-core", version = "0.11" }
```

`michi-core`, `michi-pipeline`, `michi-graph`, and `@orin-dx/michi` release in lockstep on one version. If you use `michi-pipeline` alongside `michi-core`, update them together (`cargo update -p michi-core -p michi-pipeline -p michi-graph`).

## Quick start

```rust
use michi_core::kv::KvValue;
use michi_core::toon::Value;
use michi_core::{AgentResponse, DomainError, ErrorCode, OutputFormat, RecoveryHint, Section, StructuredContent};

let issues = Section::toon(
    "issues",
    vec!["number".into(), "title".into(), "state".into()],
    vec![
        vec![Value::Int(51815), Value::from("[Bug]: Telegram plugin"), Value::from("open")],
        vec![Value::Int(51812), Value::from("dark mode request"), Value::from("open")],
    ],
)
.total_count(Some(8771));

let response = AgentResponse::new("issues")
    .section(issues)
    .hint("Run `issue view <number>` to inspect one issue");

let text = response.render(OutputFormat::Text);
// Omit unless the tool declares an outputSchema; see docs/guides/mcp-tools.md.
let mcp_result = response.to_call_tool_result(StructuredContent::Omit); // content[], isError

let err = DomainError::new(ErrorCode::NotFound, "Issue #9999 was not found")
    .hint("Call `issue list` to see open issues")
    .recovery(RecoveryHint::new("issue_list").param("state", KvValue::Text("open".into())));
let err_mcp = err.to_call_tool_result(StructuredContent::Omit);
```

## Which primitive should I pick?

| Need | Primitive |
| --- | --- |
| Compose lists, KV blocks, text, hints, recovery, budget, provenance, and errors into one reply | `AgentResponse` + `Section` (`response`, `section`) |
| Render a uniform table of 5+ rows (or serialize `Serialize` structs with `serde`) | `toon::render_toon` / `toon::list` |
| Render a single item or small set of labelled scalars | `kv::render_kv` (`KvItem`, `KvValue`) |
| Return a classified error with causes, hints, recovery, and retryability | `DomainError`, `ErrorCode`, `ErrorClass` (`error`) |
| Report a tool health/orientation check or mixed batch outcome | `StatusResponse` (`status`), `PartialSuccess` (`partial_success`) |
| Assemble an MCP `tools/call` result with assistant/user audience blocks | `AgentResponse::to_call_tool_result` (`mcp`, `audience`) |
| Cut one string on a char boundary or report what a list cap omitted | `truncate()` (`truncate`), `TruncationOutcome` (`truncation`) |
| Remove known secrets, URL credentials, or common token shapes from error text | `redact_secrets`, `redact_url_userinfo`, `redact_common_shapes` (`redact`) |
| Calculate backoff, parse `Retry-After`, budget retries, or build idempotency keys | `RetryConfig`, `next_retry_delay`, `parse_retry_after`, `RetryBudget`, `IdempotencyKey` (`resilience`) |

Need async step execution on Tokio or standalone dependency graphs? See [`michi-pipeline`](https://crates.io/crates/michi-pipeline) and [`michi-graph`](https://crates.io/crates/michi-graph) (MIT, zero dependencies).

## Feature flags

No features are enabled by default (`default = []`).

| Feature | Adds | Purpose |
| --- | --- | --- |
| `serde` | `serde`, `serde_json` | `Serialize`/`Deserialize` on core DTOs and `toon::list()` for any `T: Serialize` |
| `schemars` | `schemars` 1.x (implies `serde`) | `JsonSchema` (JSON Schema 2020-12) on `AgentResponse`, `DomainError`, `CallToolResult`, and envelope types for MCP `outputSchema` |
| `miette` | `miette` | `miette::Diagnostic` for `DomainError` |
| `napi` | `napi`, `napi-derive`, `serde_json` (implies `serde`) | Node.js addon exports used by `@orin-dx/michi` |

## Documentation

- API reference: [docs.rs/michi-core](https://docs.rs/michi-core)
- User guides: [MCP tools](https://github.com/orin-dx/michi/blob/main/docs/guides/mcp-tools.md), [Errors and redaction](https://github.com/orin-dx/michi/blob/main/docs/guides/errors-and-redaction.md), [Resumable pipelines](https://github.com/orin-dx/michi/blob/main/docs/guides/resumable-pipelines.md), [Features and upgrading](https://github.com/orin-dx/michi/blob/main/docs/guides/features-and-upgrading.md)
- Technical specs: [docs/spec/](https://github.com/orin-dx/michi/blob/main/docs/spec/README.md)
- Changes: [CHANGELOG.md](https://github.com/orin-dx/michi/blob/main/crates/michi-core/CHANGELOG.md)

## License

MIT. See [`LICENSE`](LICENSE).
