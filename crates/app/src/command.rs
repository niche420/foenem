use std::path::PathBuf;

use crate::{
    jobs::{JobEvent, JobId, JobKind},
    project::Project,
    stage::Stage,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Jump to a screen
    SetStage(Stage),
    /// Start an empty project, not saved anywhere yet
    NewProject,
    /// The user wants to open a project: ask them which one
    RequestOpen,
    /// Open the project at this path
    OpenProject(PathBuf),
    /// Reading a project file worked
    ProjectLoaded { project: Project, path: PathBuf },
    /// Save the project where it came from, or ask where if it is new
    RequestSave,
    /// Save the project under a new name: ask where
    RequestSaveAs,
    /// Save the project at this path
    SaveProjectTo(PathBuf),
    /// Writing the project file worked
    ProjectSaved(PathBuf),
    /// Close the project and go back to Home
    CloseProject,
    /// Something went wrong that the user should read
    ShowError(String),
    /// The user read the error
    DismissNotice,
    /// Move one step forward in the pipeline. From `Home` this opens `Capture`.
    NextStage,
    /// Move one step back in the pipeline
    PrevStage,
    /// Start a background job
    StartJob(JobKind),
    /// Ask a running job to stop
    CancelJob(JobId),
    /// A job thread reported in. Sent by the job system, not by the UI.
    JobEvent(JobEvent),
    /// Close the app
    Quit,
}