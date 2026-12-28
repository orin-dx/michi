---
michi-node: minor
---

**Core-owned memory and render limits for `AgentResponse` and `renderToon`.** Replaces the old cumulative string/structure byte budget with direct held-memory (32 MiB) and per-surface render-size (256 MiB) checks computed by `michi-core`.

**Breaking:** `AgentResponse` and `renderToon` limit errors now report the held or rendered byte bound instead of `cumulative byte total` / `cumulative held total`: `response would hold N bytes, maximum 33554432`, `response would render up to N bytes, maximum 268435456`, and `output would render up to N bytes, maximum 268435456`. Update any caller matching the previous error strings.

- Why: plain-text responses no longer pay the 19× worst-case control-character tax, while hostile amplification tables (including a long section name repeated across many cut cells beside another cut section) are rejected up front before rendering.
- Any single call that passes the per-call caps (16 MiB strings, 1,000,000 cells, 10,000 steps or 30,000 partial-success entries) still fits a fresh `AgentResponse` and leaves the builder unchanged on error.
