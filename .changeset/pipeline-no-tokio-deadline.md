---
michi-pipeline: minor
---

**Removed `tokio::time::Instant` from `michi-pipeline`'s public API.** `StepContext` now exposes `remaining()` and `attempt_remaining()` returning `Option<Duration>` so a future `tokio` major release does not force a breaking `michi-pipeline` API change.

**Breaking:** `StepContext::deadline()` and `StepContext::attempt_deadline()` are removed. Use `StepContext::remaining()` and `StepContext::attempt_remaining()` instead.
