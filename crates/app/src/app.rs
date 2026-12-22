use std::sync::Arc;

use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, KeyEvent, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

use crate::{
    command::Command,
    event::{AppEvent, EventSender},
    jobs::{JobKind, JobManager, Notify},
    stage::Stage,
    state::{AppState, Effect},
};

pub struct App {
    window: Option<Window>,
    state: AppState,
    events: EventSender,
    jobs: JobManager,
}

impl App {
    pub fn new(events: EventSender) -> Self {
        // Job threads report through this. Each event becomes a command, so
        // jobs go through the same `update` path as everything else.
        let sender = events.clone();
        let notify: Notify = Arc::new(move |event| sender.command(Command::JobEvent(event)));
        Self {
            window: None,
            state: AppState::default(),
            events,
            jobs: JobManager::new(notify),
        }
    }

    /// Runs a command, then does whatever the window shell owes the result.
    fn dispatch(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        match self.state.update(command) {
            Effect::None => {}
            Effect::Changed => self.refresh_window(),
            Effect::StartJob { id, kind } => self.jobs.spawn(id, kind.build()),
            Effect::CancelJob(id) => self.jobs.cancel(id),
            Effect::JobEnded(id) => {
                self.jobs.forget(id);
                self.refresh_window();
            }
            Effect::Exit => {
                self.jobs.shutdown();
                event_loop.exit();
            }
        }
    }

    fn refresh_window(&self) {
        if let Some(window) = &self.window {
            window.set_title(&self.state.title());
            window.request_redraw();
        }
    }

    /// Temporary dev controls until the real UI exists:
    /// Right / Left walk the pipeline, Escape goes Home,
    /// J starts a demo job, C cancels the newest running one.
    /// Keys emit commands, they never touch state.
    fn handle_key(&self, key: &Key) {
        let command = match key {
            Key::Named(NamedKey::ArrowRight) => Some(Command::NextStage),
            Key::Named(NamedKey::ArrowLeft) => Some(Command::PrevStage),
            Key::Named(NamedKey::Escape) => Some(Command::SetStage(Stage::Home)),
            Key::Character(text) if text.eq_ignore_ascii_case("j") => {
                Some(Command::StartJob(JobKind::Demo))
            }
            Key::Character(text) if text.eq_ignore_ascii_case("c") => self
                .state
                .latest_running_job()
                .map(|job| Command::CancelJob(job.id)),
            _ => None,
        };
        if let Some(command) = command {
            self.events.command(command);
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.state.title())
            .with_inner_size(LogicalSize::new(1440.0, 900.0));
        match event_loop.create_window(attrs) {
            Ok(window) => self.window = Some(window),
            Err(err) => {
                log::error!("could not create window: {err}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Command(command) => self.dispatch(event_loop, command),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.dispatch(event_loop, Command::Quit),
            WindowEvent::KeyboardInput {
                event:
                KeyEvent {
                    logical_key,
                    state: ElementState::Pressed,
                    repeat: false,
                    ..
                },
                ..
            } => self.handle_key(&logical_key),
            _ => {}
        }
    }
}