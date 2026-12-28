---
michi-core: minor
---

**Published MCP `outputSchema` for `AgentResponse` (`schemars` feature).** `AgentResponse` now implements `schemars::JsonSchema` describing the exact JSON envelope emitted by `render(OutputFormat::Json)` and `to_call_tool_result().structured_content`.

- Call `schemars::schema_for!(michi_core::AgentResponse)` to publish a JSON Schema 2020-12 `outputSchema` covering `body`, `hints`, `recovery`, `isError`, and optional `error`, `sections` (`toon` / `kv` / `text`), `budget`, and `provenance`.
- Matches `DomainError` and `CallToolResult`: describes the rendered wire form, with zero impact on the default (non-`schemars`) build.
