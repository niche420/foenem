//! An orbit camera: it circles a target point, like most 3D editors.

use crate::math::{self, Mat4, Vec3};

/// What the user did to the camera this frame, in screen points.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CameraInput {
    /// Mouse movement while orbiting.
    pub orbit: [f32; 2],
    /// Mouse movement while panning.
    pub pan: [f32; 2],
    /// Scroll wheel, positive to zoom in.
    pub zoom: f32,
}

impl CameraInput {
    pub fn is_idle(&self) -> bool {
        *self == Self::default()
    }
}

const MAX_PITCH: f32 = 89.0 * std::f32::consts::PI / 180.0;
const MIN_DISTANCE: f32 = 0.1;
const MAX_DISTANCE: f32 = 1000.0;

#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    /// The point the camera looks at and circles around.
    pub target: Vec3,
    pub distance: f32,
    /// Rotation around the Y axis, radians.
    pub yaw: f32,
    /// Angle above the ground plane, radians.
    pub pitch: f32,
    /// Vertical field of view, radians.
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: [0.0, 0.0, 0.0],
            distance: 8.0,
            yaw: 0.6,
            pitch: 0.45,
            fov_y: 50.0_f32.to_radians(),
            near: 0.05,
            far: 500.0,
        }
    }
}

impl OrbitCamera {
    pub fn eye(&self) -> Vec3 {
        let offset = [
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ];
        math::add(self.target, math::scale(offset, self.distance))
    }

    pub fn view(&self) -> Mat4 {
        math::look_at(self.eye(), self.target, [0.0, 1.0, 0.0])
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        math::mul(
            math::perspective(self.fov_y, aspect, self.near, self.far),
            self.view(),
        )
    }

    /// Applies one frame of mouse input.
    pub fn apply(&mut self, input: &CameraInput) {
        self.orbit(input.orbit[0], input.orbit[1]);
        self.pan(input.pan[0], input.pan[1]);
        self.zoom(input.zoom);
    }

    /// Drags the scene around the target. Dragging right turns it to the
    /// right, dragging down tips its top towards you.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Slides the target sideways and up/down in the screen's plane. The
    /// further away the camera is, the further a drag moves it.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let forward = math::normalize(math::sub(self.target, self.eye()));
        let right = math::normalize(math::cross(forward, [0.0, 1.0, 0.0]));
        let up = math::cross(right, forward);
        let k = self.distance * 0.0016;
        let shift = math::add(math::scale(right, -dx * k), math::scale(up, dy * k));
        self.target = math::add(self.target, shift);
    }

    /// Moves towards the target (positive) or away from it (negative).
    pub fn zoom(&mut self, amount: f32) {
        self.distance =
            (self.distance * (-amount * 0.0015).exp()).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dist(a: Vec3, b: Vec3) -> f32 {
        let d = math::sub(a, b);
        math::dot(d, d).sqrt()
    }

    #[test]
    fn eye_is_distance_away_from_the_target() {
        let cam = OrbitCamera::default();
        assert!((dist(cam.eye(), cam.target) - cam.distance).abs() < 1e-4);
    }

    #[test]
    fn orbiting_keeps_the_distance() {
        let mut cam = OrbitCamera::default();
        for _ in 0..50 {
            cam.orbit(13.0, -7.0);
        }
        assert!((dist(cam.eye(), cam.target) - cam.distance).abs() < 1e-3);
    }

    #[test]
    fn pitch_stops_short_of_the_poles() {
        let mut cam = OrbitCamera::default();
        cam.orbit(0.0, 100_000.0);
        assert!(cam.pitch <= MAX_PITCH + 1e-6);
        cam.orbit(0.0, -1_000_000.0);
        assert!(cam.pitch >= -MAX_PITCH - 1e-6);
    }

    #[test]
    fn zoom_is_limited_both_ways() {
        let mut cam = OrbitCamera::default();
        cam.zoom(1.0e6);
        assert!(cam.distance >= MIN_DISTANCE);
        cam.zoom(-1.0e6);
        assert!(cam.distance <= MAX_DISTANCE);
    }

    #[test]
    fn zooming_in_gets_closer() {
        let mut cam = OrbitCamera::default();
        let before = cam.distance;
        cam.zoom(100.0);
        assert!(cam.distance < before);
    }

    #[test]
    fn panning_moves_the_target_but_not_the_distance() {
        let mut cam = OrbitCamera::default();
        let before = cam.target;
        cam.pan(40.0, 20.0);
        assert!(dist(cam.target, before) > 0.01);
        assert!((dist(cam.eye(), cam.target) - cam.distance).abs() < 1e-3);
    }

    #[test]
    fn the_target_stays_centred_on_screen() {
        let cam = OrbitCamera::default();
        let p = math::project(cam.view_proj(1.6), cam.target);
        assert!(p[0].abs() < 1e-4 && p[1].abs() < 1e-4);
    }

    #[test]
    fn no_input_is_idle() {
        assert!(CameraInput::default().is_idle());
        assert!(
            !CameraInput {
                zoom: 1.0,
                ..Default::default()
            }
                .is_idle()
        );
    }
}