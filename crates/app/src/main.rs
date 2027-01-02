use anyhow::Result;
use event::{AppEvent, EventSender};
use winit::event_loop::{ControlFlow, EventLoop};

mod app;
mod command;
mod error;
mod event;
mod files;
mod jobs;
mod logging;
mod project;
mod recent;
mod stage;
mod state;
mod view;

fn main() -> Result<()> {
    logging::init();
    log::info!("On foenem");

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    // Sleep until an event arrives. Switch to Poll once there is a render loop.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = app::App::new(EventSender::new(event_loop.create_proxy()));
    event_loop.run_app(&mut app)?;

    log::info!("grave");
    Ok(())
}