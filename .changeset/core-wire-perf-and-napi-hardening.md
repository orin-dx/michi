---
michi-core: patch
michi-node: patch
---

**Wire consistency, performance, and NAPI string-boundary hardening.** Fixes JSON/TOON parity and validation edge cases across `michi-core` and `@orin-dx/michi`, eliminates hot-path allocations, and guards every remaining NAPI string argument before V8-to-Rust copy.

- JSON KV floats now round and format through TOON's canonical number writer (`1.5` instead of `1.500`, `0` instead of `-0.00`, `1e+300` instead of 303 digits), matching the TOON text body.
- `toon::list()` now rejects reserved root keys immediately before item serialization and bails early inside the item loop once `MAX_FIELDS` or `MAX_CELLS` is exceeded, preventing dense-matrix OOMs on rejected inputs.
- `AgentResponse` omits `"sections"` from JSON and `structuredContent` when validation fails, detects duplicate section names across `Section::kv` and other sections (an earlier `kv_items()` section moves to `{name}_kv` when `items()`, `status()` or `already_done()` claims the type name, and the fixed `status`/`already_done` labels never count as a duplicate, so `AgentResponse::new("status").status(s)` composes with `items()`/`kv_items()` in any order), and sets `budget.truncated` to `true` whenever a TOON cell was cut.
- In `@orin-dx/michi`, omitting `StatusItem.health` now renders `null` (matching Rust `StatusItem`) and `degraded:` / `error:` prefixes strip once rather than repeatedly; all string-taking exports (`parseRetryAfter`, `truncate`, `new AgentResponse`, `hint`, `recoveryHint`, `truncationHint`, `humanContent`, `renderFor`) now reject oversized strings by UTF-16 length before copying out of V8.
- Performance improvements: byte-slice bulk escaping shared between TOON and JSON, zero-clone `CallToolResult` / `ContentBlock` serialization, single-section move without memcpy, single-pass `truncate()`, and an O(1) UTF-16 fast path in NAPI string budgeting.
