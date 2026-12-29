//! The vertices of the ground grid and the three axes.

/// Bytes in one vertex: position (3 x f32) and colour (3 x f32).
pub const VERTEX_SIZE: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub color: [f32; 3],
}

const GRID: [f32; 3] = [0.22, 0.23, 0.26];
const GRID_MAJOR: [f32; 3] = [0.34, 0.36, 0.40];
const AXIS_X: [f32; 3] = [0.85, 0.25, 0.25];
const AXIS_Y: [f32; 3] = [0.35, 0.80, 0.35];
const AXIS_Z: [f32; 3] = [0.30, 0.45, 0.90];

/// A square grid on the XZ plane with a line every unit, from `-half` to
/// `half`, and the X, Y and Z axes drawn last so they sit on top. Pairs of
/// vertices make one line each.
pub fn grid_vertices(half: i32) -> Vec<Vertex> {
    let h = half as f32;
    let mut vertices = Vec::new();
    let mut line = |a: [f32; 3], b: [f32; 3], color: [f32; 3]| {
        vertices.push(Vertex { pos: a, color });
        vertices.push(Vertex { pos: b, color });
    };

    for i in -half..=half {
        if i == 0 {
            continue;
        }
        let color = if i % 5 == 0 { GRID_MAJOR } else { GRID };
        let t = i as f32;
        line([t, 0.0, -h], [t, 0.0, h], color);
        line([-h, 0.0, t], [h, 0.0, t], color);
    }
    line([-h, 0.0, 0.0], [h, 0.0, 0.0], AXIS_X);
    line([0.0, 0.0, -h], [0.0, 0.0, h], AXIS_Z);
    line([0.0, 0.0, 0.0], [0.0, h * 0.5, 0.0], AXIS_Y);
    vertices
}

/// The vertices as bytes, for the vertex buffer.
pub fn to_bytes(vertices: &[Vertex]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vertices.len() * VERTEX_SIZE);
    for v in vertices {
        for value in v.pos.iter().chain(v.color.iter()) {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_count_is_what_the_grid_needs() {
        // Two lines per integer except zero, plus the three axes.
        let n = 10;
        let lines = grid_vertices(n).len() / 2;
        assert_eq!(lines, (2 * n as usize) * 2 + 3);
    }

    #[test]
    fn vertices_come_in_pairs() {
        assert_eq!(grid_vertices(7).len() % 2, 0);
    }

    #[test]
    fn axes_come_last_and_are_coloured() {
        let v = grid_vertices(10);
        let n = v.len();
        assert_eq!(v[n - 6].color, AXIS_X);
        assert_eq!(v[n - 4].color, AXIS_Z);
        assert_eq!(v[n - 2].color, AXIS_Y);
        assert_eq!(v[n - 1].pos, [0.0, 5.0, 0.0]);
    }

    #[test]
    fn bytes_match_the_vertex_size() {
        let v = grid_vertices(3);
        assert_eq!(to_bytes(&v).len(), v.len() * VERTEX_SIZE);
    }
}