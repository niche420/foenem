use thiserror::Error;

#[derive(Debug, Error)]
pub enum StudioError {
    #[error("could not create window: {0}")]
    Window(#[from] winit::error::OsError),

    #[error("event loop failed: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = StudioError> = std::result::Result<T, E>;
