//! What happens to a step while its start marker is being saved.
//!
//! The save runs on a blocking thread at the top of the step's own task, so the run can change under it: another step
//! can fail (fail-fast), the caller can cancel, a deadline group's window can end. In every case the step must end the
//! way it would have if the change had landed just before its dispatch, and `Step::run` must not be called.
//!
//! All tests run on Tokio's paused clock and gate `record_start` with explicit channels, so none depends on wall time.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use michi_pipeline::{
    execute, step_fn, CancellationToken, DurableObserver, ExecOptions, ExecStep, ExecutionError, FailurePolicy, Mode,
    NotRunReason, Plan, RunId, RunRecord, SkipReason, StepId, StepObserver, StepRecord, StepStatus,
};
use tokio::sync::oneshot;

const SAVE_ADVANCE: Duration = Duration::from_millis(200);

fn id(s: &str) -> StepId {
    StepId::try_new(s).expect("valid id")
}

/// Saves instantly, except for `gated`, whose `record_start` signals `entered` and waits on `release`.
struct GatedStore {
    gated: &'static str,
    entered: Mutex<Option<oneshot::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

impl GatedStore {
    fn new(gated: &'static str) -> (Arc<Self>, oneshot::Receiver<()>, mpsc::SyncSender<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let store =
            Arc::new(Self { gated, entered: Mutex::new(Some(entered_tx)), release: Mutex::new(Some(release_rx)) });
        (store, entered_rx, release_tx)
    }
}

impl StepObserver for GatedStore {
    fn on_step_finished(&self, _: &RunId, _: &StepRecord) {}
}

impl DurableObserver for GatedStore {
    fn record_start(&self, _: &RunId, step_id: &StepId) -> Result<(), String> {
        if step_id.as_str() == self.gated {
            if let Some(tx) = self.entered.lock().expect("lock").take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.release.lock().expect("lock").take() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
        Ok(())
    }
}

/// A step that notes in `ran` that it was invoked.
fn probe(name: &str, ran: &Arc<AtomicBool>) -> ExecStep {
    let ran = Arc::clone(ran);
    ExecStep::new(
        id(name),
        "step",
        step_fn(move |_| {
            ran.store(true, Ordering::SeqCst);
            async { Ok(()) }
        }),
    )
}

fn options(store: Arc<GatedStore>) -> ExecOptions {
    ExecOptions::new()
        .mode(Mode::Parallel { max_concurrency: NonZeroUsize::new(4).expect("nonzero") })
        .durable_starts(store)
}

fn step<'a>(record: &'a RunRecord, name: &str) -> &'a StepRecord {
    record.steps().iter().find(|s| s.step_id().as_str() == name).expect("step in record")
}

fn status(record: &RunRecord, name: &str) -> StepStatus {
    step(record, name).status()
}

#[tokio::test(start_paused = true)]
async fn fail_fast_during_the_save_skips_the_step_without_running_it() {
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let entered = Arc::new(tokio::sync::Mutex::new(Some(entered)));
    let bad = ExecStep::new(
        id("bad"),
        "step",
        step_fn(move |_| {
            let entered = Arc::clone(&entered);
            async move {
                // Wait until `victim` is inside `record_start`, then fail to trigger FailFast.
                if let Some(rx) = entered.lock().await.take() {
                    let _ = rx.await;
                }
                Err(ExecutionError::refused("no"))
            }
        }),
    );
    let watcher = ExecStep::new(
        id("watcher"),
        "step",
        step_fn(move |ctx| {
            let release = release.clone();
            async move {
                // Unblock `victim`'s save only once FailFast has actually cancelled the run token.
                ctx.cancellation().cancelled().await;
                let _ = release.send(());
                Err(ExecutionError::Cancelled)
            }
        }),
    );
    let plan = Plan::new(vec![bad, watcher, probe("victim", &ran)]).expect("plan");
    let opts = options(store).failure_policy(FailurePolicy::FailFast);
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;

    assert_eq!(status(&record, "bad"), StepStatus::Failed);
    assert_eq!(status(&record, "victim"), StepStatus::Skipped(SkipReason::Cancelled));
    assert!(!ran.load(Ordering::SeqCst), "a step whose run was cancelled during its save was still invoked");
}

#[tokio::test(start_paused = true)]
async fn an_outside_cancel_during_the_save_skips_the_step_without_running_it() {
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran)]).expect("plan");
    let token = CancellationToken::new();
    let opts = options(store).cancellation(token.clone());
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        token.cancel();
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;
    driver.await.expect("driver");

    assert_eq!(status(&record, "victim"), StepStatus::Skipped(SkipReason::Cancelled));
    assert!(!ran.load(Ordering::SeqCst), "a step whose run was cancelled during its save was still invoked");
}

#[tokio::test(start_paused = true)]
async fn a_group_window_that_ends_during_the_save_fails_the_step_without_running_it() {
    // The window opens at dispatch, so advancing virtual time by 200 ms during the save outlasts a 100 ms window.
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran).deadline_group("g")]).expect("plan");
    let opts = options(store).group_deadline("g", Duration::from_millis(100));
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(SAVE_ADVANCE).await;
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;
    driver.await.expect("driver");

    assert_eq!(status(&record, "victim"), StepStatus::NotRun(NotRunReason::DeadlinePassed));
    let victim = step(&record, "victim");
    assert!(matches!(victim.error(), Some(ExecutionError::DeadlinePassed { .. })), "got {:?}", victim.error());
    assert!(!ran.load(Ordering::SeqCst), "a step whose window ended during its save was still invoked");
}

#[tokio::test(start_paused = true)]
async fn a_group_window_that_outlasts_the_save_still_runs_the_step() {
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran).deadline_group("g")]).expect("plan");
    let opts = options(store).group_deadline("g", Duration::from_secs(30));
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(SAVE_ADVANCE).await;
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;
    driver.await.expect("driver");

    assert_eq!(status(&record, "victim"), StepStatus::Completed);
    assert!(ran.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn a_step_cancelled_during_its_save_has_no_start_time() {
    // The step waited out the save but was never invoked, so the save's duration is not reported as its run time.
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran)]).expect("plan");
    let token = CancellationToken::new();
    let opts = options(store).cancellation(token.clone());
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(Duration::from_millis(50)).await;
        token.cancel();
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;
    driver.await.expect("driver");

    let victim = step(&record, "victim");
    assert_eq!(victim.status(), StepStatus::Skipped(SkipReason::Cancelled));
    assert_eq!(victim.started_at(), None);
    assert_eq!(victim.elapsed(), None);
}

#[tokio::test(start_paused = true)]
async fn a_step_whose_window_ends_during_its_save_has_no_start_time() {
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran).deadline_group("g")]).expect("plan");
    let opts = options(store).group_deadline("g", Duration::from_millis(100));
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(SAVE_ADVANCE).await;
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &opts).await;
    driver.await.expect("driver");

    let victim = step(&record, "victim");
    assert_eq!(victim.status(), StepStatus::NotRun(NotRunReason::DeadlinePassed));
    assert_eq!(victim.started_at(), None);
    assert_eq!(victim.elapsed(), None);
}

#[tokio::test(start_paused = true)]
async fn a_step_that_ran_after_its_save_has_a_start_time() {
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran)]).expect("plan");
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(SAVE_ADVANCE).await;
        let _ = release.send(());
    });
    let record = execute(&plan, RunId::try_new("races").expect("valid id"), &options(store)).await;
    driver.await.expect("driver");

    let victim = step(&record, "victim");
    assert_eq!(victim.status(), StepStatus::Completed);
    assert!(victim.started_at().is_some());
    assert!(victim.elapsed().is_some_and(|e| e >= SAVE_ADVANCE), "the save counts toward the step's duration");
}

#[tokio::test(start_paused = true)]
async fn a_window_ending_during_the_save_reads_the_same_as_one_ending_before_dispatch() {
    let window = Duration::from_millis(100);
    let deadline_text = |s: &StepRecord| match s.error() {
        Some(ExecutionError::DeadlinePassed { message }) => (message.clone(), s.reason().map(str::to_string)),
        other => panic!("expected DeadlinePassed, got {other:?}"),
    };

    // During the save: 200 ms elapses during the save, outlasting the 100 ms window.
    let ran = Arc::new(AtomicBool::new(false));
    let (store, entered, release) = GatedStore::new("victim");
    let plan = Plan::new(vec![probe("victim", &ran).deadline_group("g")]).expect("plan");
    let driver = tokio::spawn(async move {
        let _ = entered.await;
        tokio::time::advance(SAVE_ADVANCE).await;
        let _ = release.send(());
    });
    let during =
        execute(&plan, RunId::try_new("races").expect("valid id"), &options(store).group_deadline("g", window)).await;
    driver.await.expect("driver");

    // Before dispatch: `early` opens the window, and `victim` becomes ready only after `slow` outlasts it.
    let (early, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (plain_store, _, _) = GatedStore::new("none");
    let slow = ExecStep::new(
        id("slow"),
        "step",
        step_fn(|_| async {
            tokio::time::sleep(SAVE_ADVANCE).await;
            Ok(())
        }),
    );
    let plan = Plan::new(vec![
        probe("early", &early).deadline_group("g"),
        slow,
        probe("victim", &late).deadline_group("g").depends_on(id("slow")),
    ])
    .expect("plan");
    let before =
        execute(&plan, RunId::try_new("races").expect("valid id"), &options(plain_store).group_deadline("g", window))
            .await;
    assert!(!late.load(Ordering::SeqCst), "a step whose window ended before dispatch was still invoked");

    assert_eq!(deadline_text(step(&during, "victim")), deadline_text(step(&before, "victim")));
}
