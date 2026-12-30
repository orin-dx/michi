---
michi-core: minor
michi-pipeline: minor
michi-node: minor
---

**One way to say each thing before 1.0.** Removes `Sensitive<T>` and `as_error()`, gives every error block an `exit_code`, reports deadline steps that never ran as `NotRun`, and lets closure steps take a precheck.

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
