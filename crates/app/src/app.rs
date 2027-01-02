use std::{sync::Arc, time::Instant};

use gpu::{Context, ContextOptions, Gpu, ash::vk};
use render::{FrameInfo, SceneRenderer, VIEWPORT_FORMAT, Viewport};
use ui::UiHost;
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
    files,
    jobs::{JobKind, JobManager, Notify},
    stage::Stage,
    state::{AppState, Effect},
    view,
};

pub struct App {
    // Fields drop in order: the viewport and the UI must go before the GPU
    // they draw with, and the GPU's surface must go before the window it was
    // made from.
    viewport: Option<Viewport>,
    /// How egui shows the viewport image. Set once the viewport exists.
    viewport_texture: Option<egui::TextureId>,
    ui: Option<UiHost>,
    gpu: Option<Gpu>,
    window: Option<Window>,
    state: AppState,
    events: EventSender,
    jobs: JobManager,
    started: Instant,
    frames_drawn: u64,
}

impl App {
    pub fn new(events: EventSender) -> Self {
        // Job threads report through this. Each event becomes a command, so
        // jobs go through the same `update` path as everything else.
        let sender = events.clone();
        let notify: Notify = Arc::new(move |event| sender.command(Command::JobEvent(event)));
        Self {
            viewport: None,
            viewport_texture: None,
            ui: None,
            gpu: None,
            window: None,
            state: AppState::with_recent(files::load_recent()),
            events,
            jobs: JobManager::new(notify),
            started: Instant::now(),
            frames_drawn: 0,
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
            Effect::PickOpenPath => files::pick_open_path(&self.events),
            Effect::PickSavePath => {
                let name = self
                    .state
                    .project
                    .as_ref()
                    .map(|open| open.project.name.as_str());
                files::pick_save_path(&self.events, name.unwrap_or("Untitled project"));
            }
            Effect::LoadProject(path) => files::load_project(&self.events, path),
            Effect::SaveProject(path) => {
                if let Some(open) = &self.state.project {
                    files::save_project(&self.events, &open.project, path);
                }
            }
            Effect::RecentChanged => {
                files::store_recent(&self.state.recent);
                self.refresh_window();
            }
            Effect::Exit => {
                self.jobs.shutdown();
                // Tear the GPU down while the window still exists.
                self.viewport = None;
                self.ui = None;
                self.gpu = None;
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

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let Self {
            viewport,
            viewport_texture,
            ui: host,
            gpu,
            window,
            state,
            events,
            started,
            frames_drawn,
            ..
        } = self;
        let (Some(host), Some(gpu), Some(window)) = (host.as_mut(), gpu.as_mut(), window.as_ref())
        else {
            return;
        };

        // Build the interface, and send what the user did back through the
        // same command path as everything else.
        let mut out = view::Output::default();
        let texture = *viewport_texture;
        let mut frame = host.run(window, |ui| out = view::show(ui, state, texture));
        for command in out.commands.drain(..) {
            events.command(command);
        }
        // Texture changes are handed out once, so apply them even if the
        // swapchain turns out to be unusable and nothing is drawn.
        if let Err(err) = host.upload_textures(gpu.context(), &mut frame) {
            log::error!("could not upload UI textures: {err}");
        }

        // The viewport follows the panel it is shown in.
        let mut viewport_shown = false;
        if let Some([width, height]) = out.viewport_size {
            match sync_viewport(
                gpu.context(),
                host,
                viewport,
                viewport_texture,
                vk::Extent2D { width, height },
            ) {
                Ok(()) => viewport_shown = viewport_texture.is_some(),
                Err(err) => log::error!("viewport failed: {err}"),
            }
        }
        let info = FrameInfo::new(started.elapsed().as_secs_f32(), *frames_drawn);
        // Move the camera before the viewport draws, so the picture follows
        // the mouse with no delay.
        let camera_moved = !out.camera_input.is_idle();
        if let Some(viewport) = viewport.as_mut() {
            viewport.camera_mut().apply(&out.camera_input);
        }
        let animated = viewport_shown && viewport.as_ref().is_some_and(|v| v.animated());
        // The first time the viewport appears, egui has not seen its texture
        // yet, so show it on the next frame.
        let first_time = viewport_shown && texture.is_none();
        let repaint_now = frame.repaint_delay.is_zero() || animated || first_time || camera_moved;
        let clear = stage_color(state.stage);

        let result = gpu.render(|ctx, device, cmd, target| {
            // Everything that draws into an image of its own goes first,
            // outside the window's render pass.
            if viewport_shown && let Some(viewport) = viewport.as_mut() {
                viewport.render(device, cmd, target.frame, &info);
            }

            // Uploads must happen outside the render pass.
            let ready = match host.prepare(ctx, target, &frame) {
                Ok(()) => true,
                Err(err) => {
                    log::error!("could not prepare the UI: {err}");
                    false
                }
            };
            target.begin_rendering(device, cmd, clear);
            if ready {
                host.draw(device, cmd, target);
            }
            target.end_rendering(device, cmd);
        });

        match result {
            // The swapchain was out of date, so go again right away.
            Ok(again) => {
                *frames_drawn += 1;
                if again || repaint_now {
                    window.request_redraw();
                }
            }
            Err(err) => {
                log::error!("rendering failed: {err}");
                self.viewport = None;
                self.ui = None;
                self.gpu = None;
                event_loop.exit();
            }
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

/// A different dark tint per screen, so stage changes are visible before
/// there is any UI. The swapchain is UNORM, so these are written as-is.
fn stage_color(stage: Stage) -> [f32; 4] {
    let [r, g, b] = match stage {
        Stage::Home => [0.055, 0.063, 0.071],
        Stage::Capture => [0.10, 0.18, 0.20],
        Stage::Reconstruct => [0.10, 0.20, 0.14],
        Stage::Compose => [0.16, 0.16, 0.24],
        Stage::Light => [0.24, 0.20, 0.10],
        Stage::Render => [0.24, 0.12, 0.14],
        Stage::Export => [0.18, 0.12, 0.24],
    };
    [r, g, b, 1.0]
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.state.title())
            .with_inner_size(LogicalSize::new(1440.0, 900.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => window,
            Err(err) => {
                log::error!("could not create window: {err}");
                event_loop.exit();
                return;
            }
        };

        let size = window.inner_size();
        // SAFETY: `window` is stored in `self.window` right below and is only
        // dropped after `self.gpu`, which is declared first.
        let gpu = unsafe {
            Gpu::new(
                &window,
                (size.width, size.height),
                ContextOptions::default(),
            )
        };
        match gpu {
            Ok(gpu) => {
                log::info!("GPU ready: {}", gpu.device_name());
                match UiHost::new(gpu.context(), gpu.color_format(), &window) {
                    Ok(ui) => self.ui = Some(ui),
                    Err(err) => {
                        log::error!("could not start the UI: {err}");
                        event_loop.exit();
                        return;
                    }
                }
                self.gpu = Some(gpu);
                self.window = Some(window);
                self.refresh_window();
            }
            Err(err) => {
                log::error!("could not start the GPU: {err}");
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
        // egui sees every event first. If it used one up (typing into a text
        // field, say), the dev shortcuts below must not also react to it.
        let mut consumed = false;
        if let (Some(ui), Some(window)) = (&mut self.ui, &self.window) {
            let response = ui.on_window_event(window, &event);
            consumed = response.consumed;
            if response.repaint {
                window.request_redraw();
            }
        }

        match event {
            WindowEvent::CloseRequested => self.dispatch(event_loop, Command::Quit),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize((size.width, size.height));
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            WindowEvent::KeyboardInput {
                event:
                KeyEvent {
                    logical_key,
                    state: ElementState::Pressed,
                    repeat: false,
                    ..
                },
                ..
            } if !consumed => self.handle_key(&logical_key),
            _ => {}
        }
    }
}
/// Creates the viewport the first time it is needed, and keeps its image the
/// size of the panel it is shown in.
fn sync_viewport(
    ctx: &Context,
    host: &mut UiHost,
    viewport: &mut Option<Viewport>,
    texture: &mut Option<egui::TextureId>,
    extent: vk::Extent2D,
) -> gpu::Result<()> {
    match (viewport.as_mut(), *texture) {
        (Some(viewport), Some(id)) => {
            if viewport.resize(ctx, extent)? {
                host.replace_image(ctx, id, viewport.view())?;
            }
        }
        _ => {
            let renderer = SceneRenderer::new(ctx, VIEWPORT_FORMAT)?;
            let created = Viewport::new(ctx, extent, Box::new(renderer))?;
            *texture = Some(host.register_image(created.view())?);
            log::info!("viewport ready: {}", created.renderer_name());
            *viewport = Some(created);
        }
    }
    Ok(())
}