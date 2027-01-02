use std::path::PathBuf;

use crate::{
    command::Command,
    jobs::{JobEvent, JobId, JobKind, JobUpdate},
    project::Project,
    recent,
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

/// The project the user is working on.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenProject {
    pub project: Project,
    /// Where it is saved. `None` until the first save.
    pub path: Option<PathBuf>,
}

#[derive(Debug)]
pub struct AppState {
    pub stage: Stage,
    pub jobs: Vec<JobInfo>,
    next_job_id: JobId,
    pub project: Option<OpenProject>,
    /// Recently opened or saved projects, newest first.
    pub recent: Vec<PathBuf>,
    /// An error for the user to read, shown until dismissed.
    pub notice: Option<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            stage: Stage::default(),
            jobs: Vec::new(),
            next_job_id: 1,
            project: None,
            recent: Vec::new(),
            notice: None,
        }
    }
}

/// What the window shell has to do after a command was handled
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Nothing visible changed
    None,
    /// State changed. Update the title and redraw.
    Changed,
    /// Start a thread for this job. The state only describes the job, the
    /// shell builds it, so `Effect` stays plain data.
    StartJob { id: JobId, kind: JobKind },
    /// Tell the job to stop
    CancelJob(JobId),
    /// The job sent its last event. Join its thread, then refresh the window.
    JobEnded(JobId),
    /// Show a file dialog, then send `Command::OpenProject` with the choice
    PickOpenPath,
    /// Show a file dialog, then send `Command::SaveProjectTo` with the choice
    PickSavePath,
    /// Read this project file, then send `Command::ProjectLoaded`
    LoadProject(PathBuf),
    /// Write the open project to this path, then send `Command::ProjectSaved`
    SaveProject(PathBuf),
    /// The recent list changed: store it, then refresh the window
    RecentChanged,
    /// Shut the app down
    Exit,
}

impl AppState {
    /// A fresh state that remembers these recent projects.
    pub fn with_recent(recent: Vec<PathBuf>) -> Self {
        Self {
            recent,
            ..Self::default()
        }
    }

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
            Command::NewProject => {
                self.project = Some(OpenProject {
                    project: Project::new("Untitled project"),
                    path: None,
                });
                self.notice = None;
                self.go_to_forced(Stage::Capture)
            }
            Command::RequestOpen => Effect::PickOpenPath,
            Command::OpenProject(path) => Effect::LoadProject(path),
            Command::ProjectLoaded { project, path } => {
                recent::push(&mut self.recent, path.clone());
                self.project = Some(OpenProject {
                    project,
                    path: Some(path),
                });
                self.notice = None;
                self.stage = Stage::Capture;
                Effect::RecentChanged
            }
            Command::RequestSave => match &self.project {
                Some(OpenProject {
                         path: Some(path), ..
                     }) => Effect::SaveProject(path.clone()),
                Some(_) => Effect::PickSavePath,
                None => Effect::None,
            },
            Command::RequestSaveAs => match self.project {
                Some(_) => Effect::PickSavePath,
                None => Effect::None,
            },
            Command::SaveProjectTo(path) => match self.project {
                Some(_) => Effect::SaveProject(path),
                None => Effect::None,
            },
            Command::ProjectSaved(path) => {
                if let Some(open) = &mut self.project {
                    open.path = Some(path.clone());
                }
                recent::push(&mut self.recent, path);
                self.notice = None;
                Effect::RecentChanged
            }
            Command::CloseProject => {
                self.project = None;
                self.stage = Stage::Home;
                Effect::Changed
            }
            Command::ShowError(message) => {
                log::warn!("{message}");
                self.notice = Some(message);
                Effect::Changed
            }
            Command::DismissNotice => {
                self.notice = None;
                Effect::Changed
            }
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

    /// Window title: the project, the stage, plus progress while a job runs
    pub fn title(&self) -> String {
        let stage = self.stage.title();
        let base = match &self.project {
            Some(open) => format!("{} | {stage}", open.project.name),
            None => stage,
        };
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

    /// Like `go_to`, but reports a change even if the stage stays the same,
    /// for when something else changed too.
    fn go_to_forced(&mut self, stage: Stage) -> Effect {
        self.stage = stage;
        Effect::Changed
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

    fn sample_project() -> Project {
        Project::new("Kitchen")
    }

    #[test]
    fn new_project_opens_capture_with_an_unsaved_project() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::NewProject), Effect::Changed);
        assert_eq!(state.stage, Stage::Capture);
        let open = state.project.as_ref().unwrap();
        assert_eq!(open.path, None);
        assert_eq!(state.title(), "Untitled project | Studio - Capture");
    }

    #[test]
    fn open_goes_through_a_dialog_then_a_load() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::RequestOpen), Effect::PickOpenPath);
        let path = PathBuf::from("kitchen.foenem");
        assert_eq!(
            state.update(Command::OpenProject(path.clone())),
            Effect::LoadProject(path.clone())
        );
        // Nothing is open until the load actually worked.
        assert!(state.project.is_none());

        let effect = state.update(Command::ProjectLoaded {
            project: sample_project(),
            path: path.clone(),
        });
        assert_eq!(effect, Effect::RecentChanged);
        assert_eq!(state.stage, Stage::Capture);
        assert_eq!(state.recent, vec![path.clone()]);
        assert_eq!(state.project.as_ref().unwrap().path, Some(path));
    }

    #[test]
    fn save_asks_for_a_path_only_when_there_is_none() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::RequestSave), Effect::None);

        state.update(Command::NewProject);
        assert_eq!(state.update(Command::RequestSave), Effect::PickSavePath);

        let path = PathBuf::from("a.foenem");
        assert_eq!(
            state.update(Command::SaveProjectTo(path.clone())),
            Effect::SaveProject(path.clone())
        );
        // The path is only recorded once writing succeeded.
        assert_eq!(state.project.as_ref().unwrap().path, None);
        assert_eq!(
            state.update(Command::ProjectSaved(path.clone())),
            Effect::RecentChanged
        );
        assert_eq!(state.project.as_ref().unwrap().path, Some(path.clone()));

        assert_eq!(
            state.update(Command::RequestSave),
            Effect::SaveProject(path)
        );
        assert_eq!(state.update(Command::RequestSaveAs), Effect::PickSavePath);
    }

    #[test]
    fn recent_keeps_newest_first_without_repeats() {
        let mut state = AppState::default();
        for name in ["a.foenem", "b.foenem", "a.foenem"] {
            state.update(Command::ProjectLoaded {
                project: sample_project(),
                path: PathBuf::from(name),
            });
        }
        assert_eq!(state.recent, ["a.foenem", "b.foenem"].map(PathBuf::from));
    }

    #[test]
    fn closing_returns_home() {
        let mut state = AppState::default();
        state.update(Command::NewProject);
        assert_eq!(state.update(Command::CloseProject), Effect::Changed);
        assert!(state.project.is_none());
        assert_eq!(state.stage, Stage::Home);
    }

    #[test]
    fn errors_show_until_dismissed_and_a_success_clears_them() {
        let mut state = AppState::default();
        state.update(Command::ShowError("no such file".into()));
        assert_eq!(state.notice.as_deref(), Some("no such file"));
        state.update(Command::DismissNotice);
        assert_eq!(state.notice, None);

        state.update(Command::ShowError("again".into()));
        state.update(Command::ProjectLoaded {
            project: sample_project(),
            path: PathBuf::from("x.foenem"),
        });
        assert_eq!(state.notice, None);
    }
}