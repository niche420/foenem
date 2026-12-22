use thiserror::Error;

#[derive(Debug, Error)]
pub enum StudioError {
    #[error("could not create window: {0}")]
    Window(#[from] winit::error::OsError),

    #[error("event loop failed: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid project file: {0}")]
    Json(#[from] serde_json::Error),

    #[error(
        "project was saved by a newer version (format {found}, this build reads up to {supported})"
    )]
    UnsupportedProjectVersion { found: u32, supported: u32 },

    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = StudioError> = std::result::Result<T, E>;