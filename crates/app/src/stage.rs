#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Stage {
    #[default]
    Home,
    Capture,
    Reconstruct,
    Compose,
    Light,
    Render,
    Export,
}

impl Stage {
    /// The stepper, in order. Does not include `Home`.
    pub const PIPELINE: [Stage; 6] = [
        Stage::Capture,
        Stage::Reconstruct,
        Stage::Compose,
        Stage::Light,
        Stage::Render,
        Stage::Export,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Stage::Home => "Home",
            Stage::Capture => "Capture",
            Stage::Reconstruct => "Reconstruct",
            Stage::Compose => "Compose",
            Stage::Light => "Light",
            Stage::Render => "Render",
            Stage::Export => "Export",
        }
    }

    /// Position in the stepper, starting at 1. `None` for `Home`.
    pub fn number(self) -> Option<usize> {
        Self::PIPELINE
            .iter()
            .position(|&s| s == self)
            .map(|i| i + 1)
    }

    /// The next pipeline stage. `None` at `Export`, and for `Home`.
    pub fn next(self) -> Option<Stage> {
        self.number().and_then(|n| Self::PIPELINE.get(n).copied())
    }

    /// The previous pipeline stage. `None` at `Capture`, and for `Home`.
    pub fn prev(self) -> Option<Stage> {
        self.number()
            .and_then(|n| n.checked_sub(2))
            .map(|i| Self::PIPELINE[i])
    }

    pub fn title(self) -> String {
        format!("Studio - {}", self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_outside_the_pipeline() {
        assert_eq!(Stage::default(), Stage::Home);
        assert_eq!(Stage::Home.number(), None);
        assert_eq!(Stage::Home.next(), None);
        assert_eq!(Stage::Home.prev(), None);
    }

    #[test]
    fn pipeline_numbers_run_one_to_six() {
        let numbers: Vec<_> = Stage::PIPELINE.iter().map(|s| s.number()).collect();
        assert_eq!(numbers, (1..=6).map(Some).collect::<Vec<_>>());
    }

    #[test]
    fn next_and_prev_walk_the_pipeline() {
        assert_eq!(Stage::Capture.prev(), None);
        assert_eq!(Stage::Capture.next(), Some(Stage::Reconstruct));
        assert_eq!(Stage::Light.next(), Some(Stage::Render));
        assert_eq!(Stage::Light.prev(), Some(Stage::Compose));
        assert_eq!(Stage::Export.next(), None);
        assert_eq!(Stage::Export.prev(), Some(Stage::Render));
    }

    #[test]
    fn next_then_prev_returns_to_start() {
        for s in Stage::PIPELINE {
            if let Some(n) = s.next() {
                assert_eq!(n.prev(), Some(s));
            }
        }
    }
}