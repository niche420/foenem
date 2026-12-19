//! Error type for the app boundary, plus process-wide diagnostics
//! (logging and a panic hook that routes panics through the logger).

use thiserror::Error;

/// Errors that cross module boundaries inside the app.
///
/// Inside a module, `anyhow` is fine for quick context. Anything the UI may
/// want to show to the user, or match on, becomes a variant here.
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

/// Call once, first thing in `main`.
pub fn init() {
    init_logging();
    install_panic_hook();
}

/// `info` by default. Override with `RUST_LOG`, for example
/// `RUST_LOG=debug` or `RUST_LOG=app=trace,winit=warn`.
fn init_logging() {
    let env = env_logger::Env::default().default_filter_or("info");
    env_logger::Builder::from_env(env)
        .format_timestamp_millis()
        .init();
}

/// Logs panics with thread name and location, then runs the default hook
/// so the usual message and backtrace (`RUST_BACKTRACE=1`) still print.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("<unnamed>");
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown location".into());
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("non-string panic payload");
        log::error!("thread '{thread}' panicked at {location}: {message}");
        default_hook(info);
    }));
}
