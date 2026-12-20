use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, KeyEvent, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

use crate::{
    event::{AppEvent, EventSender},
    stage::Stage,
};

pub struct App {
    window: Option<Window>,
    stage: Stage,
    events: EventSender,
}

impl App {
    pub fn new(events: EventSender) -> Self {
        Self {
            window: None,
            stage: Stage::default(),
            events,
        }
    }

    fn set_stage(&mut self, stage: Stage) {
        if stage == self.stage {
            return;
        }
        log::info!("stage: {} -> {}", self.stage.label(), stage.label());
        self.stage = stage;
        if let Some(window) = &self.window {
            window.set_title(&stage.title());
            window.request_redraw();
        }
    }

    fn handle_key(&self, key: &Key) {
        let target = match key {
            Key::Named(NamedKey::ArrowRight) => match self.stage {
                Stage::Home => Some(Stage::Capture),
                stage => stage.next(),
            },
            Key::Named(NamedKey::ArrowLeft) => self.stage.prev(),
            Key::Named(NamedKey::Escape) => Some(Stage::Home),
            _ => None,
        };
        if let Some(stage) = target {
            self.events.send(AppEvent::SetStage(stage));
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.stage.title())
            .with_inner_size(LogicalSize::new(1440.0, 900.0));
        match event_loop.create_window(attrs) {
            Ok(window) => self.window = Some(window),
            Err(err) => {
                log::error!("could not create window: {err}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::SetStage(stage) => self.set_stage(stage),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput {
                event: KeyEvent {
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