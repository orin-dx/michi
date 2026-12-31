---
michi-core: minor
michi-node: minor
---

**MCP results no longer carry `structuredContent` unless you ask for it, so clients that prefer it stop skipping the compact TOON text.**

- Why it matters: some MCP clients (Claude Code is one) give the model only `structuredContent` when it is present and drop the text. The model then read the JSON render, which is two to three times the size of the TOON text, and the compact format never reached it.
- Adopting it: do nothing for a tool without an `outputSchema`; the model now gets the TOON text. For a tool that declares an `outputSchema`, ask for `structuredContent`, because MCP requires it then.

**Rust (`michi-core`)**

**Breaking:** `AgentResponse::to_call_tool_result()` and `DomainError::to_call_tool_result()` took no argument and always set `structured_content` to the JSON render. They now take a required `StructuredContent` (`michi_core::StructuredContent`, also at `michi_core::mcp::StructuredContent`). Pass `StructuredContent::Include` for a tool that declares an MCP `outputSchema`; it gives the previous result. Pass `StructuredContent::Omit` for any other tool; `structured_content` is then `None`.

**JS (`@orin-dx/michi`)**

**Breaking:** `toCallToolResult()` always returned `structuredContent`. It now takes an optional `CallToolResultOptions` and leaves `structuredContent` out unless you pass `{ structuredContent: true }`. The field is now optional (`structuredContent?`) in the TypeScript types, so code that reads it must handle `undefined`. Pass `{ structuredContent: true }` for a tool with an `outputSchema`, or wherever your code reads `structuredContent`.
