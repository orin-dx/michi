---
michi-core: minor
michi-pipeline: minor
---

**A few implementation details left michi-core's public API before 1.0, and `ErrorCode::ALL` and `StepStatus::ALL` are now slices, so adding a variant is no longer a breaking change.**

**Breaking:**

- `ErrorCode::ALL` and `StepStatus::ALL` were arrays (`[Self; 9]`, `[Self; 17]`) and are now `&'static [Self]`. `for code in ErrorCode::ALL` now yields `&ErrorCode`: write `ErrorCode::ALL.iter().copied()` where you need values, and drop any length in a type (`[ErrorCode; 9]` → `&[ErrorCode]`).
- `ErrorCode::is_retryable_by_default`, `may_have_taken_effect` and `default_class` are no longer public. Read the same facts from the error: `DomainError::is_retryable()` and `DomainError::class()`.
- `UnknownErrorCode`'s field is private. Its `Display` still names the label that failed to parse.
- The `napi` module is private and the `napi` feature is documented as internal: it only builds the Node package and never added Rust API.
- michi-pipeline: `ExecStep::effective_breaker_key` is no longer public; it was the scheduler's own lookup. A step's breaker key is the one you set with `breaker_key`, or its id.
