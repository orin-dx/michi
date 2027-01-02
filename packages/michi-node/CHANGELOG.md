# michi-node

## 0.15.1

_2027-01-02 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.15.0...michi-node@0.15.1)_

### Patch Changes

- **Secret redaction now catches AWS key ids, JWTs, GitHub and npm tokens and PEM private keys that sit right after a JSON escape, a non-ASCII letter or a JWT-style prefix.** Before, these passed through unchanged. ([#195](https://github.com/orin-dx/michi/pull/195))

  - JSON-escaped text is covered: a shape right after `\n`, `\t`, `\r` or `\u003c` (as in `{"msg":"bad creds\nAKIA…"}`, or a private key block after a certificate in the same JSON string) is redacted. A PEM private key block is redacted wherever it starts.
  - A shape right next to a non-ASCII letter (`密钥AKIA…`, `令牌eyJ…`) is redacted. A shape glued to an ASCII word (`myAKIA…`) is still kept.
  - A JWT after `-`, `_` or `.` (`id-eyJ…`) is redacted, a `.txt` after one is kept (`saved to [REDACTED].txt`), and two tokens joined by `.` are both redacted.
- Dependency updates
  - `michi-core` → `0.15.1`

## 0.15.0

_2027-01-01 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.14.0...michi-node@0.15.0)_

### Minor Changes

- **One value type for every cell: list cells, KV items, status items and recovery-hint parameters now all take `Value`.** A fixed-decimal number or a duration renders the same token wherever you put it, instead of only where the old KV type allowed it. ([#187](https://github.com/orin-dx/michi/pull/187))

  - Why it matters: precision and duration used to work in KV items only, so a value moved between a list and a KV block could render differently. One type removes that gap.
  - Limits: rendered output is unchanged, with one Rust exception: a `Duration` status value is never cut by `truncate_cells_at` (below). In JS, only list cells change (below).

  **Rust (`michi-core`)**

  **Breaking:** `kv::KvValue` is removed. `toon::Value` (also `michi_core::Value`) replaces it in `KvItem`, `StatusItem` and `RecoveryHint` parameters. `RecoveryHint::params()` now returns `&[(String, Value)]`. Replace each variant:

  - `KvValue::Text(s)` -> `Value::Str(s.into())`, or pass the string directly.
  - `KvValue::Int(n)` -> `Value::Int(n)`; `KvValue::Bool(b)` -> `Value::Bool(b)`; `KvValue::Missing` -> `Value::Null`.
  - `KvValue::Float(f, KvValue::FULL_PRECISION)` -> `Value::Float(f)`. `KvValue::FULL_PRECISION` is gone.
  - `KvValue::Float(f, d)` -> `Value::fixed(f, d)` (the variant is `Value::Fixed { value, places }`).
  - `KvValue::Duration(d)` -> `Value::Duration(d)`, or `d.into()`.

  `KvItem::new`, `StatusItem::new` and `RecoveryHint::param` now take `impl Into<Value>`, so `.param("state", "open")` works without wrapping.

  - New: `Value::UInt` is accepted in KV items, status items and recovery-hint parameters. `Value::Fixed` and `Value::Duration` are accepted in list cells.
  - Rendered change: a `Duration` status value is no longer cut by `AgentResponse::truncate_cells_at`. It renders whole (`1.5s`, not `1.…`) and is not listed in the `truncated` block, as numbers never were. Only a cap shorter than the duration shows it (the default cap is 200).
  - `Value` is `#[non_exhaustive]`: an exhaustive `match` on it gains arms for `Fixed` and `Duration`.

  **Breaking:** with the `serde` feature, `KvValue`'s serialized forms (`Text`, `Missing`, the `[f64, u8]` tuple) are gone. Serialized `KvValue` JSON you stored no longer deserializes; rewrite it to the `Value` form. `Value` gains `{"Fixed":{"value":...,"places":...}}` and `{"Duration":{"secs":...,"nanos":...}}`. A non-finite `value` is written as `"NaN"`, `"Infinity"` or `"-Infinity"`.

  **JS (`@orin-dx/michi`)**

  **Breaking:** a list cell (`items()` rows and `renderToon`) with `decimalsVal` now rounds to it: `3.14159` with `decimalsVal: 2` renders `3.14`. Before, lists ignored `decimalsVal` and rendered the full value. Drop `decimalsVal` from list cells where you want the full number. KV and status values are unchanged, and no API shapes change.

### Patch Changes

- Dependency updates
  - `michi-core` → `0.15.0`

## 0.14.0

_2027-01-01 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.13.0...michi-node@0.14.0)_

### Minor Changes

- **Rendered error blocks no longer end with `exit_code: 1`.** The line was always 1 and carried nothing the `error:` line did not already say. ([#177](https://github.com/orin-dx/michi/pull/177))

  - Where it was: `DomainError::render` in text form, an `AgentResponse` with `.error()`, michi's own `toon_validation_failed` and `kv_validation_failed` blocks, and the `body` string of the JSON render (the text before help and recovery). Before: `error: not_found\nmessage: m\nexit_code: 1\nhelp[1]: h`. Now: `error: not_found\nmessage: m\nhelp[1]: h`.
  - `exit_code` is no longer a reserved root key. A KV key, a section name or a TOON type name `exit_code` is now accepted instead of rendering a validation error.

  **Action:** code or tests that match the exact error text, or parse `exit_code` out of it, must drop that line. Snapshot tests of error output need re-recording.

  **Rust (`michi-core`)**

  **Breaking:** `DomainError::exit_code()` always returned 1 and is removed. Use your own process exit status (for example 1) where you called it. `PartialSuccess::exit_code()` is unchanged.

  **JS (`@orin-dx/michi`)**

  - The rendered text and the `body` from `renderJson()` lose the line, and the `AgentResponse` setters accept `exit_code` as a key or name.
  - There was no JS `exitCode` method, so nothing is removed from the API.
- **MCP results no longer carry `structuredContent` unless you ask for it, so clients that prefer it stop skipping the compact TOON text.** ([#177](https://github.com/orin-dx/michi/pull/177))

  - Why it matters: some MCP clients (Claude Code is one) give the model only `structuredContent` when it is present and drop the text. The model then read the JSON render, which is two to three times the size of the TOON text, and the compact format never reached it.
  - Adopting it: do nothing for a tool without an `outputSchema`; the model now gets the TOON text. For a tool that declares an `outputSchema`, ask for `structuredContent`, because MCP requires it then.

  **Rust (`michi-core`)**

  **Breaking:** `AgentResponse::to_call_tool_result()` and `DomainError::to_call_tool_result()` took no argument and always set `structured_content` to the JSON render. They now take a required `StructuredContent` (`michi_core::StructuredContent`, also at `michi_core::mcp::StructuredContent`). Pass `StructuredContent::Include` for a tool that declares an MCP `outputSchema`; it gives the previous result. Pass `StructuredContent::Omit` for any other tool; `structured_content` is then `None`.

  **JS (`@orin-dx/michi`)**

  **Breaking:** `toCallToolResult()` always returned `structuredContent`. It now takes an optional `CallToolResultOptions` and leaves `structuredContent` out unless you pass `{ structuredContent: true }`. The field is now optional (`structuredContent?`) in the TypeScript types, so code that reads it must handle `undefined`. Pass `{ structuredContent: true }` for a tool with an `outputSchema`, or wherever your code reads `structuredContent`.

### Patch Changes

- Dependency updates
  - `michi-core` → `0.14.0`

## 0.13.0

_2026-12-31 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.12.0...michi-node@0.13.0)_

### Minor Changes

- **One way to say each thing before 1.0.** Removes `Sensitive<T>` and `as_error()`, gives every error block an `exit_code`, reports deadline steps that never ran as `NotRun`, and lets closure steps take a precheck. ([#171](https://github.com/orin-dx/michi/pull/171))

  Rust (`michi-core`, `michi-pipeline`):

  - **Breaking:** `michi_core::Sensitive<T>` is removed. No renderer took it. Keep secrets out of rendered text yourself, or pass them to `redact::redact_secrets`.
  - **Breaking:** `AgentResponse::as_error()` is removed. It marked the response as an error in JSON and MCP while the text still read as a success. Use `AgentResponse::error(DomainError)` instead.
  - **Breaking:** michi's own validation-failure block (`toon_validation_failed`, `kv_validation_failed`) now ends with `exit_code: 1`, like every other error block. Update text snapshots that pin it.
  - **Breaking:** a step that never started because its deadline passed now ends `StepStatus::NotRun(NotRunReason::DeadlinePassed)` (label `deadline_passed`) instead of `Failed`. This covers a deadline group step dispatched after its window closed, one whose window closed during its durable-start save, and one whose deadline passed during its precheck. The error is still `ExecutionError::DeadlinePassed`, dependents are still skipped, and resume still runs it again. If you match on `Failed` to find these steps, or match `NotRunReason` exhaustively, add the new case.
  - **Breaking:** `michi_core::napi::num` (behind the `napi` feature) is no longer public. It only served the Node bindings; nothing to do unless you imported it.
  - **Breaking:** an `AgentResponse::new("")` that never gets a section, budget, provenance or error no longer renders the `"": []` / `totalCount: 0` empty list. Its text is now empty (only hints, if any) and its JSON `body` is `""`, the same as `AgentResponse::empty()`. Give the response a type name if you want the empty list.
  - `AgentResponse::empty()` builds a response with no type name, for responses that carry only an error, status, pipeline or hints.
  - `FnStep::prechecked(async closure)` and `BlockingStep::prechecked(blocking closure)` make a `step_fn` or `step_blocking` step `Replay::Prechecked` without implementing `Step` by hand. A prechecked blocking step keeps cancel-on-drop and the in-flight guard. `idempotent()` and `prechecked()` replace each other.
  - `michi-core` no longer depends on `thiserror`. The default build depends on `compact_str` alone. `KvError` and `StructuredContentError` keep their messages.

  JS (`@orin-dx/michi`):

  - **Breaking:** `AgentResponse.asError()` is removed. Call `response.error(code, message)` instead, so the text, JSON and MCP surfaces all show the error.
  - **Breaking:** validation-failure text now ends with `exit_code: 1`.
  - **Breaking:** an untouched `new AgentResponse('')` no longer renders the `"": []` / `totalCount: 0` empty list: its text is empty (only hints, if any) and its JSON `body` is `""`. An empty type name is how Node builds Rust's `AgentResponse::empty()`, for a response that carries only an error, status, pipeline or hints. Pass a type name if you want the empty list.
  - The pipeline `reason` type gains `'deadline_passed'` for `not_run` steps.

### Patch Changes

- **Every michi package is now MIT.** `michi-core`, `michi-pipeline` and `@orin-dx/michi` move from FSL-1.1-MIT to MIT, so you can use them for any purpose with no restriction. `michi-graph` was already MIT. ([#174](https://github.com/orin-dx/michi/pull/174))

  - Why it matters: FSL-1.1-MIT was source-available and barred use for a competing product or service (the "Excluded Purpose"), becoming MIT only two years after each release. MIT has no such restriction and no waiting period.
  - Applies to: releases from 0.13.0 on, for the Rust crates and the npm package alike. The `license` field in `Cargo.toml` and `package.json` and the bundled `LICENSE` files now say MIT.
  - Limits: releases up to 0.12.x keep the license they shipped with. Nothing in the API or behavior changes, and there is nothing to do to adopt this.
- Dependency updates
  - `michi-core` → `0.13.0`

## 0.12.0

_2026-12-28 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.11.0...michi-node@0.12.0)_

### Minor Changes

- **Core-owned memory and render limits for `AgentResponse` and `renderToon`.** Replaces the old cumulative string/structure byte budget with direct held-memory (32 MiB) and per-surface render-size (256 MiB) checks computed by `michi-core`.

  **Breaking:** `AgentResponse` and `renderToon` limit errors now report the held or rendered byte bound instead of `cumulative byte total` / `cumulative held total`: `response would hold N bytes, maximum 33554432`, `response would render up to N bytes, maximum 268435456`, and `output would render up to N bytes, maximum 268435456`. Update any caller matching the previous error strings.

  - Why: plain-text responses no longer pay the 19× worst-case control-character tax, while hostile amplification tables (including a long section name repeated across many cut cells beside another cut section) are rejected up front before rendering.
  - Any single call that passes the per-call caps (16 MiB strings, 1,000,000 cells, 10,000 steps or 30,000 partial-success entries) still fits a fresh `AgentResponse` and leaves the builder unchanged on error.

### Patch Changes

- **Wire consistency, performance, and NAPI string-boundary hardening.** Fixes JSON/TOON parity and validation edge cases across `michi-core` and `@orin-dx/michi`, eliminates hot-path allocations, and guards every remaining NAPI string argument before V8-to-Rust copy.

  - JSON KV floats now round and format through TOON's canonical number writer (`1.5` instead of `1.500`, `0` instead of `-0.00`, `1e+300` instead of 303 digits), matching the TOON text body.
  - `toon::list()` now rejects reserved root keys immediately before item serialization and bails early inside the item loop once `MAX_FIELDS` or `MAX_CELLS` is exceeded, preventing dense-matrix OOMs on rejected inputs.
  - `AgentResponse` omits `"sections"` from JSON and `structuredContent` when validation fails, detects duplicate section names across `Section::kv` and other sections (an earlier `kv_items()` section moves to `{name}_kv` when `items()`, `status()` or `already_done()` claims the type name, and the fixed `status`/`already_done` labels never count as a duplicate, so `AgentResponse::new("status").status(s)` composes with `items()`/`kv_items()` in any order), and sets `budget.truncated` to `true` whenever a TOON cell was cut.
  - In `@orin-dx/michi`, omitting `StatusItem.health` now renders `null` (matching Rust `StatusItem`) and `degraded:` / `error:` prefixes strip once rather than repeatedly; all string-taking exports (`parseRetryAfter`, `truncate`, `new AgentResponse`, `hint`, `recoveryHint`, `truncationHint`, `humanContent`, `renderFor`) now reject oversized strings by UTF-16 length before copying out of V8.
  - Performance improvements: byte-slice bulk escaping shared between TOON and JSON, zero-clone `CallToolResult` / `ContentBlock` serialization, single-section move without memcpy, single-pass `truncate()`, and an O(1) UTF-16 fast path in NAPI string budgeting.
- Dependency updates
  - `michi-core` → `0.12.0`

## 0.11.0

_2026-12-28 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.10.0...michi-node@0.11.0)_

### Minor Changes

- `AgentResponse` can now hold every kind of outcome, so a batch with results, per-operation outcomes and an error is one valid TOON document, one JSON object and one MCP result.

  - New methods: `error`, `partialSuccess`, `pipeline`, `status` and `alreadyDone`. `renderJson()` and `toCallToolResult()` now cover errors too.
  - Their hints and recovery hints join the response's single `help` and `recovery` block.
  - A response with an error and an invalid section reports both on every output: your error leads and stays the JSON `error`, and each validation failure follows its causes as `toon_validation_failed: <message>` (or `kv_validation_failed`). `isError` stays true.
- **Breaking:** the input limit per call, and per `AgentResponse`, is now 16 MiB, down from 64 MiB.

  - Over the limit, a call throws `input byte total N exceeds maximum of 16777216` or `cumulative byte total N exceeds maximum of 16777216`, and the builder is unchanged. Split larger content across calls or trim it.
  - Why: output can be many times larger than input (escaping, repeated names), and at 64 MiB a response could take gigabytes to render or fail only after rendering. Now an oversized response is rejected up front.
  - Long cells and repeated names count toward the limit wherever the output repeats them. Typical responses (short names, cells under 200 chars) are charged about the same as before.
- **Breaking:** the JSON from `renderJson()` and `toCallToolResult().structuredContent` changes in two places.

  - A validation failure is now an `error` object, `{"code": "toon_validation_failed", "message": …, "causes": [], "retryable": false}` (or `kv_validation_failed`). Before it was `isError: true` with no `error` object. The text is unchanged.
  - A section's `totalCount` appears when the total is larger than the rows returned, is `0` for an empty list, and is left out otherwise (before, it was whatever total you passed).
- **Breaking:** `totalCount`, `help[]` and the truncation hint now belong to `AgentResponse`, which places each once for the whole response. The older standalone parameters and functions are removed.

  - `renderToon` no longer takes `totalCount`, `hints` or `truncationHint`, and `renderKv(items)` no longer takes `totalCount` or `hints`. `AgentResponse.items`, `kvItems` and `truncationHint` keep them: use those to attach them.
  - `emptyState` and `emptyStateWithHints` are removed. Use `new AgentResponse(name)` (plus `.hint(..)`).
  - An empty list now renders `name: []` and `totalCount: 0` (it rendered `name: []` alone), also from `AgentResponse.pipeline()` (`step: []`) and `.status()` (`items: []`).
- **Breaking:** `AgentResponse` is now the one way to render an error, a batch's outcomes, pipeline state, a status report or an already-done report. The standalone functions that duplicated it are removed. Below, `r` is `new AgentResponse(name)`.

  - `renderDomainError(code, message, hints, false, causes)` → `r.error(code, message, causes)`, a `r.hint(h)` per hint, then `r.renderText()`.
  - `renderDomainError(code, message, [], true)` → `renderGithubAnnotation(code, message)`.
  - `renderPartialSuccess(completed, failed, skipped)` → `r.partialSuccess('partial_success', completed, failed, skipped)`, then `r.renderText()`.
  - `renderPipeline(steps)` → `r.pipeline('step', steps)`, then `r.renderText()`.
  - `renderStatus(toolName, description, items, hints)` → `r.status(toolName, description, items)`, a `r.hint(h)` per hint, then `r.renderText()`.
  - `renderAlreadyDone(operation, summary, hints)` → `r.alreadyDone(operation, summary)`, a `r.hint(h)` per hint, then `r.renderText()`.
  - `alreadyDone(stored)` and the `AlreadyDone` type are removed: check your stored result yourself (`stored != null`).

  - A full 16 MiB report from one call now fits a new `AgentResponse`, such as 10,000 pipeline steps with 1,660-byte names, which used to throw `cumulative byte total … exceeds maximum of 16777216`. Strings stay capped at 16 MiB per response; the row storage and other bookkeeping beside them count toward a separate 26 MiB total (`cumulative held total … exceeds maximum of 27262976`).

  The replacements also give you `renderJson()` and `toCallToolResult()`. Like any response, they cut a table cell over 200 characters and list it in the `truncated` block; the removed functions never cut.

  New: `renderGithubAnnotation(code, message)` returns a GitHub Actions annotation, `::error title={code}::{message}`, on one line.
- **Breaking:** a batch's outcomes render as one table, and their input is checked harder. Build them with `AgentResponse.partialSuccess(name, completed, failed, skipped)` (`renderPartialSuccess` is removed; see the entry on one render path).

  - Before: a quoted summary line, then separate `completed`, `failed` and `skipped` tables. Now: `name[N]{index,operation,status,reason}:`, one row per operation sorted by index. An empty report renders `name: []` and `totalCount: 0`. Anything that parses the old text must read the new table.
  - It takes `CompletedOp[]` and `SkippedOp[]` in place of `OpRef[]`.
  - It throws when an `index` appears twice across the three lists, and when a completed operation has a `reason`. Before, a duplicate rendered as two outcomes and the reason was dropped without a word.
- **Breaking:** `renderToon`, `renderKv` and `kvItems` now reject more names, so caller data cannot pose as michi's own keys.

  - `budget`, `sections`, `provenance`, `error`, `message`, `causes` and `exit_code` join `totalCount`, `help`, `recovery` and `truncated` as reserved, as a list type name or a key-value key. The error message lists the reserved keys.
  - Rename any key or list type that matches one, for example a `message` field becomes `commit_message`.

### Patch Changes

- Dependency updates
  - `michi-core` → `0.11.0`

## 0.10.0

_2026-11-15 · [compare](https://github.com/orin-dx/michi/compare/michi-node@0.9.0...michi-node@0.10.0)_

- Released together with the `michi` fixed group.

## 0.9.0

- Released together with the `michi` fixed group.

## 0.8.0

- michi-core: truncation is reported out of band, and `DomainError::from_error` no longer copies the cause chain.
  
  **Truncated TOON cells.** A cell longer than `max_cell_len` used to end in text such as `(233 more chars — use full=true)`, and a cell whose own data ended the same way was indistinguishable from a real cut. A cut cell now keeps `max_cell_len - 1` chars and ends in a plain `…`, and every cut is listed in a new `truncated[N]{row,field,removed}:` block after the list (`row` is 0-based, `removed` is the chars cut). `truncation_hint` (`truncationHint` in Node) still carries your "get it in full" instruction, now as one extra line in `help[]` (`Cut cells are listed in the truncated block; use full=true for the full value`) that appears only when a cell was cut. `AgentResponse` merges that line into its own hints, in the text, JSON and MCP outputs. `truncated` is now a reserved list type name, like `totalCount`, `help` and `recovery`. `truncate()`, `truncate_inline()` and the Node `truncate()` are unchanged: they still append the in-band suffix, so use them for a single free-text string, not for TOON cells.
  
  Migrate: anything that parsed `(N more chars` out of a cell should read the `truncated` block instead; snapshots of truncated output need regenerating; rename a list type called `truncated`.
  
  **`DomainError::from_error`** now keeps only the error's own `Display` as `message`. The `source()` chain, which often holds URLs with tokens or file paths, stays out of agent-visible output. To keep the chain as `causes`, call the new `DomainError::from_error_with_causes` (the old behaviour). The top-level message is still shown, so make sure it is safe too.
  
  **Docs.** `docs/spec/02-toon-format.md` has a new trust model section: michi guarantees one value cannot create extra lines, fields or cells, and does not stop prompt injection in data; hints, recovery text, error messages, type and field names come from the tool author, never from data.
- Docs: the README now scopes its TOON claims to what was measured (token savings on flat, uniform 100-row lists; retrieval accuracy within noise on single-hop questions), says TOON here is for models reading tool output, and states that `michi-pipeline` resume is at-least-once per step unless the step passes its idempotency key to a downstream that deduplicates. Adds a plain License section.
- `truncate()` reports the cut outside the text. The old form appended `" (N more chars — use hint)"` inside the returned string, which data could imitate, the same flaw cut TOON cells had. Now `truncate(content, max_chars)` returns `Truncated { content, original_chars, removed }`: text that fits comes back unchanged, and a longer text keeps its first `max_chars - 1` chars and ends in a plain `…`. `Truncated::hint(guidance)` gives the `cut N of M chars; …` line for the response's `help[]`.
  
  Migrate: drop the `hint` argument; read `removed` (or call `hint(guidance)`) instead of parsing the suffix; replace `truncate_inline(c, n, h)` with `truncate(c, n).content` and report the cut yourself. In Node, `truncate(content, maxChars)` now returns `{ content, originalChars, removed, wasTruncated }` instead of a string.
- The Node package's TypeScript types lose their `Js` prefix: `ToonValue`, `ToonOptions`, `KvItem`, `RecoveryHint`, `StatusItem`, `FailedOp`, `PipelineStep`, `AlreadyDone`, `ContentBlock`, `Annotations`, `CallToolResult` and `Truncated` (the `AgentResponse` class already had none). Runtime behavior is unchanged except that error messages name the new type (`ToonValue must be an object`). `renderDomainError`'s `code` is now typed as the union of the nine error labels (`'invalid_input' | 'not_found' | ...`) instead of `string`; the runtime still rejects anything else. Migrate: rename the imported types.

## 0.7.1

- Docs and doc comments match the 0.7 code: the READMEs, crate and module docs, and the Node package's API tables list every export (`parseRetryAfter`, `nextRetryDelay`, `isRetryableStatus`, `AgentResponse.renderFor`, `.hasHumanContent`), and several comments that described removed behavior are corrected. No behavior changes.

## 0.7.0

- Released together with the `michi` fixed group.

## 0.6.0

- Released together with the `michi` fixed group.

## 0.5.0

- Fix review findings: a per-object byte budget for Node's `AgentResponse`, tiny floats that rendered `0`, schemas that disagreed with serde, and retry defaults that claimed a timeout was safe to retry.
  
  - @orin-dx/michi: one `AgentResponse` now holds at most 64 MiB of strings across all its calls, not 64 MiB per call (65 separate 1 MiB hints were accepted and rendered 68 MB). Replacing `items`, `kvItems`, `truncationHint` or `humanContent` gives the old value's bytes back. Over the total, a call throws `cumulative byte total N exceeds maximum of 67108864` and leaves the builder unchanged. The constructor's `typeName` and `emptyState`'s `typeName` are capped at 4 KiB, `humanContent` at 1 MiB.
  - michi-core, @orin-dx/michi: floats needing more than 255 decimal places no longer render `0`. Without `decimalsVal`, `1e-300` and `5e-324` render as themselves. New `KvValue::FULL_PRECISION` (255) never rounds, in TOON and the JSON companions; a smaller decimals count still rounds as asked.
  - michi-core: `RecoveryHint` deserialization accepts floats of any size (tiny ones such as `1e-300` were rejected) and integers past `i64::MAX` that have an exact float form, so a hint's own serialized floats (`Float(1e19, 0)`) read back. An integer past `i64::MAX` that would be rounded (`18446744073709551615`) is still rejected; send it as a string. The schema says so in its description.
  - michi-core: the JSON Schemas of `KvValue::Int`, `toon::Value::Int`, `toon::Value::UInt` and `KvValue::Float`'s decimals state the bounds serde enforces.
  - michi-core: `DomainError::new` defaults `retryable` to `false` for `Timeout` and `ExternalFailure` (it was `true`): the request may have taken effect. `retryable` means calling again is expected to help without repeating an effect; pass `.retryable(true)` when the operation is idempotent. `RateLimited` and `Unavailable` stay retryable. A `Timeout` not marked retryable is the new `ErrorClass::Ambiguous` (it was classed `Transient` through the old default), and carries the hint `MAY_HAVE_TAKEN_EFFECT_HINT` until `.retryable(true)` removes it. `is_retryable_status` documents that 502 and 504 are safe to retry only for idempotent requests.
  - michi-core, @orin-dx/michi: `parse_retry_after` treats a pre-1970 HTTP-date as a past date (zero delay), rejects unpadded or signed digit fields such as `+8:+9:+7`, and saturates delay-seconds past `u64::MAX` instead of returning `None`.
  - michi-core: rendering recovery params with repeated-key de-duplication is linear (40,000 params took 1.77 s).
  - michi-core: `MAX_CELLS` counts one cell per row when a list has no fields, so `toon::list` of millions of empty items is rejected with `TooManyCells`.

## 0.4.0

- Oversize inputs are now rejected quickly instead of costing seconds and gigabytes.
  
  - michi-core: TOON lists are capped at 1,000 fields (`toon::MAX_FIELDS`), 1,000,000 cells (`toon::MAX_CELLS`) and a 256-char truncation hint (`toon::MAX_TRUNCATION_HINT_CHARS`). `ToonOptions::validate()` and `toon::list()` return the new `ToonError::TooManyFields`, `TooManyCells` and `TruncationHintTooLong` variants, and `AgentResponse` reports them as a `toon_validation_failed` error block with `isError` set. Valid lists render exactly as before, and `AgentResponse` no longer copies its rows on each render.
  - @orin-dx/michi: collection arguments are checked before they are converted, and each call is limited to 1,000,000 cells and 64 MiB of strings (1 MiB per cell, hint or message; 4 KiB per type name, field name, key or truncation hint). Rejecting a 100,001-row `renderToon` input now takes well under a millisecond, and a JS string reused across many cells is counted every time it is used. TypeScript types are unchanged.
  - michi-pipeline: `resume` and `Plan::new` are linear in the number of steps and dependencies; resuming 50,000 steps takes about 20 ms instead of seconds.
- @orin-dx/michi: four new exports cover the rest of the michi-core rendering surface.
  
  - `renderPartialSuccess(completed, failed, skipped)` renders a partial-success report: the summary, `completed[N]`, the `failed[N]{operation,reason}:` table, `skipped[N]`, then the failed operations' recovery hints as one `recovery[N]{tool,params,reason}:` table. A failed op is `{ operation, reason, recovery?: { tool, reason? } }`.
  - `renderPipeline(steps)` renders `step[N]{id,name,status,reason}:`. `status` and `reason` are typed `StepStatus` labels (`completed`, `outcome_unknown` with `timeout`, `skipped` with `prerequisite_failed`, …); an unknown status, a missing or unknown reason, or a reason on a status that takes none throws.
  - `emptyStateWithHints(typeName, hints)` is `emptyState` plus a `help[N]: …` block, and throws `toon_validation_failed: …` for a reserved type name like `emptyState`.
  - `alreadyDone(stored)` classifies an idempotency lookup: `{ done: true, result }` for any stored string, `{ done: false }` for `null` or `undefined`.
  - All four check their inputs before converting them: at most 10,000 entries per list, 4 KiB per id, operation, status or reason label, 1 MiB per name, reason or hint, and 64 MiB of strings per call.
- @orin-dx/michi now ships native binaries for linux-arm64 (glibc and musl) and Intel macOS.
- @orin-dx/michi: no silent rounding and no invalid TOON.
  
  - `emptyState` throws `toon_validation_failed: …` for a reserved `typeName` (`totalCount`, `help`, `recovery`), like `renderToon`. It returned invalid TOON before.
  - `renderKv`, `renderStatus` and `AgentResponse.kvItems` keep a float exact when `decimalsVal` is absent: `1e-7` renders `1e-7` and `1.23456789` stays `1.23456789`. They rounded to 6 places, so small values rendered `0`. An explicit `decimalsVal` still rounds.
  - `AgentResponse` on the KV path with no items keeps its total count (`totalCount: 0`) instead of rendering an empty body.
  - michi-core's fixes to recovery hints (no duplicate keys), empty states, Retry-After parsing and sub-millisecond delays apply here too; see the michi-core changelog.
- Packaging and docs: the minimum supported Rust version is now 1.93 (was 1.96). The crates and npm packages ship their license text, michi-pipeline ships a README, docs.rs builds michi-core with the `serde`, `schemars` and `miette` features, the READMEs' links work on crates.io and npm, and michi-pipeline re-exports `RetryConfig`, `RetryConfigError`, `RetryBudget` and `IdempotencyKey`, so configuring retries needs no direct michi-core dependency.
- Report what a list cap cut, and keep an error's cause chain apart from its hints.
  
  - michi-core: new `TruncationOutcome<T>` (`kept`, `total_before`, `truncated()`, `omitted()`) reports what a cap on a list cut, however you chose the survivors. `truncate_by_count(items, max)` keeps the first `max`; `truncate_by_size(items, budget, size_of)` keeps items in order while your `size_of` (bytes, tokens, …) fits the budget. Wrap your own selection with `TruncationOutcome::new(kept, total_before)`. `hint(guidance)` returns `showing 2 of 5; {guidance}`, or `None` when nothing was cut.
  - michi-core: `AgentResponse::truncation(&outcome, guidance)` sets `totalCount` and adds that hint in one call, so the two always agree. Pass `outcome.kept` to `.items(...)` as before.
  - michi-core: `DomainError` has a `causes` field and a `.cause(text)` builder for why an error happened, separate from `hints` (what to do next). `render()` writes them as `causes[N]: …` after `message`; `render_json()`, serde and the JSON Schema add a `causes` array (`[]` when empty); with `miette`, `help()` lists them as `caused by: …` lines after the hints.
  - michi-core: `DomainError::from_error(code, &err)` takes the message from `err` and one cause per `source()` link, outermost first, skipping a link whose text the previous one already includes (common with `#[error("…: {0}")]`).
  - @orin-dx/michi: `renderDomainError` takes an optional fifth argument, `causes` (string array), rendered as `causes[N]: …`. Each cause is capped at 1 MiB and counts toward the call's 64 MiB limit.

## 0.3.1

- First published release. `@orin-dx/michi` installs a release-built native binary through its per-platform packages (`@orin-dx/michi-darwin-arm64`, `@orin-dx/michi-linux-x64-gnu`, `@orin-dx/michi-linux-x64-musl`) and ships its TypeScript declarations.
- Joined the `michi` group at this version.

## 0.3.0

- Versions in lockstep with the `michi-core` and `michi-pipeline` crates (0.3.0); the exports now come from `michi-core`'s `napi` feature.
- Every rendered string is TOON 4.4: empty lists render `key: []`, null cells `null`, empty strings `""`, help blocks inline (`help[N]: a,b`), KV/error/status/recovery blocks as TOON, and no output ends with a newline. See `crates/michi-core/CHANGELOG.md` for the full list.
- `renderToon`/`AgentResponse` quote, escape and canonicalize values per the spec; integers above `Number.MAX_SAFE_INTEGER` are not affected (inputs are validated JS safe integers).
- An `AgentResponse` whose rows fail validation now reports `isError: true` in `toCallToolResult()` and `renderJson()`.
- Truncated cells say how many characters were cut and no longer suggest `full=true`; pass the new `JsToonOptions.truncationHint` / `AgentResponse.truncationHint()` to add your own instruction.
- `renderKv` throws `kv_validation_failed: …` for duplicate or reserved keys (`totalCount`, `help`, `recovery`).

## 0.2.0

- Every numeric argument crossing the NAPI boundary is now validated through a dedicated newtype (`JsCount`, `JsInt`, `JsRanged`/`JsDecimals`/`JsRetryCount`/`JsHttpStatus`, `JsFloat`, `JsUnitInterval`, `JsDelayMillis`) instead of ad hoc per-call-site coercion. Generated TypeScript signatures are unchanged (still plain `number`), but out-of-domain values that were previously silently coerced now throw:

  - `truncate`'s `maxChars` and `JsToonOptions`/`JsAgentResponse`'s `totalCount`: a negative or fractional value was previously clamped to `0` (or, for `JsToonOptions.totalCount`, silently dropped); now rejected with a thrown error.
  - `JsToonValue.decimalsVal`: a value outside `[0, 20]` was previously clamped into range; now rejected.
  - `nextRetryDelay`'s `maxRetries`/`attempt`, `baseDelayMs`/`maxDelayMs`, `jitterFactor`/`jitterSeed`, and `retryAfterMs`: all seven parameters now go through the same validating newtypes and reject non-finite, negative, fractional (where integral), or overflow-inducing values with a consistent error message, instead of the previous ad hoc validation that only covered a subset of these parameters.
  - `isRetryableStatus`'s `status`: a value outside `[100, 599]` was previously coerced to `0` via a fallible cast with a silent fallback; now rejected.
  - `JsToonValue.intVal` widened from a 32-bit range to the full JS-safe-integer range (`±9007199254740991`), so large integers (for example millisecond timestamps) round-trip losslessly through `renderToon`/`renderKv` instead of being truncated to 32 bits.

- NAPI `renderToon()` rejections are now prefixed `toon_validation_failed: ` (e.g. `toon_validation_failed: row 0 has 1 values but 2 fields declared`). Previously the rejection reason was the bare validation message. Any caller matching on exact error text needs to update for the new prefix.
- `renderToon`, `renderKv`, `renderStatus`, and `JsAgentResponse#items`/`#kvItems` now reject a `JsToonValue` whose declared `type` doesn't match its payload, instead of silently defaulting. Previously, `{ type: 'int' }` with `intVal` omitted rendered as `0`, and an unrecognized `type` (e.g. a typo like `'integer'`) silently rendered as `null`/dropped the value. Both cases now throw a descriptive error (e.g. `JsToonValue: type is "int" but intVal is missing`, or `JsToonValue: unknown type "integer": expected "str", "int", "float", "bool", or "null"`) before any rendering happens.
