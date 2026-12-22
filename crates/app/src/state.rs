use crate::{command::Command, stage::Stage};

#[derive(Debug, Default)]
pub struct AppState {
    pub stage: Stage,
}

/// What the window shell has to do after a command was handled
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing visible changed
    None,
    /// State changed. Update the title and redraw.
    Changed,
    /// Shut the app down
    Exit,
}

impl AppState {
    /// The one place commands are handled
    pub fn update(&mut self, command: Command) -> Effect {
        log::debug!("command: {command:?}");
        match command {
            Command::SetStage(stage) => self.go_to(stage),
            Command::NextStage => {
                let target = match self.stage {
                    Stage::Home => Some(Stage::Capture),
                    stage => stage.next(),
                };
                target.map_or(Effect::None, |stage| self.go_to(stage))
            }
            Command::PrevStage => self
                .stage
                .prev()
                .map_or(Effect::None, |stage| self.go_to(stage)),
            Command::Quit => Effect::Exit,
        }
    }

    fn go_to(&mut self, stage: Stage) -> Effect {
        if stage == self.stage {
            return Effect::None;
        }
        log::info!("stage: {} -> {}", self.stage.label(), stage.label());
        self.stage = stage;
        Effect::Changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(stage: Stage) -> AppState {
        AppState { stage }
    }

    #[test]
    fn starts_at_home() {
        assert_eq!(AppState::default().stage, Stage::Home);
    }

    #[test]
    fn next_from_home_opens_capture() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::NextStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Capture);
    }

    #[test]
    fn next_walks_to_export_then_stops() {
        let mut state = at(Stage::Render);
        assert_eq!(state.update(Command::NextStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Export);
        assert_eq!(state.update(Command::NextStage), Effect::None);
        assert_eq!(state.stage, Stage::Export);
    }

    #[test]
    fn prev_stops_at_capture() {
        let mut state = at(Stage::Reconstruct);
        assert_eq!(state.update(Command::PrevStage), Effect::Changed);
        assert_eq!(state.stage, Stage::Capture);
        assert_eq!(state.update(Command::PrevStage), Effect::None);
        assert_eq!(state.stage, Stage::Capture);
    }

    #[test]
    fn set_stage_to_current_is_a_no_op() {
        let mut state = at(Stage::Light);
        assert_eq!(state.update(Command::SetStage(Stage::Light)), Effect::None);
        assert_eq!(
            state.update(Command::SetStage(Stage::Home)),
            Effect::Changed
        );
        assert_eq!(state.stage, Stage::Home);
    }

    #[test]
    fn quit_asks_the_shell_to_exit() {
        let mut state = AppState::default();
        assert_eq!(state.update(Command::Quit), Effect::Exit);
        assert_eq!(state.stage, Stage::Home);
    }
}