//! `step_blocking`: closures on Tokio's blocking pool. These tests use the real clock and a multi-threaded runtime,
//! because a paused clock does not advance while a blocking task runs. Closures block on channels the test controls,
//! so no test depends on a race.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use michi_pipeline::{
    execute, resume, step_blocking, BlockingStep, CancellationToken, ExecOptions, ExecStep, ExecutionError, Precheck,
    Replay, ResumeOptions, RunOutcome, SkipReason, Step, StepContext, StepStatus, UnknownCause, Verification,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Counts closures running at once and the high-water mark.
#[derive(Clone, Default)]
struct Concurrency {
    now: Arc<AtomicUsize>,
    max: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
}

impl Concurrency {
    fn enter(&self) -> usize {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.max.fetch_max(now, Ordering::SeqCst);
        n
    }
    fn exit(&self) {
        self.now.fetch_sub(1, Ordering::SeqCst);
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

/// A gate the first closure call blocks on until the test opens it, plus a signal when that call ends.
struct Gate {
    open: Mutex<Option<mpsc::Receiver<()>>>,
    done: mpsc::SyncSender<()>,
}

fn gate() -> (Arc<Gate>, mpsc::SyncSender<()>, mpsc::Receiver<()>) {
    let (open_tx, open_rx) = mpsc::sync_channel(1);
    let (done_tx, done_rx) = mpsc::sync_channel(4);
    (Arc::new(Gate { open: Mutex::new(Some(open_rx)), done: done_tx }), open_tx, done_rx)
}

/// Resumes until the in-flight marker drops after a blocking closure returns, with a bounded iteration cap so the
/// test neither depends on a fixed sleep nor loops forever if a guard were leaked.
async fn resume_until_in_flight_released(
    prior: &michi_pipeline::RunRecord,
    plan: &michi_pipeline::Plan,
    opts: &ResumeOptions,
    step_id: &str,
) -> michi_pipeline::RunRecord {
    let mut record = prior.clone();
    for _ in 0..500 {
        record = resume(&record, plan, opts).await.unwrap();
        if status(&record, step_id) == StepStatus::Completed {
            return record;
        }
        tokio::task::yield_now().await;
        tokio::time::sleep(ms(1)).await;
    }
    record
}

/// A blocking step whose first call waits at the gate; later calls return at once.
fn gated(
    gate: &Arc<Gate>,
    counter: &Concurrency,
) -> BlockingStep<impl Fn(StepContext) -> Result<(), ExecutionError> + Send + Sync> {
    let gate = Arc::clone(gate);
    let counter = counter.clone();
    step_blocking(move |_ctx| {
        let n = counter.enter();
        if n == 0 {
            let rx = gate.open.lock().unwrap().take().unwrap();
            rx.recv().unwrap();
            gate.done.send(()).unwrap();
        }
        counter.exit();
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_closure_runs_on_a_blocking_thread_and_its_result_is_the_attempt_result() {
    let main_thread = std::thread::current().id();
    let seen = Arc::new(Mutex::new(None));
    let p = plan(vec![
        ExecStep::new(sid("ok"), "Ok", {
            let seen = Arc::clone(&seen);
            step_blocking(move |ctx| {
                *seen.lock().unwrap() = Some((std::thread::current().id(), ctx.idempotency_key().as_str().to_string()));
                Ok(())
            })
        }),
        ExecStep::new(sid("bad"), "Bad", step_blocking(|_ctx| Err(ExecutionError::refused("bad manifest")))),
    ]);
    let record = execute(&p, rid("r"), &ExecOptions::new()).await;
    assert_eq!(status(&record, "ok"), StepStatus::Completed);
    assert_eq!(status(&record, "bad"), StepStatus::Failed);
    assert_eq!(record.step(&sid("bad")).unwrap().error(), Some(&ExecutionError::refused("bad manifest")));
    let (thread, key) = seen.lock().unwrap().clone().unwrap();
    assert_ne!(thread, main_thread);
    assert_eq!(key, "r:ok");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panic_in_the_closure_ends_the_step_panicked() {
    let p = plan(vec![ExecStep::new(sid("s"), "S", step_blocking(|_ctx| panic!("cargo exploded")))]);
    let record = execute(&p, rid("r"), &ExecOptions::new()).await;
    assert_eq!(status(&record, "s"), StepStatus::Panicked);
    assert!(record.step(&sid("s")).unwrap().reason().unwrap().contains("cargo exploded"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_timed_out_non_idempotent_closure_is_never_run_twice_at_once() {
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let p = plan(vec![ExecStep::new(sid("publish"), "Publish", gated(&gate, &counter))]);
    let opts = ExecOptions::new().attempt_timeout(ms(50));

    // The attempt times out while the closure is still blocked: the effect is unknown.
    let record = execute(&p, rid("r"), &opts).await;
    assert_eq!(status(&record, "publish"), StepStatus::OutcomeUnknown(UnknownCause::Timeout));
    assert_eq!(counter.calls(), 1);

    // The caller (wrongly) verifies it as not applied while the closure still runs. The new attempt does not start a
    // second closure; it ends unknown again and says why.
    let resume_opts = ResumeOptions::new(opts.clone()).verified(sid("publish"), Verification::NotApplied);
    let again = resume(&record, &p, &resume_opts).await.unwrap();
    assert_eq!(status(&again, "publish"), StepStatus::OutcomeUnknown(UnknownCause::StepFailed));
    let reason = again.step(&sid("publish")).unwrap().reason().unwrap();
    assert!(reason.contains("still running"), "{reason}");
    assert_eq!(counter.calls(), 1, "no second closure started");

    // Once the first closure has finished, a verified resume runs the step.
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).unwrap();
    let last = resume_until_in_flight_released(&again, &p, &resume_opts, "publish").await;
    assert_eq!(status(&last, "publish"), StepStatus::Completed);
    assert_eq!(counter.calls(), 2);
    assert_eq!(counter.max.load(Ordering::SeqCst), 1, "never two closures at once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idempotent_closure_may_be_retried_while_the_timed_out_one_still_runs() {
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let p =
        plan(vec![ExecStep::new(sid("upload"), "Upload", gated(&gate, &counter).idempotent()).retry(retries(1, 0))]);
    let opts = ExecOptions::new().attempt_timeout(ms(50));
    let record = execute(&p, rid("r"), &opts).await;
    assert_eq!(status(&record, "upload"), StepStatus::Completed, "the retry ran and succeeded");
    assert_eq!(counter.calls(), 2);
    assert_eq!(counter.max.load(Ordering::SeqCst), 2, "the first closure was still running during the retry");
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_closure_sees_run_cancellation_and_can_stop() {
    let p = plan(vec![ExecStep::new(
        sid("s"),
        "S",
        step_blocking(|ctx| {
            while !ctx.cancellation().is_cancelled() {
                std::thread::sleep(ms(1));
            }
            Err(ExecutionError::Cancelled)
        }),
    )]);
    let token = CancellationToken::new();
    let opts = ExecOptions::new().cancellation(token.clone());
    let canceller = tokio::spawn(async move {
        tokio::time::sleep(ms(20)).await;
        token.cancel();
    });
    let record = execute(&p, rid("r"), &opts).await;
    canceller.await.unwrap();
    assert_eq!(status(&record, "s"), StepStatus::Skipped(SkipReason::Cancelled));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_timeout_fires_the_closures_token_so_it_can_stop_its_child() {
    let (saw_tx, saw_rx) = mpsc::sync_channel(1);
    let p = plan(vec![ExecStep::new(
        sid("s"),
        "S",
        step_blocking(move |ctx| {
            while !ctx.cancellation().is_cancelled() {
                std::thread::sleep(ms(1));
            }
            saw_tx.send(()).unwrap();
            Err(ExecutionError::failed("killed the child"))
        }),
    )]);
    let record = execute(&p, rid("r"), &ExecOptions::new().attempt_timeout(ms(30))).await;
    assert_eq!(status(&record, "s"), StepStatus::OutcomeUnknown(UnknownCause::Timeout));
    saw_rx.recv_timeout(Duration::from_secs(5)).expect("the closure saw its token fire after the timeout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_run_does_not_stop_a_running_closure() {
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let p = Arc::new(plan(vec![ExecStep::new(sid("s"), "S", gated(&gate, &counter))]));
    let run = tokio::spawn({
        let p = Arc::clone(&p);
        async move { execute(&p, rid("r"), &ExecOptions::new()).await }
    });
    while counter.calls() == 0 {
        tokio::time::sleep(ms(1)).await;
    }
    run.abort();
    assert!(run.await.unwrap_err().is_cancelled());
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).expect("the closure ran to completion after its run was dropped");
}

#[test]
fn replay_defaults_to_not_idempotent() {
    let step = step_blocking(|_ctx| Ok(()));
    assert_eq!(step.replay(), Replay::NotIdempotent);
    assert_eq!(step.idempotent().replay(), Replay::Idempotent);
}

#[test]
fn prechecked_and_idempotent_replace_each_other() {
    let step = step_blocking(|_ctx| Ok(())).prechecked(|_ctx| Ok(Precheck::Applied));
    assert_eq!(step.replay(), Replay::Prechecked);
    assert_eq!(step.idempotent().replay(), Replay::Idempotent);
    let step = step_blocking(|_ctx| Ok(())).idempotent().prechecked(|_ctx| Ok(Precheck::Applied));
    assert_eq!(step.replay(), Replay::Prechecked);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prechecked_blocking_step_runs_its_precheck_on_a_blocking_thread_first() {
    let main_thread = std::thread::current().id();
    let runs = Arc::new(AtomicUsize::new(0));
    let precheck_thread = Arc::new(Mutex::new(None));
    let step = |answer: Precheck| {
        let runs = Arc::clone(&runs);
        let precheck_thread = Arc::clone(&precheck_thread);
        step_blocking(move |_ctx| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .prechecked(move |_ctx| {
            *precheck_thread.lock().unwrap() = Some(std::thread::current().id());
            Ok(answer)
        })
    };
    let p = plan(vec![
        ExecStep::new(sid("done"), "Done", step(Precheck::Applied)),
        ExecStep::new(sid("todo"), "Todo", step(Precheck::NotApplied)),
    ]);
    let record = execute(&p, rid("r"), &ExecOptions::new()).await;
    assert_eq!(status(&record, "done"), StepStatus::CompletedEarlier, "an applied effect is not run again");
    assert_eq!(status(&record, "todo"), StepStatus::Completed);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "only the not-applied step ran");
    assert_ne!(precheck_thread.lock().unwrap().unwrap(), main_thread);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prechecked_blocking_step_keeps_the_in_flight_guard() {
    // A prechecked step retries an unknown outcome, and its precheck says "not applied" while the timed-out closure
    // is still running: the guard must still keep a second closure from starting.
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let step = gated(&gate, &counter).prechecked(|_ctx| Ok(Precheck::NotApplied));
    let p = plan(vec![ExecStep::new(sid("publish"), "Publish", step).retry(retries(2, 0))]);
    let record = execute(&p, rid("r"), &ExecOptions::new().attempt_timeout(ms(50))).await;
    assert!(!status(&record, "publish").is_success(), "{:?}", status(&record, "publish"));
    assert_eq!(counter.calls(), 1, "no second closure started while the first still ran");
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn independent_steps_sharing_one_blocking_runner_do_not_block_each_other() {
    let runner: Arc<dyn Step> = Arc::new(step_blocking(|_ctx| {
        std::thread::sleep(ms(20));
        Ok(())
    }));
    let p = plan(vec![
        ExecStep::from_arc(sid("a"), "A", Arc::clone(&runner)),
        ExecStep::from_arc(sid("b"), "B", Arc::clone(&runner)),
    ]);
    let opts = ExecOptions::new()
        .mode(michi_pipeline::Mode::Parallel { max_concurrency: std::num::NonZeroUsize::new(2).unwrap() });
    let record = execute(&p, rid("r"), &opts).await;
    assert_eq!(record.outcome(), RunOutcome::Succeeded, "the in-flight guard is per step, not per runner");
}

/// The plan a caller rebuilds from a factory on every start: a fresh `BlockingStep` each time.
fn publish_plan(gate: &Arc<Gate>, counter: &Concurrency) -> michi_pipeline::Plan {
    plan(vec![ExecStep::new(sid("publish"), "Publish", gated(gate, counter))])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_duplicate_guard_survives_a_plan_rebuilt_from_a_factory() {
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let opts = ExecOptions::new().attempt_timeout(ms(50));

    let first_plan = publish_plan(&gate, &counter);
    let record = execute(&first_plan, rid("rebuilt"), &opts).await;
    assert_eq!(status(&record, "publish"), StepStatus::OutcomeUnknown(UnknownCause::Timeout));
    assert_eq!(counter.calls(), 1);

    // A new plan value, as a resume builds from a factory: its steps are new `BlockingStep`s, yet the first closure is
    // still running on its thread.
    let second_plan = publish_plan(&gate, &counter);
    let resume_opts = ResumeOptions::new(opts.clone()).verified(sid("publish"), Verification::NotApplied);
    let again = resume(&record, &second_plan, &resume_opts).await.unwrap();
    assert_eq!(counter.calls(), 1, "no second closure started while the first one runs");
    assert_eq!(counter.max.load(Ordering::SeqCst), 1);
    assert_eq!(status(&again, "publish"), StepStatus::OutcomeUnknown(UnknownCause::StepFailed));
    let reason = again.step(&sid("publish")).unwrap().reason().unwrap();
    assert!(reason.contains("still running"), "{reason}");

    // Once the first closure has returned, the key is free again.
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).unwrap();
    let last = resume_until_in_flight_released(&again, &second_plan, &resume_opts, "publish").await;
    assert_eq!(status(&last, "publish"), StepStatus::Completed);
    assert_eq!(counter.max.load(Ordering::SeqCst), 1, "never two closures of the same run and step at once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn panicked_non_idempotent_blocking_step_frees_in_flight_guard_for_resume() {
    let calls = Arc::new(AtomicUsize::new(0));
    let p = plan(vec![ExecStep::new(sid("publish"), "Publish", {
        let calls = Arc::clone(&calls);
        step_blocking(move |_ctx| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("boom during upload");
            }
            Ok(())
        })
    })]);
    let first = execute(&p, rid("panic-resume"), &ExecOptions::new()).await;
    assert_eq!(status(&first, "publish"), StepStatus::Panicked);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // `InFlight` dropped during unwind, so a verified resume can start the next attempt immediately.
    let opts = ResumeOptions::default().verified(sid("publish"), Verification::NotApplied);
    let second = resume(&first, &p, &opts).await.unwrap();
    assert_eq!(status(&second, "publish"), StepStatus::Completed);
    assert_eq!(second.outcome(), RunOutcome::Succeeded);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uncooperative_blocking_step_cancelled_past_grace_ends_unknown_and_guards_overlap() {
    let counter = Concurrency::default();
    let (gate, open, done) = gate();
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let entered_tx = Mutex::new(Some(entered_tx));
    let p = plan(vec![ExecStep::new(sid("publish"), "Publish", {
        let gate = Arc::clone(&gate);
        let counter = counter.clone();
        step_blocking(move |_ctx| {
            let n = counter.enter();
            if n == 0 {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                let rx = gate.open.lock().unwrap().take().unwrap();
                rx.recv().unwrap();
                gate.done.send(()).unwrap();
            }
            counter.exit();
            Ok(())
        })
    })]);
    let token = CancellationToken::new();
    let opts = ExecOptions::new().cancellation(token.clone()).cancel_grace(ms(30));
    let canceller = tokio::spawn(async move {
        tokio::task::spawn_blocking(move || entered_rx.recv_timeout(Duration::from_secs(5)).unwrap()).await.unwrap();
        token.cancel();
    });
    let first = execute(&p, rid("cancel-grace"), &opts).await;
    canceller.await.unwrap();
    assert_eq!(status(&first, "publish"), StepStatus::OutcomeUnknown(UnknownCause::Cancelled));
    assert_eq!(counter.calls(), 1);

    // While the uncooperative closure is still blocked, resume refuses to start a second copy.
    let resume_opts = ResumeOptions::new(ExecOptions::new()).verified(sid("publish"), Verification::NotApplied);
    let blocked = resume(&first, &p, &resume_opts).await.unwrap();
    assert_eq!(status(&blocked, "publish"), StepStatus::OutcomeUnknown(UnknownCause::StepFailed));
    assert_eq!(counter.calls(), 1);

    // Once released, wait deterministically (bounded retries) until `InFlight` drops and resume succeeds.
    open.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(5)).unwrap();
    let last = resume_until_in_flight_released(&blocked, &p, &resume_opts, "publish").await;
    assert_eq!(status(&last, "publish"), StepStatus::Completed);
    assert_eq!(counter.max.load(Ordering::SeqCst), 1);
}
