use crate::stage::Stage;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Jump to a screen
    SetStage(Stage),
    /// Move one step forward in the pipeline. From `Home` this opens `Capture`.
    NextStage,
    /// Move one step back in the pipeline
    PrevStage,
    /// Close the app
    Quit,
}