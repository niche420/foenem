//! An orbit camera: it circles a target point, like most 3D editors.

use glam::{
    Mat4, Vec3,
    camera::rh::{proj::vulkan, view},
};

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
            target: Vec3::ZERO,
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
        let offset = Vec3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        );
        self.target + offset * self.distance
    }

    pub fn view(&self) -> Mat4 {
        view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    /// Vulkan's conventions: depth from 0 (near) to 1 (far), and clip-space
    /// Y pointing down, so the picture is not upside down.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        vulkan::perspective(self.fov_y, aspect, self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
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
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        let k = self.distance * 0.0016;
        self.target += right * (-dx * k) + up * (dy * k);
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

    #[test]
    fn eye_is_distance_away_from_the_target() {
        let cam = OrbitCamera::default();
        assert!((cam.eye().distance(cam.target) - cam.distance).abs() < 1e-4);
    }

    #[test]
    fn orbiting_keeps_the_distance() {
        let mut cam = OrbitCamera::default();
        for _ in 0..50 {
            cam.orbit(13.0, -7.0);
        }
        assert!((cam.eye().distance(cam.target) - cam.distance).abs() < 1e-3);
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
        assert!(cam.target.distance(before) > 0.01);
        assert!((cam.eye().distance(cam.target) - cam.distance).abs() < 1e-3);
    }

    #[test]
    fn the_target_stays_centred_on_screen() {
        let cam = OrbitCamera::default();
        let p = cam.view_proj(1.6).project_point3(cam.target);
        assert!(p.x.abs() < 1e-4 && p.y.abs() < 1e-4);
        assert!(p.z > 0.0 && p.z < 1.0, "depth {}", p.z);
    }

    #[test]
    fn near_and_far_planes_map_to_zero_and_one() {
        let cam = OrbitCamera::default();
        let proj = cam.projection(1.0);
        assert!(proj.project_point3(Vec3::new(0.0, 0.0, -cam.near)).z.abs() < 1e-4);
        assert!((proj.project_point3(Vec3::new(0.0, 0.0, -cam.far)).z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn right_is_right_and_up_is_up() {
        // Vulkan's clip-space Y points down, so "up" on screen is negative Y.
        let cam = OrbitCamera {
            yaw: 0.0,
            pitch: 0.0,
            ..Default::default()
        };
        let vp = cam.view_proj(1.0);
        assert!(vp.project_point3(Vec3::X).x > 0.0);
        assert!(vp.project_point3(Vec3::Y).y < 0.0);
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