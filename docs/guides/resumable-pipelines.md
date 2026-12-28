# Resumable Pipelines (`michi-pipeline`)

`michi-pipeline` runs a validated DAG of async steps on Tokio and returns a `RunRecord` describing every step's outcome. Unlike plain retry loops, it refuses to blindly re-run non-idempotent work whose side effect may already have landed.

## 1. Define a validated `Plan`

Build steps with `ExecStep` and validate the dependency graph up front with `Plan::new`. Validation uses `michi-graph` internally and reports every violation (duplicates, unknown dependencies, self-dependencies, cycles) at once before anything executes:

```rust
use std::num::NonZeroUsize;
use std::time::Duration;
use michi_pipeline::{
    execute, step_fn, ExecOptions, ExecStep, Mode, Plan, RetryBudget, RetryConfig, RunId, RunOutcome, StepId,
};

async fn run_deploy() -> Result<(), Box<dyn std::error::Error>> {
    let build = StepId::try_new("build")?;
    let upload = StepId::try_new("upload")?;

    let plan = Plan::new(vec![
        ExecStep::new(build.clone(), "Build artifact", step_fn(|_ctx| async { Ok(()) }).idempotent()),
        ExecStep::new(
            upload,
            "Upload artifact",
            step_fn(|ctx| async move {
                // Stable across attempts and resume ("run-1:upload"); pass to a deduplicating API.
                let _idem_key = ctx.idempotency_key();
                Ok(())
            }),
        )
        .depends_on(build)
        .concurrency_key("registry"),
    ])?;

    let options = ExecOptions::new()
        .mode(Mode::Parallel { max_concurrency: NonZeroUsize::new(4).unwrap() })
        .concurrency_limit("registry", NonZeroUsize::new(2).unwrap())
        .retry(RetryConfig::new(3, Duration::from_millis(200), Duration::from_secs(10), 0.2))
        .retry_budget(RetryBudget::new(0.1, 10, 100))
        .attempt_timeout(Duration::from_secs(30));

    let record = execute(&plan, RunId::try_new("run-1")?, &options).await;
    if record.outcome() != RunOutcome::Succeeded {
        eprintln!("{}", record.render());
    }
    Ok(())
}
```

Use `RunId::unique("deploy")` when you want a fresh unique run ID without adding a UUID crate (keep the prefix under ~30 bytes so the generated ID stays within `MAX_ID_LEN = 64`).

## 2. Choose the right `Replay` class

Every step declares how safe it is to repeat:

| Replay class | When to use | Behavior on ambiguous failure (`Effect::Unknown`) |
| --- | --- | --- |
| `Replay::NotIdempotent` _(default)_ | Non-idempotent writes without an external check (e.g. billing, sending email, publishing without deduplication) | Never auto-retried; ends `OutcomeUnknown` and `resume` holds it until you supply a `Verification` verdict |
| `Replay::Idempotent` | Reads, pure builds, or writes that pass `ctx.idempotency_key()` to a deduplicating downstream (`.idempotent()` on `step_fn` / `step_blocking`) | Auto-retried on retryable errors; `resume` re-runs it automatically |
| `Replay::Prechecked` | Writes where your code can authoritatively inspect whether the effect already landed (implement `Step::precheck`) | `precheck()` runs before every attempt and on `resume`: `Applied` ends `CompletedEarlier`, `NotApplied` runs the step, `Unknown` stops safely without running |

Example of a `Replay::Prechecked` step:

```rust
use michi_pipeline::{ExecutionError, Precheck, PrecheckFuture, Replay, Step, StepContext, StepFuture};

struct PublishPackage;

impl Step for PublishPackage {
    fn replay(&self) -> Replay {
        Replay::Prechecked
    }

    fn precheck<'a>(&'a self, _ctx: &'a StepContext) -> PrecheckFuture<'a> {
        Box::pin(async {
            // Return `Precheck::NotApplied` only with authoritative proof.
            // If a registry cache might be stale, return `Precheck::Unknown`.
            Ok(Precheck::NotApplied)
        })
    }

    fn run<'a>(&'a self, _ctx: &'a StepContext) -> StepFuture<'a> {
        Box::pin(async { Err(ExecutionError::failed("connection reset during upload")) })
    }
}
```

Choose the `ExecutionError` constructor that matches whether an effect could have landed:

- `ExecutionError::refused(msg)` — not retryable, `Effect::NotApplied` (validation or precondition failure before acting; `resume` re-runs it).
- `ExecutionError::rejected(msg)` — retryable, `Effect::NotApplied` (dependency turned the request away before applying; retried for every step).
- `ExecutionError::transient(msg)` — retryable, `Effect::Unknown` (mid-request transport error; retried only for `Idempotent` or `Prechecked` steps).
- `ExecutionError::failed(msg)` — not retryable, `Effect::Unknown` (default when you cannot vouch for the effect).

### Handling 503 behind a proxy or CDN

`ExecutionError::Http { status: 503, .. }` defaults to `Effect::NotApplied` and retryable, matching an origin server shedding load. If a non-idempotent request passes through a CDN, load balancer, or reverse proxy that can emit 503 _after_ the origin committed the request, map 503 explicitly so the executor treats its effect as unknown:

```rust
use michi_pipeline::ExecutionError;

fn map_http_error(status: u16, body: &str) -> ExecutionError {
    match status {
        // Behind a proxy, 503 does not prove the origin rejected the write.
        503 => ExecutionError::failed(format!("503 from proxy: {body}")),
        _ => ExecutionError::Http { status, message: body.to_string(), retry_after: None },
    }
}
```

Use `ExecutionError::transient(...)` instead of `failed(...)` if the step is `Idempotent` or `Prechecked` and should still retry.

## 3. Persist progress for crash recovery

Two persistence patterns work cleanly with `michi-pipeline`:

1. **Snapshot the finished `RunRecord`** (enable the `serde` feature on `michi-pipeline`): serialize `record` to JSON or disk after `execute` returns, then deserialize it before calling `resume`.
2. **Stream every step start and finish** so even a hard process crash mid-run leaves an accurate record: implement `DurableObserver` (whose `record_start` runs concurrently on a blocking thread before each step's first attempt) and pass it via `ExecOptions::durable_starts(observer)`.

With an append-only log storing `StepRecord::in_flight(step_id, name)` in `record_start` and the finished `StepRecord` in `on_step_finished`, rebuild the run after a crash using `RunRecord::from_parts`:

```rust
use michi_pipeline::{Plan, PlanFingerprint, ResumeError, RunId, RunRecord, StepRecord};

fn rebuild_after_crash(
    run_id: RunId,
    saved_fingerprint: PlanFingerprint,
    plan: &Plan,
    saved_records: Vec<StepRecord>,
) -> Result<RunRecord, ResumeError> {
    // Last record per step wins; missing steps become Pending; Running steps await verification;
    // prerequisites of any completed step are inferred as CompletedEarlier.
    RunRecord::from_parts(run_id, saved_fingerprint, plan, saved_records)
}
```

Because `durable_starts` refuses to invoke a step if `record_start` returns `Err` or panics (ending that step `NotRun(StartNotRecorded)`), a step that actually ran can never be misread as `Pending` after a crash.

## 4. Verify ambiguous steps and call `resume()`

Inspect `prior.needs_verification()` to see which steps `resume` will hold until you confirm whether their effect landed, record each verdict in `ResumeOptions`, and resume under the exact same `Plan`:

```rust
use michi_pipeline::{resume, ExecOptions, Plan, ResumeError, ResumeOptions, RunRecord, Verification};

async fn continue_run(prior: &RunRecord, plan: &Plan) -> Result<RunRecord, ResumeError> {
    let mut opts = ResumeOptions::new(ExecOptions::new());

    for step in prior.needs_verification() {
        // Check your external system out of band (or skip if the step is Replay::Prechecked).
        let verdict = Verification::NotApplied; // or Verification::Applied
        opts = opts.verified(step.step_id().clone(), verdict);
    }

    resume(prior, plan, &opts).await
}
```

- `Verification::Applied` marks the step `CompletedEarlier` and unlocks its dependents without re-running it.
- `Verification::NotApplied` tells `resume` to run the step again (for `Replay::Prechecked` steps, `precheck` still runs first).
- `resume` preserves the original `RunId` so every step keeps the same `ctx.idempotency_key()`.
- `resume` fails up front with `ResumeError::FingerprintMismatch` if the plan's step IDs or dependency edges changed since the prior run.

## 5. Polling and blocking steps

- **Waiting on eventual consistency:** wrap a readiness check in `poll_step(PollSchedule::default(), |ctx| async { ... })` returning `Readiness::Ready` or `Readiness::NotYet(observed)`. Give poll steps a `.deadline(...)` or shared `.deadline_group("verify")` (configured with `ExecOptions::group_deadline("verify", Duration::from_secs(360))`). The whole poll is one attempt and never consumes retry budget.
- **Shelling out to CLIs (`cargo`, `npm`, `twine`):** wrap synchronous work in `step_blocking(|ctx| { ... })` so it runs on Tokio's blocking pool. Poll `ctx.cancellation().is_cancelled()` and terminate child processes on cancellation; for non-idempotent blocking steps, michi guards the process against starting a second overlapping closure for the same `run_id:step_id`.

For the full state machine, circuit breaker rules, and scheduler details, see [08-pipeline-execution.md](../spec/08-pipeline-execution.md).
