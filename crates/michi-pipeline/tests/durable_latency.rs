//! A slow `record_start` must not serialise the starts of steps that run side by side.
//!
//! `DurableObserver::record_start` persists a marker, so in real use it is file or database I/O. Each step still waits
//! for its own marker before it runs, and parallel steps must enter `record_start` concurrently rather than one after
//! another. This test synchronises all `STEPS` starts through a bounded rendezvous barrier instead of relying on wall
//! time.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use michi_pipeline::{
    execute, step_fn, DurableObserver, ExecOptions, ExecStep, Mode, NotRunReason, Plan, RunId, RunOutcome, StepId,
    StepObserver, StepRecord, StepStatus,
};

const STEPS: usize = 8;
/// Deadlock guard: if starts were ever serialized, the rendezvous times out cleanly instead of hanging the runner.
const RENDEZVOUS_TIMEOUT: Duration = Duration::from_secs(5);

fn id(s: &str) -> StepId {
    StepId::try_new(s).expect("valid id")
}

fn run_id() -> RunId {
    RunId::try_new("latency").expect("valid id")
}

/// Waits until `target` threads arrive at once (proving concurrency) or times out with `false`.
struct Rendezvous {
    target: usize,
    arrived: Mutex<usize>,
    ready: Condvar,
}

impl Rendezvous {
    fn new(target: usize) -> Self {
        Self { target, arrived: Mutex::new(0), ready: Condvar::new() }
    }

    fn wait(&self) -> bool {
        let mut count = self.arrived.lock().expect("lock");
        *count += 1;
        if *count >= self.target {
            self.ready.notify_all();
            return true;
        }
        let (guard, _) = self.ready.wait_timeout_while(count, RENDEZVOUS_TIMEOUT, |c| *c < self.target).expect("lock");
        *guard >= self.target
    }
}

/// Synchronises parallel `record_start` calls at an optional rendezvous barrier and notes saved markers.
#[derive(Default)]
struct Store {
    saved: Mutex<Vec<String>>,
    fail: Option<&'static str>,
    rendezvous: Option<Rendezvous>,
    all_concurrent: AtomicBool,
}

impl StepObserver for Store {
    fn on_step_finished(&self, _: &RunId, _: &StepRecord) {}
}

impl DurableObserver for Store {
    fn record_start(&self, _: &RunId, step_id: &StepId) -> Result<(), String> {
        if let Some(rendezvous) = &self.rendezvous {
            if !rendezvous.wait() {
                return Err("timed out waiting for parallel record_start calls to overlap".to_string());
            }
            self.all_concurrent.store(true, Ordering::SeqCst);
        }
        if self.fail == Some(step_id.as_str()) {
            return Err("disk full".to_string());
        }
        self.saved.lock().expect("lock").push(step_id.to_string());
        Ok(())
    }
}

fn parallel_options(store: Arc<Store>) -> ExecOptions {
    ExecOptions::new()
        .mode(Mode::Parallel { max_concurrency: NonZeroUsize::new(STEPS).expect("nonzero") })
        .durable_starts(store)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_time().build().expect("runtime")
}

#[test]
fn parallel_starts_run_concurrently_not_one_per_step() {
    let store = Arc::new(Store { rendezvous: Some(Rendezvous::new(STEPS)), ..Store::default() });
    let ran_unsaved = Arc::new(AtomicBool::new(false));
    let steps: Vec<ExecStep> = (0..STEPS)
        .map(|i| {
            let (store, ran_unsaved) = (Arc::clone(&store), Arc::clone(&ran_unsaved));
            let name = format!("s{i}");
            let own = name.clone();
            ExecStep::new(
                id(&name),
                "step",
                step_fn(move |_| {
                    // The documented guarantee: this step's marker is saved before its effect runs.
                    if !store.saved.lock().expect("lock").contains(&own) {
                        ran_unsaved.store(true, Ordering::SeqCst);
                    }
                    async { Ok(()) }
                }),
            )
        })
        .collect();
    let plan = Plan::new(steps).expect("plan");
    let record = runtime().block_on(execute(&plan, run_id(), &parallel_options(Arc::clone(&store))));

    assert_eq!(record.outcome(), RunOutcome::Succeeded);
    assert!(store.all_concurrent.load(Ordering::SeqCst), "all {STEPS} starts must enter record_start concurrently");
    assert!(!ran_unsaved.load(Ordering::SeqCst), "a step ran before its start was recorded");
    assert_eq!(store.saved.lock().expect("lock").len(), STEPS);
}

#[test]
fn a_failed_save_still_stops_only_its_step() {
    let store = Arc::new(Store { fail: Some("s1"), ..Store::default() });
    let steps: Vec<ExecStep> =
        (0..3).map(|i| ExecStep::new(id(&format!("s{i}")), "step", step_fn(|_| async { Ok(()) }))).collect();
    let plan = Plan::new(steps).expect("plan");
    let record = runtime().block_on(execute(&plan, run_id(), &parallel_options(store)));
    let status = |name: &str| record.steps().iter().find(|s| s.step_id().as_str() == name).map(|s| s.status());
    assert_eq!(status("s1"), Some(StepStatus::NotRun(NotRunReason::StartNotRecorded)));
    assert_eq!(status("s0"), Some(StepStatus::Completed));
    assert_eq!(status("s2"), Some(StepStatus::Completed));
}
