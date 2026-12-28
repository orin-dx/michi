# Pipeline Effect Model, Precheck, and Durable Starts

> **Reference note:** The canonical specification for `michi-pipeline` is [08-pipeline-execution.md](08-pipeline-execution.md). This companion document summarizes the failure effect model, opt-in prechecks, and durable start recording implemented in `michi-pipeline`.

## Two facts per failure

Retries and `resume` must not blindly repeat work whose side effect may already have landed. Every failed attempt in `michi-pipeline` therefore carries two independent facts:

- **`retryable`** (`ExecutionError::is_retryable()`): would trying again help?
- **`effect`** (`ExecutionError::effect()`): did the attempt's side effect land? Either `Effect::NotApplied` (it certainly did not) or `Effect::Unknown` (it may have).

`Effect` is `#[non_exhaustive]` and intentionally has no `Applied` variant for failures: a step that knows its effect landed and still failed should explain that in its error message and report `Effect::Unknown`, so `resume` holds it instead of re-running it. The default is `Effect::Unknown`, so an unclassified failure is never treated as safe to repeat.

The scheduler derives retry, terminal status, and resume behavior from those two facts plus the step's `Replay` class:

| Phase | `effect: NotApplied` | `effect: Unknown` |
| --- | --- | --- |
| **Retried in this run** | if `retryable` | if `retryable` and the step is `Idempotent` or `Prechecked` |
| **Terminal status (last attempt)** | `Failed` | `Idempotent`: `Failed`; otherwise `OutcomeUnknown(cause)` |
| **Resume** | runs again | `Idempotent`: runs again; `Prechecked`: precheck decides; otherwise held until verified |

### Error classification

| Error | `retryable` | `effect` |
| --- | --- | --- |
| `CircuitOpen` (step never invoked) | yes, after `retry_after` | `NotApplied` |
| `Cancelled` returned by the step (stopped before effect) | no | `NotApplied` |
| `DeadlinePassed` (group window closed before start, or poll expired) | no | `NotApplied` |
| HTTP 429, 503 | yes | `NotApplied` |
| HTTP 4xx other than 429 (including 408) | no | `NotApplied` |
| HTTP 502, 504 | yes | `Unknown` |
| HTTP 500 and other 5xx | no | `Unknown` |
| `Timeout`, `Interrupted` | yes | `Unknown` |
| `Panicked`, `AmbiguousOutcome` | no | `Unknown` |
| `Failed { message, retryable, effect }` | as given | as given |

A step whose 4xx can follow a partial write (or whose 503 comes from a proxy or CDN that may have timed out after the origin committed) should return `ExecutionError::failed(...)` (or `ExecutionError::transient(...)` for idempotent/prechecked steps) rather than the raw HTTP status.

Four constructors cover every `ExecutionError::Failed` combination:

| Constructor | `retryable` | `effect` | Use it when |
| --- | --- | --- | --- |
| `ExecutionError::failed(msg)` | no | `Unknown` | Default: something failed and you cannot vouch for the effect |
| `ExecutionError::refused(msg)` | no | `NotApplied` | You rejected the work before doing anything (validation, failed precondition) |
| `ExecutionError::rejected(msg)` | yes | `NotApplied` | A dependency turned the request away; retrying later may work |
| `ExecutionError::transient(msg)` | yes | `Unknown` | A transport-level hiccup mid-request; only idempotent or prechecked steps retry it |

`ReplayClass` summarizes each attempt in `AttemptRecord`: `NotExecuted` (`CircuitOpen`, `Cancelled`), `Rejected` (retryable, not applied), `Refused` (not retryable, not applied), and `Ambiguous` (effect unknown).

A non-idempotent step ending with an unknown effect without a more specific cause (such as `failed(msg)` or HTTP 500) finishes as `OutcomeUnknown(UnknownCause::StepFailed)`, rendered `outcome_unknown` with reason `step_failed`, wrapped in `ExecutionError::AmbiguousOutcome`.

## Precheck (`Replay::Prechecked`)

A step that can inspect external state before acting can opt into `Replay::Prechecked` and implement `Step::precheck`:

```rust
pub trait Step: Send + Sync {
    fn run<'a>(&'a self, ctx: &'a StepContext) -> StepFuture<'a>;
    fn replay(&self) -> Replay { Replay::NotIdempotent }
    fn precheck<'a>(&'a self, ctx: &'a StepContext) -> PrecheckFuture<'a> {
        Box::pin(async { Ok(Precheck::Unknown) })
    }
}

#[non_exhaustive]
pub enum Precheck {
    /// The effect is already in place: skip running the step.
    Applied,
    /// There is authoritative proof the effect is absent: run the step.
    NotApplied,
    /// Cannot tell (eventual consistency, soft read error): do not run the step.
    Unknown,
}
```

- **When it runs:** before every attempt of a `Replay::Prechecked` step, after breaker admission, in both fresh runs and resumed runs. It runs under the attempt timeout, is not recorded as an attempt, does not draw from the retry budget, and is not reported to the circuit breaker.
- **`Precheck::Applied`:** the step ends `CompletedEarlier` with reason `already applied (precheck)`, and dependents proceed.
- **`Precheck::NotApplied`:** the attempt runs. Only return `NotApplied` when the read is authoritative; stale caches should return `Unknown`.
- **`Precheck::Unknown`** (or a precheck timeout / retryable error): no attempt runs. If no attempt has run yet, the step ends `NotRun(NotRunReason::Unverified)` so dependents are skipped and `resume` tries again. If an earlier attempt in the run had an unknown effect, the step ends `OutcomeUnknown`; if the earlier attempt was `NotApplied`, the step ends `Failed` with that attempt's error.
- **`Err(ExecutionError::refused(..))` (or non-429 HTTP 4xx) from precheck:** fails the step outright as `Failed` (unless an earlier attempt in the same run already had an unknown effect, in which case `OutcomeUnknown` is preserved).
- **Resume precedence:** on `resume`, `Replay::Prechecked` steps with `OutcomeUnknown`, `Panicked`, or `Running` run precheck automatically. An explicit `ResumeOptions::verified` verdict takes precedence (`Verification::Applied` skips execution; `Verification::NotApplied` still runs precheck before invoking the step).

## Durable starts (`DurableObserver`)

With a plain `StepObserver`, a panic or storage error inside `on_step_started` still dispatches the step, leaving a crash window where a rebuilt record shows a step that actually ran as `Pending`. `ExecOptions::durable_starts` closes that gap by requiring a `DurableObserver`:

```rust
pub trait DurableObserver: StepObserver {
    /// Persist the in-flight marker; return `Ok` only once it is saved. `Err` or a panic stops the step.
    fn record_start(&self, run_id: &RunId, step_id: &StepId) -> Result<(), String>;
}
```

- `record_start` runs instead of `on_step_started` before the step's first attempt on a blocking thread owned by that step's task. Parallel steps call `record_start` concurrently, so implementations must be thread-safe.
- Returning `Ok(())` lets the step run (unless cancelled or its deadline group expired while saving).
- Returning `Err(reason)` or panicking stops the step without invoking `Step::run`: it ends `NotRun(NotRunReason::StartNotRecorded)`, dependents are skipped, independent branches continue under `SkipDependents`, and `resume` runs it again.

## Resume decision table

| Prior status | Resume action |
| --- | --- |
| `Completed`, `CompletedEarlier` | Not run; carried over as `CompletedEarlier` |
| `Failed` with `Effect::NotApplied`, or any `Failed` idempotent step | Runs again |
| `Failed` with `Effect::Unknown` on a non-idempotent step | Held for verification (becomes `OutcomeUnknown(StepFailed)`); `Prechecked` steps run precheck |
| `Skipped`, `NotRun`, `Pending`, missing | Runs again |
| `OutcomeUnknown`, `Panicked`, `Running` | Verdict decides if supplied; else `Idempotent` runs again, `Prechecked` runs precheck, `NotIdempotent` is held |

Records deserialized from older versions that lack `effect` on `Failed` errors default `effect` to `Effect::Unknown`, so `resume` holds them safely. See [08-pipeline-execution.md](08-pipeline-execution.md) for the full execution, scheduling, breaker, and persistence rules.
