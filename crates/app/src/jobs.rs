use std::{
    any::Any,
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub type JobId = u64;

/// Called from job threads, so it must be cheap and must not block.
pub type Notify = Arc<dyn Fn(JobEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub struct JobEvent {
    pub id: JobId,
    pub update: JobUpdate,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobUpdate {
    /// Fraction done, 0.0 to 1.0.
    Progress(f32),
    /// The job ran to the end.
    Finished,
    /// The job stopped because it was asked to.
    Cancelled,
    /// The job returned an error or panicked.
    Failed(String),
}

impl JobUpdate {
    /// `Finished`, `Cancelled` and `Failed` are the last event a job sends.
    pub fn is_terminal(&self) -> bool {
        !matches!(self, JobUpdate::Progress(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobError {
    Cancelled,
    Failed(String),
}

pub type JobResult = Result<(), JobError>;

/// A unit of background work.
pub trait Job: Send + 'static {
    fn name(&self) -> String;

    /// Runs on a worker thread. Call `ctx.progress(..)` as work advances and
    /// check `ctx.is_cancelled()` often, returning `Err(JobError::Cancelled)`
    /// when it is set.
    fn run(&mut self, ctx: &JobContext) -> JobResult;
}

/// What a running job gets to talk to the outside world.
pub struct JobContext {
    id: JobId,
    notify: Notify,
    cancel: Arc<AtomicBool>,
}

impl JobContext {
    pub fn id(&self) -> JobId {
        self.id
    }

    pub fn progress(&self, fraction: f32) {
        (self.notify)(JobEvent {
            id: self.id,
            update: JobUpdate::Progress(fraction.clamp(0.0, 1.0)),
        });
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

struct Running {
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Owns the worker threads. Ids come from the caller, so the app state can
/// be the single source of truth for them.
pub struct JobManager {
    notify: Notify,
    running: HashMap<JobId, Running>,
}

impl JobManager {
    pub fn new(notify: Notify) -> Self {
        Self {
            notify,
            running: HashMap::new(),
        }
    }

    /// Starts `job` on a new thread. If the thread cannot be created the job
    /// is reported as `Failed` right away, so callers never wait forever.
    pub fn spawn(&mut self, id: JobId, mut job: Box<dyn Job>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let ctx = JobContext {
            id,
            notify: self.notify.clone(),
            cancel: cancel.clone(),
        };

        let spawned = thread::Builder::new()
            .name(format!("job-{id}"))
            .spawn(move || {
                log::info!("job {id} started: {}", job.name());
                let update = match catch_unwind(AssertUnwindSafe(|| job.run(&ctx))) {
                    Ok(Ok(())) => JobUpdate::Finished,
                    Ok(Err(JobError::Cancelled)) => JobUpdate::Cancelled,
                    Ok(Err(JobError::Failed(message))) => JobUpdate::Failed(message),
                    Err(payload) => JobUpdate::Failed(panic_message(payload.as_ref())),
                };
                log::info!("job {id} ended: {update:?}");
                (ctx.notify)(JobEvent { id, update });
            });

        match spawned {
            Ok(handle) => {
                self.running.insert(id, Running { cancel, handle });
            }
            Err(err) => {
                log::error!("could not start thread for job {id}: {err}");
                (self.notify)(JobEvent {
                    id,
                    update: JobUpdate::Failed(format!("could not start thread: {err}")),
                });
            }
        }
    }

    /// Asks a job to stop. The job ends with a `Cancelled` event once it
    /// notices, which may take a moment.
    pub fn cancel(&self, id: JobId) {
        if let Some(running) = self.running.get(&id) {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Call after a job's terminal event arrives. Joins the finished thread.
    pub fn forget(&mut self, id: JobId) {
        if let Some(running) = self.running.remove(&id) {
            if running.handle.join().is_err() {
                log::warn!("job {id} thread ended abnormally");
            }
        }
    }

    /// Cancels everything and waits for the threads. Call on shutdown.
    pub fn shutdown(&mut self) {
        for running in self.running.values() {
            running.cancel.store(true, Ordering::Relaxed);
        }
        for (id, running) in self.running.drain() {
            if running.handle.join().is_err() {
                log::warn!("job {id} thread ended abnormally");
            }
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload");
    format!("panicked: {message}")
}

/// Counts up on a timer. Stands in for real work until reconstruction exists.
pub struct DemoJob {
    pub steps: u32,
    pub step_time: Duration,
}

impl Job for DemoJob {
    fn name(&self) -> String {
        "Demo job".into()
    }

    fn run(&mut self, ctx: &JobContext) -> JobResult {
        for step in 1..=self.steps {
            if ctx.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            thread::sleep(self.step_time);
            ctx.progress(step as f32 / self.steps as f32);
        }
        Ok(())
    }
}

/// The kinds of job the app can start. Plain data, so commands and effects
/// can carry it. The shell turns it into a real `Job` with `build`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Demo,
}

impl JobKind {
    pub fn name(self) -> &'static str {
        match self {
            JobKind::Demo => "Demo job",
        }
    }

    pub fn build(self) -> Box<dyn Job> {
        match self {
            JobKind::Demo => Box::new(DemoJob {
                steps: 100,
                step_time: Duration::from_millis(50),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver};

    fn manager() -> (JobManager, Receiver<JobEvent>) {
        let (tx, rx) = mpsc::channel();
        let notify: Notify = Arc::new(move |event| {
            tx.send(event).ok();
        });
        (JobManager::new(notify), rx)
    }

    /// Collects updates for `id` up to and including the terminal one.
    fn collect(rx: &Receiver<JobEvent>, id: JobId) -> Vec<JobUpdate> {
        let mut updates = Vec::new();
        loop {
            let event = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("job did not finish in time");
            if event.id != id {
                continue;
            }
            let done = event.update.is_terminal();
            updates.push(event.update);
            if done {
                return updates;
            }
        }
    }

    fn demo(steps: u32, ms: u64) -> Box<DemoJob> {
        Box::new(DemoJob {
            steps,
            step_time: Duration::from_millis(ms),
        })
    }

    struct Failing;
    impl Job for Failing {
        fn name(&self) -> String {
            "failing".into()
        }
        fn run(&mut self, _: &JobContext) -> JobResult {
            Err(JobError::Failed("disk full".into()))
        }
    }

    struct Panicking;
    impl Job for Panicking {
        fn name(&self) -> String {
            "panicking".into()
        }
        fn run(&mut self, _: &JobContext) -> JobResult {
            panic!("boom");
        }
    }

    #[test]
    fn demo_job_reports_rising_progress_then_finishes() {
        let (mut jobs, rx) = manager();
        jobs.spawn(1, demo(5, 1));
        let updates = collect(&rx, 1);
        jobs.forget(1);

        assert_eq!(updates.last(), Some(&JobUpdate::Finished));
        let fractions: Vec<f32> = updates
            .iter()
            .filter_map(|u| match u {
                JobUpdate::Progress(f) => Some(*f),
                _ => None,
            })
            .collect();
        assert_eq!(fractions.len(), 5);
        assert!(fractions.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(fractions.last(), Some(&1.0));
    }

    #[test]
    fn cancel_stops_a_long_job() {
        let (mut jobs, rx) = manager();
        jobs.spawn(7, demo(10_000, 5));
        // Wait for the first sign of life, then ask it to stop.
        loop {
            let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if matches!(event.update, JobUpdate::Progress(_)) {
                break;
            }
        }
        jobs.cancel(7);
        let updates = collect(&rx, 7);
        jobs.forget(7);

        assert_eq!(updates.last(), Some(&JobUpdate::Cancelled));
    }

    #[test]
    fn error_becomes_failed_with_the_message() {
        let (mut jobs, rx) = manager();
        jobs.spawn(2, Box::new(Failing));
        let updates = collect(&rx, 2);
        jobs.forget(2);

        assert_eq!(updates, vec![JobUpdate::Failed("disk full".into())]);
    }

    #[test]
    fn panic_becomes_failed_instead_of_hanging() {
        let (mut jobs, rx) = manager();
        jobs.spawn(3, Box::new(Panicking));
        let updates = collect(&rx, 3);
        jobs.forget(3);

        assert_eq!(updates, vec![JobUpdate::Failed("panicked: boom".into())]);
    }

    #[test]
    fn shutdown_cancels_and_joins_everything() {
        let (mut jobs, _rx) = manager();
        jobs.spawn(4, demo(10_000, 5));
        jobs.spawn(5, demo(10_000, 5));
        jobs.shutdown();

        assert!(jobs.running.is_empty());
    }
}