use winit::event_loop::EventLoopProxy;

use crate::command::Command;

/// Messages delivered to the app through the winit event loop.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// Run a command. Sent by UI code and by background threads.
    Command(Command),
}

#[derive(Debug, Clone)]
pub struct EventSender(EventLoopProxy<AppEvent>);

impl EventSender {
    pub fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        Self(proxy)
    }

    /// Never blocks. If the event loop has already shut down the event is
    /// dropped and a warning is logged so callers don't need to handle it.
    pub fn send(&self, event: AppEvent) {
        if let Err(err) = self.0.send_event(event) {
            log::warn!("event loop closed, dropping {:?}", err.0);
        }
    }

    /// Shorthand for `send(AppEvent::Command(command))`.
    pub fn command(&self, command: Command) {
        self.send(AppEvent::Command(command));
    }
}