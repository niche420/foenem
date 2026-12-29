//! Just enough vector and matrix maths for a camera.
//!
//! Matrices are column-major (`m[column][row]`), the way shaders expect them
//! to be uploaded. Coordinates are right-handed with Y up.

pub type Vec3 = [f32; 3];
pub type Mat4 = [[f32; 4]; 4];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn normalize(a: Vec3) -> Vec3 {
    let len = dot(a, a).sqrt();
    if len > 0.0 { scale(a, 1.0 / len) } else { a }
}

pub const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// `a * b`: applies `b` first, then `a`.
pub fn mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (col, out_col) in out.iter_mut().enumerate() {
        for (row, value) in out_col.iter_mut().enumerate() {
            *value = (0..4).map(|k| a[k][row] * b[col][k]).sum();
        }
    }
    out
}

/// Camera at `eye` looking at `target`.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let forward = normalize(sub(target, eye));
    let right = normalize(cross(forward, up));
    let true_up = cross(right, forward);
    [
        [right[0], true_up[0], -forward[0], 0.0],
        [right[1], true_up[1], -forward[1], 0.0],
        [right[2], true_up[2], -forward[2], 0.0],
        [-dot(right, eye), -dot(true_up, eye), dot(forward, eye), 1.0],
    ]
}

/// Perspective projection for Vulkan: depth runs from 0 (near) to 1 (far)
/// and clip-space Y points down, so the picture is not upside down.
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, -f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

/// Transforms a point and divides by w, giving normalized device coordinates.
pub fn project(m: Mat4, p: Vec3) -> Vec3 {
    let mut clip = [0.0f32; 4];
    for (row, value) in clip.iter_mut().enumerate() {
        *value = m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row];
    }
    [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn identity_does_nothing() {
        let m = look_at([1.0, 2.0, 3.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(mul(IDENTITY, m), m);
        assert_eq!(mul(m, IDENTITY), m);
    }

    #[test]
    fn target_lands_in_the_middle_of_the_screen() {
        let view = look_at([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let proj = perspective(1.0, 1.5, 0.1, 100.0);
        let p = project(mul(proj, view), [0.0, 0.0, 0.0]);
        assert!(close(p[0], 0.0) && close(p[1], 0.0));
        assert!(p[2] > 0.0 && p[2] < 1.0, "depth {}", p[2]);
    }

    #[test]
    fn right_is_right_and_up_is_up() {
        // Vulkan's clip-space Y points down, so "up" on screen is negative Y.
        let view = look_at([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let vp = mul(perspective(1.0, 1.0, 0.1, 100.0), view);
        assert!(project(vp, [1.0, 0.0, 0.0])[0] > 0.0);
        assert!(project(vp, [0.0, 1.0, 0.0])[1] < 0.0);
    }

    #[test]
    fn near_and_far_planes_map_to_zero_and_one() {
        let proj = perspective(1.0, 1.0, 0.5, 50.0);
        assert!(close(project(proj, [0.0, 0.0, -0.5])[2], 0.0));
        assert!(close(project(proj, [0.0, 0.0, -50.0])[2], 1.0));
    }
}