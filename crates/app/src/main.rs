use anyhow::Result;
use winit::event_loop::{ControlFlow, EventLoop};

mod app;
mod error;

fn main() -> Result<()> {
    error::init();
    log::info!("starting");

    let event_loop = EventLoop::new()?;
    // Sleep until an event arrives. Switch to Poll once there is a render loop.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = app::App::default();
    event_loop.run_app(&mut app)?;
    Ok(())
}
