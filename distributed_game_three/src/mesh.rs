//! CPU mesh data: heightfields, wedges, indexed triangles. The wasm32
//! backend uploads [`MeshData`] to `BufferGeometry`.

/// Indexed triangle mesh in three-rs Y-up.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshData {
    /// xyzxyz… positions.
    pub positions: Vec<f32>,
    /// uvuv… texture coordinates.
    pub uvs: Vec<f32>,
    /// Triangle indices.
    pub indices: Vec<u32>,
}

impl MeshData {
    /// A zero-area triangle keeps empty buffers valid without filling a hole.
    #[must_use]
    pub fn degenerate() -> Self {
        Self {
            positions: vec![0.0; 9],
            uvs: vec![0.0; 6],
            indices: vec![0, 1, 2],
        }
    }

    /// Vertex count (`positions.len() / 3`).
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }
}

/// Regular height samples on the game floor.
#[derive(Clone, Debug, PartialEq)]
pub struct Heightfield {
    /// First sample x (game).
    pub min_x: f32,
    /// First sample y (game).
    pub min_y: f32,
    /// Sample spacing.
    pub cell: f32,
    /// Samples along x.
    pub nx: u16,
    /// Samples along y.
    pub ny: u16,
    /// Heights row by row (`y` outer). Non-finite values
    /// and samples below [`Self::hole_below`] are holes.
    pub heights: Vec<f32>,
    /// Heights strictly below this are holes (Mob Pit uses `-100`).
    pub hole_below: f32,
}

impl Heightfield {
    fn valid(&self) -> bool {
        self.nx >= 2
            && self.ny >= 2
            && self.heights.len() >= usize::from(self.nx) * usize::from(self.ny)
            && self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.cell.is_finite()
            && self.cell > 0.
    }

    fn hole(&self, height: f32) -> bool {
        !height.is_finite() || height < self.hole_below
    }

    /// Bilinear height at game `(x, y)`, or `0` outside the grid / over a hole.
    #[must_use]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        if !self.valid() {
            return 0.0;
        }
        let fx = (x - self.min_x) / self.cell;
        let fy = (y - self.min_y) / self.cell;
        if !(0.0..f32::from(self.nx - 1)).contains(&fx)
            || !(0.0..f32::from(self.ny - 1)).contains(&fy)
        {
            return 0.0;
        }
        let i = fx.floor() as i32;
        let j = fy.floor() as i32;
        let at = |column: i32, row: i32| -> f32 {
            self.heights[row as usize * usize::from(self.nx) + column as usize]
        };
        let (c0, c1, c2, c3) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        if [c0, c1, c2, c3].into_iter().any(|v| self.hole(v)) {
            return 0.0;
        }
        let u = fx - i as f32;
        let v = fy - j as f32;
        (c0 * (1.0 - u) + c1 * u) * (1.0 - v) + (c2 * (1.0 - u) + c3 * u) * v
    }

    /// Triangle mesh of the samples. Hole quads are skipped. Empty results
    /// become [`MeshData::degenerate`].
    #[must_use]
    pub fn mesh(&self) -> MeshData {
        let nx = usize::from(self.nx);
        let ny = usize::from(self.ny);
        if !self.valid() {
            return MeshData::degenerate();
        }
        let mut positions = Vec::with_capacity(nx * ny * 3);
        let mut uvs = Vec::with_capacity(nx * ny * 2);
        for row in 0..ny {
            for column in 0..nx {
                let x = self.min_x + column as f32 * self.cell;
                let y = self.min_y + row as f32 * self.cell;
                let height = self.heights[row * nx + column];
                let up = if self.hole(height) { 0.0 } else { height };
                positions.extend([x, up, y]);
                uvs.extend([
                    column as f32 / (nx - 1) as f32,
                    row as f32 / (ny - 1) as f32,
                ]);
            }
        }
        let mut indices = Vec::new();
        for row in 0..ny - 1 {
            for column in 0..nx - 1 {
                let a = (row * nx + column) as u32;
                let corners = [a, a + 1, a + nx as u32, a + nx as u32 + 1];
                if corners
                    .iter()
                    .any(|index| self.hole(self.heights[*index as usize]))
                {
                    continue;
                }
                // Rows advance along +Z. Keep the original diagonal and
                // wind both triangles toward +Y so they face the camera above the floor.
                let b = a + 1;
                let c = a + nx as u32;
                let d = c + 1;
                indices.extend([a, d, b, a, c, d]);
            }
        }
        if indices.is_empty() {
            return MeshData::degenerate();
        }
        MeshData {
            positions,
            uvs,
            indices,
        }
    }
}

/// Axis-aligned ramp wedge on the game floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wedge {
    /// Lowest x.
    pub x0: f32,
    /// Lowest y.
    pub y0: f32,
    /// Highest x.
    pub x1: f32,
    /// Highest y.
    pub y1: f32,
    /// Height of the high edge.
    pub height: f32,
    /// Climb direction: 0 +x · 1 −x · 2 +y · 3 −y.
    pub uphill: u8,
}

impl Wedge {
    /// Five outward-facing surfaces, including the underside. The two
    /// triangular sides each collapse one edge at the foot of the ramp.
    #[must_use]
    pub fn mesh(self) -> MeshData {
        let corners = [
            (self.x0, self.y0),
            (self.x1, self.y0),
            (self.x1, self.y1),
            (self.x0, self.y1),
        ];
        let high = |index: usize| match self.uphill {
            0 => index == 1 || index == 2,
            1 => index == 0 || index == 3,
            2 => index == 2 || index == 3,
            _ => index == 0 || index == 1,
        };
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let mut push_quad = |quad: [[f32; 3]; 4]| {
            let base = (positions.len() / 3) as u32;
            for point in quad {
                positions.extend(point);
            }
            indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        };
        let top: [[f32; 3]; 4] = std::array::from_fn(|index| {
            let (x, y) = corners[index];
            let up = if high(index) { self.height } else { 0.0 };
            [x, up, y]
        });
        let bottom: [[f32; 3]; 4] = std::array::from_fn(|index| {
            let (x, y) = corners[index];
            [x, 0.0, y]
        });
        push_quad(top);
        push_quad([bottom[3], bottom[2], bottom[1], bottom[0]]);
        for index in 0..4 {
            let next = (index + 1) % 4;
            if high(index) || high(next) {
                push_quad([bottom[index], bottom[next], top[next], top[index]]);
            }
        }
        let uvs = vec![0.0; (positions.len() / 3) * 2];
        MeshData {
            positions,
            uvs,
            indices,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Heightfield {
        Heightfield {
            min_x: 0.0,
            min_y: 0.0,
            cell: 1.0,
            nx: 2,
            ny: 2,
            heights: vec![0.0, 1.0, 2.0, 3.0],
            hole_below: -100.0,
        }
    }

    fn face(mesh: &MeshData, triangle: &[u32]) -> ([f32; 3], [f32; 3]) {
        let vertex = |i: usize| -> [f32; 3] {
            std::array::from_fn(|k| mesh.positions[triangle[i] as usize * 3 + k])
        };
        let [a, b, c] = [0, 1, 2].map(vertex);
        let normal = std::array::from_fn(|i| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            (b[j] - a[j]) * (c[k] - a[k]) - (b[k] - a[k]) * (c[j] - a[j])
        });
        (a, normal)
    }

    #[test]
    fn heightfield_sample_is_bilinear_at_the_centre() {
        let height = flat().sample(0.5, 0.5);
        assert!((height - 1.5).abs() < 1e-5, "height {height}");
    }

    #[test]
    fn heightfield_mesh_emits_two_triangles_for_one_quad() {
        let mesh = flat().mesh();
        assert_eq!(mesh.vertex_count(), 4);
        assert_eq!(mesh.indices.len(), 6);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            assert!(face(&mesh, triangle).1[1] > 0.);
        }
    }

    #[test]
    fn heightfield_mesh_skips_a_hole_quad() {
        let mut field = flat();
        field.heights[0] = -1000.0;
        let mesh = field.mesh();
        assert_eq!(mesh, MeshData::degenerate());
        assert_eq!(face(&mesh, &mesh.indices).1, [0.; 3]);
        assert_eq!(field.sample(f32::MAX, 0.5), 0.);
        field.heights[0] = f32::NAN;
        assert_eq!(field.sample(0.5, 0.5), 0.);
        assert_eq!(field.mesh(), mesh);
        field.heights.clear();
        assert_eq!(field.sample(0.5, 0.5), 0.);
        assert_eq!(field.mesh(), mesh);
    }

    #[test]
    fn wedge_mesh_has_five_outward_faces_in_every_direction() {
        for uphill in 0..4 {
            let mesh = Wedge {
                x0: 0.,
                y0: 0.,
                x1: 2.,
                y1: 1.,
                height: 1.5,
                uphill,
            }
            .mesh();
            assert_eq!(mesh.vertex_count(), 20);
            assert_eq!(mesh.indices.len(), 30);
            let interior = [1., 0.25, 0.5];
            let mut faces = [0; 5];
            for (i, triangle) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
                let (p, normal) = face(&mesh, triangle);
                if normal != [0.; 3] {
                    let outward: f32 = (0..3).map(|k| normal[k] * (p[k] - interior[k])).sum();
                    assert!(outward > 0., "direction {uphill}, triangle {i}");
                    faces[i / 2] += 1;
                }
            }
            faces.sort();
            assert_eq!(faces, [1, 1, 2, 2, 2]);
        }
    }
}
