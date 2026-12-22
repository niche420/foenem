use crate::{
    jobs::{JobEvent, JobId, JobKind},
    stage::Stage,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Jump to a screen
    SetStage(Stage),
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