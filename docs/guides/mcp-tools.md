# Building MCP Tool Responses

This guide covers wiring `michi-core` (Rust) and `@orin-dx/michi` (TypeScript) into Model Context Protocol (`tools/call`) handlers, using the three-surface pattern, and deciding when to publish `outputSchema`.

## The three-surface pattern

An MCP `CallToolResult` can serve three audiences from a single `AgentResponse`:

1. **Assistant text (`content[0]`, `annotations.audience: ["assistant"]`)** — token-efficient TOON 4.4 output (`render(OutputFormat::Text)`), with truncated cells, `totalCount`, `help[]`, and `recovery[]`.
2. **Human display text (`content[1]`, `annotations.audience: ["user"]`, optional)** — rich Markdown or summary prose attached via `.human_content(...)` / `.humanContent(...)`. Omitted unless you set it.
3. **Structured machine data (`structuredContent`)** — the camelCase JSON envelope (`render(OutputFormat::Json)`), holding full uncapped cell values, typed `sections`, `hints`, `recovery`, `isError`, and optional `error`, `budget`, and `provenance`.

CLI tools that serve both agents and humans use the same builder through `render_for(Audience::Assistant)` and `render_for(Audience::User)` (falling back to the assistant text when no `human_content` was set). If your MCP framework renders its own body and only needs michi's `help[]` line, call `render_hints_only()`.

## Rust (`michi-core`)

Enable `serde` to serialize `CallToolResult` directly to MCP wire JSON (`"type": "text"`, nested `annotations.audience`, and embedded `structuredContent` rather than a double-encoded string). Enable `schemars` if you also want `outputSchema`.

```rust
use michi_core::toon::Value;
use michi_core::{AgentResponse, CallToolResult, Section, StructuredContent};

fn list_issues_tool() -> CallToolResult {
    let issues = Section::toon(
        "issues",
        vec!["number".into(), "title".into(), "state".into()],
        vec![
            vec![Value::Int(42), Value::from("Fix login redirect"), Value::from("open")],
            vec![Value::Int(43), Value::from("Add dark mode"), Value::from("open")],
        ],
    )
    .total_count(Some(47));

    AgentResponse::new("issues")
        .section(issues)
        .hint("Call get_issue with number=<number> for full details")
        .human_content("Showing 2 of 47 open issues (#42, #43).")
        // No outputSchema on this tool, so the client reads the TOON text.
        .to_call_tool_result(StructuredContent::Omit)
}
```

For tool failures, either call `DomainError::to_call_tool_result` directly or attach the error to a partial response with `AgentResponse::error(err).to_call_tool_result(...)`. Both set `isError: true`, and with `Include` both carry the same `error: { code, message, causes, retryable }` JSON object.

**`structuredContent` is opt-in.** Pass `StructuredContent::Include` only for a tool that declares an `outputSchema` (MCP then requires `structuredContent`); otherwise pass `Omit`. Some clients give the model only `structuredContent` when it is present (Claude Code 2.1 does, dropping every text block), which replaces the TOON text with JSON two to three times its size.

### Declaring `outputSchema` with `schemars`

With the `schemars` feature enabled on `michi-core`, `AgentResponse` and its envelope types implement `schemars::JsonSchema` (JSON Schema 2020-12):

```rust
let output_schema = schemars::schema_for!(michi_core::AgentResponse);
```

**Token-budget tradeoff:** MCP clients inject every tool's `outputSchema` into the model context at `tools/list` time. Because `AgentResponse`'s schema describes sections, errors, budgets, provenance, and recovery hints, attaching it to dozens of tools adds up fast. Declare `outputSchema` only on always-loaded tools where strict client-side validation of `structuredContent` is worth the prompt tokens, and leave it off deferred or rarely called tools.

## TypeScript (`@orin-dx/michi` + `@modelcontextprotocol/sdk`)

Install `@orin-dx/michi` alongside `@modelcontextprotocol/sdk`. `AgentResponse` setters return `void`, so call them as sequential statements rather than chaining, then return `response.toCallToolResult()` straight from your tool callback:

```typescript
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { AgentResponse } from "@orin-dx/michi";

const server = new McpServer({ name: "tracker", version: "1.0.0" });

server.registerTool("list_issues", { description: "List open issues" }, async () => {
  const response = new AgentResponse("issues");
  response.items(
    [
      [
        { type: "int", intVal: 42 },
        { type: "str", strVal: "Fix login redirect" },
        { type: "str", strVal: "open" },
      ],
      [
        { type: "int", intVal: 43 },
        { type: "str", strVal: "Add dark mode" },
        { type: "str", strVal: "open" },
      ],
    ],
    ["number", "title", "state"],
    47,
  );
  response.hint("Call get_issue with number=<number> for full details");
  response.humanContent("Showing 2 of 47 open issues (#42, #43).");

  // Pass { structuredContent: true } only when the tool declares an outputSchema.
  return response.toCallToolResult();
});
```

`toCallToolResult()` returns `{ content, isError }`. `toCallToolResult({ structuredContent: true })` adds `structuredContent`, already parsed as a plain JavaScript object (no `JSON.parse()` needed); use it for a tool that declares an `outputSchema`.

Note on `renderFor`: in the generated TypeScript definitions, `renderFor(audience: string)` accepts a `string` and validates at runtime that it is `"assistant"` or `"user"` (throwing an `Error` for any other value).

## Rust vs. TypeScript parity

| Capability | Rust (`michi-core`) | Node.js (`@orin-dx/michi`) |
| --- | --- | --- |
| Single TOON list, KV block, hints, recovery, status, partial success, pipeline view, already-done | Yes | Yes |
| Classified errors (`DomainError` / `AgentResponse.error`) and GitHub annotations | Yes | Yes |
| MCP `to_call_tool_result` / `toCallToolResult()` and `human_content` / `render_for` | Yes | Yes |
| String truncation (`truncate`), `parse_retry_after`, `next_retry_delay`, `is_retryable_status` | Yes | Yes |
| Multi-section `Section` (`toon`, `kv`, `text`), `BudgetSummary`, `ProvenanceBlock` | Yes | Rust-only |
| `TruncationOutcome`, `truncate_by_count`, `truncate_by_size`, `truncated_section` | Yes | Rust-only |
| Best-effort redaction (`redact_secrets`, `redact_url_userinfo`, `redact_common_shapes`) | Yes | Rust-only |
| `toon::list()` from `Serialize` structs and `schemars` `outputSchema` generation | Yes (`serde` / `schemars`) | Rust-only |
| `RetryBudget`, `IdempotencyKey`, async `michi-pipeline`, and `michi-graph` | Yes | Rust-only |
| `AgentResponse::is_error` (JS: `toCallToolResult().isError`), `hints`, `truncate_cells_at`; recovery `params`; an error's own hints, recovery and `retry_after` | Yes | Rust-only |

The Node.js package is a declared subset: it grows when a JS consumer needs more. Where the two overlap they render the same bytes, checked by one corpus built through both APIs (`packages/michi-node/__test__/fixtures/parity-corpus.json`).

For wire-format details and NAPI size caps, see [04-mcp-and-napi.md](../spec/04-mcp-and-napi.md) and [`packages/michi-node/README.md`](../../packages/michi-node/README.md).
