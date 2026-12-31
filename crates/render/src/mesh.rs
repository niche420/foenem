//! Triangle meshes on the CPU, before they go to the GPU.

use glam::Vec3;

/// Bytes in one vertex: position (3 x f32) and normal (3 x f32).
pub const VERTEX_SIZE: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshVertex {
    pub pos: Vec3,
    pub normal: Vec3,
}

/// Triangles with counter-clockwise winding seen from outside. Every three
/// indices make one triangle.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// A cube with sides of length `size`, sitting on the ground plane with
    /// its centre `size / 2` above the origin. Each face has its own four
    /// vertices so its normal is flat.
    pub fn cube(size: f32) -> Self {
        let half = size * 0.5;
        // (normal, u, v) with u x v = normal. Seen from outside, going
        // -u-v, +u-v, +u+v, -u+v is counter-clockwise.
        let faces: [(Vec3, Vec3, Vec3); 6] = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];

        let mut mesh = Mesh::default();
        for (normal, u, v) in faces {
            let base = mesh.vertices.len() as u32;
            let centre = Vec3::new(0.0, half, 0.0) + normal * half;
            for (a, b) in corners {
                mesh.vertices.push(MeshVertex {
                    pos: centre + u * (a * half) + v * (b * half),
                    normal,
                });
            }
            mesh.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        mesh
    }

    pub fn vertex_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.vertices.len() * VERTEX_SIZE);
        for v in &self.vertices {
            for value in v.pos.to_array().iter().chain(v.normal.to_array().iter()) {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
        bytes
    }

    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices.iter().flat_map(|i| i.to_ne_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OrbitCamera;
    use glam::Mat4;

    fn triangles(mesh: &Mesh) -> Vec<[MeshVertex; 3]> {
        mesh.indices
            .chunks(3)
            .map(|t| {
                [
                    mesh.vertices[t[0] as usize],
                    mesh.vertices[t[1] as usize],
                    mesh.vertices[t[2] as usize],
                ]
            })
            .collect()
    }

    #[test]
    fn cube_has_the_right_counts() {
        let cube = Mesh::cube(1.0);
        assert_eq!(cube.vertices.len(), 24);
        assert_eq!(cube.indices.len(), 36);
        assert!(cube.indices.iter().all(|&i| (i as usize) < 24));
    }

    #[test]
    fn cube_sits_on_the_ground() {
        let cube = Mesh::cube(2.0);
        let min_y = cube
            .vertices
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::MAX, f32::min);
        let max_y = cube
            .vertices
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::MIN, f32::max);
        assert_eq!((min_y, max_y), (0.0, 2.0));
    }

    #[test]
    fn winding_agrees_with_the_normals() {
        // The face normal from the winding must point the same way as the
        // vertex normals, or lighting and culling disagree.
        for [a, b, c] in triangles(&Mesh::cube(1.5)) {
            let n = (b.pos - a.pos).cross(c.pos - a.pos);
            assert!(n.dot(a.normal) > 0.0, "{a:?} {b:?} {c:?}");
        }
    }

    #[test]
    fn normals_have_length_one() {
        for v in Mesh::cube(1.0).vertices {
            assert!((v.normal.length() - 1.0).abs() < 1e-6);
        }
    }

    /// Signed area of a triangle on screen, with Y pointing down as in
    /// Vulkan's framebuffer. Negative means counter-clockwise to Vulkan
    /// (its formula flips the sign for exactly this reason).
    fn screen_area(vp: Mat4, tri: &[MeshVertex; 3]) -> f32 {
        let p: Vec<_> = tri.iter().map(|v| vp.project_point3(v.pos)).collect();
        0.5 * ((p[0].x * p[1].y - p[1].x * p[0].y)
            + (p[1].x * p[2].y - p[2].x * p[1].y)
            + (p[2].x * p[0].y - p[0].x * p[2].y))
    }

    #[test]
    fn front_faces_are_counter_clockwise_on_screen_for_vulkan() {
        // This is why the pipelines use FrontFace::COUNTER_CLOCKWISE and
        // cull the back faces, with our Y-flipped projection.
        let camera = OrbitCamera::default();
        let eye = camera.eye();
        let vp = camera.view_proj(1.5);

        let (mut front, mut back) = (0, 0);
        for tri in triangles(&Mesh::cube(1.0)) {
            let facing = tri[0].normal.dot(eye - tri[0].pos) > 0.0;
            let area = screen_area(vp, &tri);
            if facing {
                assert!(area < 0.0, "front face should have negative area: {area}");
                front += 1;
            } else {
                assert!(area > 0.0, "back face should have positive area: {area}");
                back += 1;
            }
        }
        assert!(front > 0 && back > 0);
    }

    #[test]
    fn byte_sizes_match() {
        let cube = Mesh::cube(1.0);
        assert_eq!(cube.vertex_bytes().len(), 24 * VERTEX_SIZE);
        assert_eq!(cube.index_bytes().len(), 36 * 4);
    }
}