use gpu::{
    Target,
    ash::{self, vk},
};

use crate::{FrameInfo, Renderer};

/// A slowly shifting colour. Proves the viewport pipeline works before any
/// real renderer exists.
pub struct TestPattern;

impl TestPattern {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TestPattern {
    fn default() -> Self {
        Self::new()
    }
}

/// Dark, slightly moving colours, so it is obvious the image is live.
fn color_at(time: f32) -> [f32; 4] {
    let wave = |phase: f32| 0.5 + 0.5 * (time * 0.8 + phase).sin();
    [
        0.08 + 0.25 * wave(0.0),
        0.08 + 0.25 * wave(2.1),
        0.12 + 0.30 * wave(4.2),
        1.0,
    ]
}

impl Renderer for TestPattern {
    fn name(&self) -> &str {
        "Test pattern"
    }

    fn animated(&self) -> bool {
        true
    }

    fn render(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        target: &Target,
        info: &FrameInfo,
    ) {
        target.begin_rendering(device, cmd, color_at(info.time));
        target.end_rendering(device, cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_stay_in_range_and_move() {
        let mut seen = std::collections::HashSet::new();
        for i in 0..200 {
            let c = color_at(i as f32 * 0.1);
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)), "{c:?}");
            seen.insert((c[0] * 1000.0) as i32);
        }
        assert!(seen.len() > 10, "colour should change over time");
    }
}