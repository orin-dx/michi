---
michi-pipeline: minor
---

**Pipeline execution correctness fixes, O(V log V) concurrency-key scheduling, and bounded `BreakerRegistry` memory.** Fixes seven edge-case defects in resume, outcome classification, polling, prechecks, circuit breakers, and zero-length deadline groups, and adds breaker cleanup methods for long-lived hosts.

- **Consistent outcome and resume behavior:**
  - `RunRecord::outcome()` now aligns with `RunRecord::needs_verification()` and `resume()` via `StepRecord::awaits_verification()`, so non-idempotent `Panicked` steps report `RunOutcome::OutcomeUnknown`, rebuilt idempotent `Running` steps report `RunOutcome::Failed`, and held steps preserve their stricter replay class across repeated resumes.
  - `resume()` now materializes missing plan steps as `Pending` and runs prerequisite inference unconditionally, catching missing completed prerequisites and contradictory records even when a deserialized record lists fewer steps than the plan.
- **Polling, precheck, breaker, and deadline-group fixes:**
  - `poll_step` now bounds each check with `timeout_at` clamped to the attempt deadline so synchronous work before a check future cannot push the inner timer past the outer timeout and turn `DeadlinePassed` into a retryable `Timeout`.
  - `Replay::Prechecked` steps no longer invoke `Step::run` after a deadline expires during precheck, and now report a prior attempt's failure to the circuit breaker when a retry precheck returns `ExecutionError::refused`.
  - `BreakerConfig::new` floors any sub-millisecond `open_duration` to 1 ms instead of truncating it to 0 ms and bypassing `Open`.
  - `ExecOptions::group_deadline(_, Duration::ZERO)` with `durable_starts` now grants the group's first step its documented 1 ms attempt while skipping subsequent members.
- **Performance and memory bounds:**
  - Concurrency-key scheduling now promotes waiting steps back into the ready set on slot release, eliminating the O(V x K) scan across all limited keys per dispatch.
  - `BreakerRegistry` uses an `RwLock` read-lock fast path on breaker lookups and adds `BreakerRegistry::remove(key)` and `BreakerRegistry::prune_closed()` so long-lived hosts with dynamic keys can bound memory.
