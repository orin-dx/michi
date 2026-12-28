---
michi-core: minor
---

**Renamed `michi_core::idempotency` to `michi_core::partial_success` and encapsulated `RecoveryHint` fields.** Aligns module naming with its contents and enforces unique `RecoveryHint` parameter keys by construction.

**Breaking:** `michi_core::idempotency::*` imports move to `michi_core::partial_success::*` (root re-exports `michi_core::{PartialSuccess, CompletedOp, FailedOp, SkippedOp, DuplicateOpIndex}` are unchanged). Direct field access on `RecoveryHint` (`hint.tool`, `hint.params`, `hint.reason`) no longer compiles — use `hint.tool()`, `hint.params()`, and `hint.get_reason()` instead, and add parameters via `RecoveryHint::param()`.
