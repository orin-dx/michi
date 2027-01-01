---
michi-core: minor
michi-node: minor
---

**Rendered error blocks no longer end with `exit_code: 1`.** The line was always 1 and carried nothing the `error:` line did not already say.

- Where it was: `DomainError::render` in text form, an `AgentResponse` with `.error()`, michi's own `toon_validation_failed` and `kv_validation_failed` blocks, and the `body` string of the JSON render (the text before help and recovery). Before: `error: not_found\nmessage: m\nexit_code: 1\nhelp[1]: h`. Now: `error: not_found\nmessage: m\nhelp[1]: h`.
- `exit_code` is no longer a reserved root key. A KV key, a section name or a TOON type name `exit_code` is now accepted instead of rendering a validation error.

**Action:** code or tests that match the exact error text, or parse `exit_code` out of it, must drop that line. Snapshot tests of error output need re-recording.

**Rust (`michi-core`)**

**Breaking:** `DomainError::exit_code()` always returned 1 and is removed. Use your own process exit status (for example 1) where you called it. `PartialSuccess::exit_code()` is unchanged.

**JS (`@orin-dx/michi`)**

- The rendered text and the `body` from `renderJson()` lose the line, and the `AgentResponse` setters accept `exit_code` as a key or name.
- There was no JS `exitCode` method, so nothing is removed from the API.
