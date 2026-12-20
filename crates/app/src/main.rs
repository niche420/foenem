use anyhow::Result;
use winit::event_loop::{ControlFlow, EventLoop};

mod app;
mod error;
mod logging;
mod stage;

fn main() -> Result<()> {
    logging::init();
    log::info!("On foenem");

    let event_loop = EventLoop::new()?;
    // Sleep until an event arrives. Switch to Poll once there is a render loop.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = app::App::default();
    event_loop.run_app(&mut app)?;

    log::info!("grave");
    Ok(())
}
