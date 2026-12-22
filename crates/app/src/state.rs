use crate::{
    command::Command,
    jobs::{JobEvent, JobId, JobKind, JobUpdate},
    stage::Stage,
};

#[derive(Debug, Clone, PartialEq)]
pub enum JobStatus {
    /// Fraction done, 0.0 to 1.0
    Running(f32),
    Finished,
    Cancelled,
    Failed(String),
}

/// What the UI knows about a job. The thread itself lives in `JobManager`.
#[derive(Debug, Clone, PartialEq)]
pub struct JobInfo {
    pub id: JobId,
    pub name: String,
    pub status: JobStatus,
}

#[derive(Debug)]
pub struct AppState {
    pub stage: Stage,
    pub jobs: Vec<JobInfo>,
    next_job_id: JobId,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            stage: Stage::default(),
            jobs: Vec::new(),
            next_job_id: 1,
        }
    }
}

/// What the window shell has to do after a command was handled
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing visible changed
    None,
    /// State changed. Update the title and redraw.
    Changed,
    /// Start a thread for this job. The state only describes the job, the
    /// shell builds it, so `Effect` stays plain `Copy` data.
    StartJob { id: JobId, kind: JobKind },
    /// Tell the job to stop
    CancelJob(JobId),
    /// The job sent its last event. Join its thread, then refresh the window.
    JobEnded(JobId),
    /// Shut the app down
    Exit,
}

impl AppState {
    /// The one place commands are handled
    pub fn update(&mut self, command: Command) -> Effect {
        log::debug!("command: {command:?}");
        match command {
            Command::SetStage(stage) => self.go_to(stage),
            Command::NextStage => {
                let target = match self.stage {
                    Stage::Home => Some(Stage::Capture),
                    stage => stage.next(),
                };
                target.map_or(Effect::None, |stage| self.go_to(stage))
            }
            Command::PrevStage => self
                .stage
                .prev()
                .map_or(Effect::None, |stage| self.go_to(stage)),
            Command::StartJob(kind) => {
                let id = self.next_job_id;
                self.next_job_id += 1;
                self.jobs.push(JobInfo {
                    id,
                    name: kind.name().to_string(),
                    status: JobStatus::Running(0.0),
                });
                Effect::StartJob { id, kind }
            }
            Command::CancelJob(id) => match self.job(id) {
                Some(job) if matches!(job.status, JobStatus::Running(_)) => Effect::CancelJob(id),
                _ => Effect::None,
            },
            Command::JobEvent(event) => self.apply_job_event(event),
            Command::Quit => Effect::Exit,
        }
    }

    pub fn job(&self, id: JobId) -> Option<&JobInfo> {
        self.jobs.iter().find(|job| job.id == id)
    }

    /// The most recently started job that is still running
    pub fn latest_running_job(&self) -> Option<&JobInfo> {
        self.jobs
            .iter()
            .rev()
            .find(|job| matches!(job.status, JobStatus::Running(_)))
    }

    /// Window title: the stage, plus progress while a job runs
    pub fn title(&self) -> String {
        let base = self.stage.title();
        match self.latest_running_job() {
            Some(JobInfo {
                     name,
                     status: JobStatus::Running(fraction),
                     ..
                 }) => format!("{base} | {name} {:.0}%", fraction * 100.0),
            _ => base,
        }
    }

    fn apply_job_event(&mut self, event: JobEvent) -> Effect {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == event.id) else {
            log::warn!("event for unknown job {}", event.id);
            return Effect::None;
        };
        // Events from one thread arrive in order, but never let a stray
        // late one reopen a job that already ended.
        if !matches!(job.status, JobStatus::Running(_)) {
            return Effect::None;
        }
        let ended = event.update.is_terminal();
        job.status = match event.update {
            JobUpdate::Progress(fraction) => JobStatus::Running(fraction),
            JobUpdate::Finished => JobStatus::Finished,
            JobUpdate::Cancelled => JobStatus::Cancelled,
            JobUpdate::Failed(message) => JobStatus::Failed(message),
        };
        if ended {
            Effect::JobEnded(event.id)
        } else {
            Effect::Changed
        }
    }

    fn go_to(&mut self, stage: Stage) -> Effect {
        if stage == self.stage {
            return Effect::None;
        }
        log::info!("stage: {} -> {}", self.stage.label(), stage.label());
        self.stage = stage;
        Effect::Changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(stage: Stage) -> AppState {
        AppState {
            stage,
            ..AppState::default()
        }
    }

    fn progress(id: JobId, fraction: f32) -> Command {
        Command::JobEvent(JobEvent {
            id,
            update: JobUpdate::Progress(fraction),
        })
    }

    fn ended(id: JobId, update: JobUpdate) -> Command {
        Command::JobEvent(JobEvent { id, update })
    }

    #[test]
    fn starts_at_home() {
        assert_eq!(AppState::default().stage, Stage::Home);
    }

    #[test]
    fn next_from_home_opens_capture() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::NextStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Capture);
    }

    #[test]
    fn next_walks_to_export_then_stops() {
        let mut state = at(Stage::Render);
        assert_eq!(state.update(Command::NextStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Export);
        assert_eq!(state.update(Command::NextStage), Effect::None);
        assert_eq!(state.stage, Stage::Export);
    }

    #[test]
    fn prev_stops_at_capture() {
        let mut state = at(Stage::Reconstruct);
        assert_eq!(state.update(Command::PrevStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Capture);
        assert_eq!(state.update(Command::PrevStage), Effect::None);
        assert_eq!(state.stage, Stage::Capture);
    }

    #[test]
    fn set_stage_to_current_is_a_no_op() {
        let mut state = at(Stage::Light);
        assert_eq!(state.update(Command::SetStage(Stage::Light)), Effect::None);
        assert_eq!(
            state.update(Command::SetStage(Stage::Home)),
            Effect::Changed
        );
        assert_eq!(state.stage, Stage::Home);
    }

    #[test]
    fn quit_asks_the_shell_to_exit() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::Quit), Effect::Exit);
        assert_eq!(state.stage, Stage::Home);
    }

    #[test]
    fn start_job_hands_out_increasing_ids() {
        let mut state = AppState::default();
        assert_eq!(
            state.update(Command::StartJob(JobKind::Demo)),
            Effect::StartJob {
                id: 1,
                kind: JobKind::Demo
            }
        );
        assert_eq!(
            state.update(Command::StartJob(JobKind::Demo)),
            Effect::StartJob {
                id: 2,
                kind: JobKind::Demo
            }
        );
        assert_eq!(state.jobs.len(), 2);
        assert_eq!(state.job(1).unwrap().status, JobStatus::Running(0.0));
    }

    #[test]
    fn progress_updates_the_job_and_the_title() {
        let mut state = AppState::default();
        state.update(Command::StartJob(JobKind::Demo));
        assert_eq!(state.update(progress(1, 0.42)), Effect::Changed);
        assert_eq!(state.job(1).unwrap().status, JobStatus::Running(0.42));
        assert_eq!(state.title(), "Studio - Home | Demo job 42%");
    }

    #[test]
    fn terminal_events_end_the_job() {
        let mut state = AppState::default();
        state.update(Command::StartJob(JobKind::Demo));
        assert_eq!(
            state.update(ended(1, JobUpdate::Finished)),
            Effect::JobEnded(1)
        );
        assert_eq!(state.job(1).unwrap().status, JobStatus::Finished);
        assert_eq!(state.title(), "Studio - Home");
    }

    #[test]
    fn failure_keeps_the_message() {
        let mut state = AppState::default();
        state.update(Command::StartJob(JobKind::Demo));
        state.update(ended(1, JobUpdate::Failed("disk full".into())));
        assert_eq!(
            state.job(1).unwrap().status,
            JobStatus::Failed("disk full".into())
        );
    }

    #[test]
    fn cancel_only_applies_to_running_jobs() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::CancelJob(9)), Effect::None);
        state.update(Command::StartJob(JobKind::Demo));
        assert_eq!(state.update(Command::CancelJob(1)), Effect::CancelJob(1));
        state.update(ended(1, JobUpdate::Cancelled));
        assert_eq!(state.job(1).unwrap().status, JobStatus::Cancelled);
        assert_eq!(state.update(Command::CancelJob(1)), Effect::None);
    }

    #[test]
    fn late_or_unknown_events_are_ignored() {
        let mut state = AppState::default();
        assert_eq!(state.update(progress(5, 0.5)), Effect::None);
        state.update(Command::StartJob(JobKind::Demo));
        state.update(ended(1, JobUpdate::Finished));
        assert_eq!(state.update(progress(1, 0.9)), Effect::None);
        assert_eq!(state.job(1).unwrap().status, JobStatus::Finished);
    }

    #[test]
    fn latest_running_job_skips_finished_ones() {
        let mut state = AppState::default();
        state.update(Command::StartJob(JobKind::Demo));
        state.update(Command::StartJob(JobKind::Demo));
        state.update(ended(2, JobUpdate::Finished));
        assert_eq!(state.latest_running_job().map(|j| j.id), Some(1));
    }
}