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
    stage::Stage,
    state::{AppState, Effect},
};

pub struct App {
    window: Option<Window>,
    state: AppState,
    events: EventSender,
}

impl App {
    pub fn new(events: EventSender) -> Self {
        Self {
            window: None,
            state: AppState::default(),
            events,
        }
    }

    /// Runs a command, then does whatever the window shell owes the result.
    fn dispatch(&mut self, event_loop: &ActiveEventLoop, command: Command) {
        match self.state.update(command) {
            Effect::None => {}
            Effect::Changed => {
                if let Some(window) = &self.window {
                    window.set_title(&self.state.stage.title());
                    window.request_redraw();
                }
            }
            Effect::Exit => event_loop.exit(),
        }
    }

    /// Temporary dev navigation until the real stepper UI exists:
    /// Right / Left walk the pipeline, Escape goes Home.
    /// Keys emit commands, they never touch state.
    fn handle_key(&self, key: &Key) {
        let command = match key {
            Key::Named(NamedKey::ArrowRight) => Some(Command::NextStage),
            Key::Named(NamedKey::ArrowLeft) => Some(Command::PrevStage),
            Key::Named(NamedKey::Escape) => Some(Command::SetStage(Stage::Home)),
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
            .with_title(self.state.stage.title())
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