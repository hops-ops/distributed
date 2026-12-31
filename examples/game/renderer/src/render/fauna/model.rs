//! What the client hands over for an animal. The engine fails the whole frame
//! on a bad joint or matrix, so all of it is checked here first.
#[cfg(target_arch = "wasm32")]
use super::Matrix4;
#[cfg(not(target_arch = "wasm32"))]
use glam::DMat4 as Matrix4;
use std::collections::HashMap;

/// One species at one level of detail, in metres: +X forward, +Y up and +Z to
/// the right of the animal.
pub struct Mesh<'a> {
    pub bones: u32,
    pub positions: &'a [f32],
    pub normals: &'a [f32],
    /// Linear RGB.
    pub colors: &'a [f32],
    pub indices: &'a [u32],
    pub joints: &'a [u16],
    pub weights: &'a [f32],
    /// Roughness, metalness and how far the coat's tiles tilt the light,
    /// which is 0 without tiles.
    pub surface: &'a [f32],
    /// Where each vertex lies in the coat's picture or tiles. Empty without.
    pub uvs: &'a [f32],
}

impl Mesh<'_> {
    pub fn check(&self) -> Result<(), String> {
        let vertices = self.positions.len() / 3;
        // Joints are 16-bit.
        if !(1..=1 << 16).contains(&self.bones) {
            return Err(format!("{} bones, expected 1 to 65536", self.bones));
        }
        if vertices == 0 {
            return Err("no vertices".into());
        }
        for (name, len, each) in [
            ("positions", self.positions.len(), 3),
            ("normals", self.normals.len(), 3),
            ("colors", self.colors.len(), 3),
            ("joints", self.joints.len(), 4),
            ("weights", self.weights.len(), 4),
        ] {
            if len != vertices * each {
                return Err(format!(
                    "{len} {name}, expected {each} for each of {vertices} vertices"
                ));
            }
        }
        // A model without a picture or tiles has none.
        if !self.uvs.is_empty() && self.uvs.len() != vertices * 2 {
            return Err(format!(
                "{} uvs, expected 2 for each of {vertices} vertices",
                self.uvs.len()
            ));
        }
        for (name, values) in [
            ("positions", self.positions),
            ("normals", self.normals),
            ("colors", self.colors),
            ("uvs", self.uvs),
        ] {
            if values.iter().any(|v| !v.is_finite()) {
                return Err(format!("{name} are not all finite"));
            }
        }
        if self.indices.is_empty() || !self.indices.len().is_multiple_of(3) {
            return Err(format!("{} indices are no triangles", self.indices.len()));
        }
        if let Some(i) = self.indices.iter().find(|&&i| i as usize >= vertices) {
            return Err(format!("index {i} is not below {vertices} vertices"));
        }
        if let Some(j) = self.joints.iter().find(|&&j| u32::from(j) >= self.bones) {
            return Err(format!("joint {j} is not below {} bones", self.bones));
        }
        for (i, w) in self.weights.as_chunks::<4>().0.iter().enumerate() {
            // Leaves room for weights that were stored in 8 bits.
            let whole = (w.iter().sum::<f32>() - 1.).abs() < 0.01;
            if !whole || w.iter().any(|&w| w < 0.) {
                return Err(format!("weights {w:?} of vertex {i} do not share out 1"));
            }
        }
        match self.surface {
            [r, m, relief]
                if [r, m].iter().all(|v| (0. ..=1.).contains(*v))
                    && (0. ..=2.).contains(relief) =>
            {
                Ok(())
            }
            other => Err(format!(
                "surface {other:?} is no [roughness, metalness, relief]"
            )),
        }
    }
}

/// The world matrix of each bone, column by column as they came.
pub fn matrices(
    palette: &[f32],
    bones: usize,
) -> Result<impl Iterator<Item = Matrix4> + '_, String> {
    if palette.len() != bones * 16 {
        return Err(format!(
            "palette of {} numbers, expected 16 for each of {bones} bones",
            palette.len()
        ));
    }
    if palette.iter().any(|v| !v.is_finite()) {
        return Err("palette is not all finite".into());
    }
    let matrices = palette.as_chunks::<16>().0;
    Ok(matrices
        .iter()
        .map(|m| Matrix4::from_cols_array(&m.map(f64::from))))
}

/// The side in texels of the two square RGBA tiles of a coat.
pub fn tile_side(pigment: usize, relief: usize) -> Result<u32, String> {
    let side = (pigment / 4).isqrt();
    match u32::try_from(side) {
        Ok(texels) if side > 0 && pigment == side * side * 4 && relief == pigment => Ok(texels),
        _ => Err(format!(
            "tiles of {pigment} and {relief} bytes are no two squares of one size"
        )),
    }
}

/// Every species near and far, for as long as the renderer lives.
pub struct Species<T>(HashMap<String, [Option<T>; 2]>);

impl<T> Default for Species<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> Species<T> {
    pub fn set(&mut self, key: &str, level: u8, model: T) -> Result<(), String> {
        let level = index(level)?;
        self.0.entry(key.into()).or_insert([None, None])[level] = Some(model);
        Ok(())
    }

    /// At that level, or else at the other one.
    pub fn get(&self, key: &str, level: u8) -> Result<Option<&T>, String> {
        let level = index(level)?;
        Ok(self
            .0
            .get(key)
            .and_then(|levels| levels[level].as_ref().or(levels[1 - level].as_ref())))
    }

    pub fn count(&self) -> usize {
        self.0.values().flatten().flatten().count()
    }
}

fn index(level: u8) -> Result<usize, String> {
    match level {
        0 | 1 => Ok(level.into()),
        _ => Err(format!("level {level}, expected 0 (near) or 1 (far)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DMat4, DVec3, DVec4};

    #[test]
    fn the_tiles_of_a_coat_are_two_squares_of_one_size() {
        assert_eq!(tile_side(256 * 256 * 4, 256 * 256 * 4), Ok(256));
        assert_eq!(tile_side(4, 4), Ok(1));
        for (pigment, relief) in [(0, 0), (3, 3), (4 * 6, 4 * 6), (16, 4), (4, 16)] {
            let refusal = tile_side(pigment, relief).unwrap_err();
            assert!(refusal.contains("no two squares"), "{refusal}");
        }
    }

    const TRIANGLE: Mesh<'static> = Mesh {
        bones: 2,
        positions: &[0., 0., 0., 1., 0., 0., 0., 1., 0.],
        normals: &[0., 0., 1., 0., 0., 1., 0., 0., 1.],
        colors: &[0.5; 9],
        indices: &[0, 1, 2],
        joints: &[0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0],
        weights: &[1., 0., 0., 0., 0.25, 0.75, 0., 0., 1., 0., 0., 0.],
        surface: &[0.8, 0., 0.],
        uvs: &[],
    };

    fn refused(mesh: Mesh, why: &str) {
        let error = mesh.check().unwrap_err();
        assert!(error.contains(why), "{error:?} does not mention {why:?}");
    }

    #[test]
    fn a_whole_mesh_passes() {
        assert_eq!(TRIANGLE.check(), Ok(()));
    }

    #[test]
    fn arrays_of_other_lengths_are_refused() {
        let short = &[0.; 8];
        refused(
            Mesh {
                positions: short,
                ..TRIANGLE
            },
            "positions",
        );
        refused(
            Mesh {
                normals: short,
                ..TRIANGLE
            },
            "normals",
        );
        refused(
            Mesh {
                colors: short,
                ..TRIANGLE
            },
            "colors",
        );
        refused(
            Mesh {
                joints: &[0; 11],
                ..TRIANGLE
            },
            "joints",
        );
        refused(
            Mesh {
                weights: &[1.; 11],
                ..TRIANGLE
            },
            "weights",
        );
        refused(
            Mesh {
                positions: &[],
                ..TRIANGLE
            },
            "no vertices",
        );
        refused(
            Mesh {
                indices: &[0, 1],
                ..TRIANGLE
            },
            "triangles",
        );
        refused(
            Mesh {
                indices: &[],
                ..TRIANGLE
            },
            "triangles",
        );
        refused(
            Mesh {
                surface: &[0.8, 0.],
                ..TRIANGLE
            },
            "surface",
        );
        refused(
            Mesh {
                uvs: &[0.; 4],
                ..TRIANGLE
            },
            "4 uvs",
        );
        refused(
            Mesh {
                uvs: &[0., 0., 0.5, f32::INFINITY, 1., 1.],
                ..TRIANGLE
            },
            "uvs are not all finite",
        );
        Mesh {
            uvs: &[0., 0., 0.5, 1., 1., 1.],
            ..TRIANGLE
        }
        .check()
        .unwrap();
    }

    #[test]
    fn values_out_of_range_are_refused() {
        refused(
            Mesh {
                indices: &[0, 1, 3],
                ..TRIANGLE
            },
            "index 3",
        );
        refused(
            Mesh {
                bones: 1,
                ..TRIANGLE
            },
            "joint 1",
        );
        refused(
            Mesh {
                bones: 0,
                ..TRIANGLE
            },
            "0 bones",
        );
        refused(
            Mesh {
                surface: &[1.2, 0., 0.],
                ..TRIANGLE
            },
            "surface",
        );
        refused(
            Mesh {
                surface: &[f32::NAN, 0., 0.],
                ..TRIANGLE
            },
            "surface",
        );
        refused(
            Mesh {
                surface: &[0.8, 0., 2.5],
                ..TRIANGLE
            },
            "surface",
        );
        let mut positions = [0.; 9];
        positions[4] = f32::NAN;
        refused(
            Mesh {
                positions: &positions,
                ..TRIANGLE
            },
            "positions",
        );
        for bad in [[0.5, 0., 0., 0.], [2., -1., 0., 0.], [f32::NAN, 1., 0., 0.]] {
            let weights = [[1., 0., 0., 0.], bad, [1., 0., 0., 0.]].concat();
            refused(
                Mesh {
                    weights: &weights,
                    ..TRIANGLE
                },
                "vertex 1",
            );
        }
    }

    /// Where the engine draws a vertex, with the mesh and the inverse binds at
    /// the identity: the weighted sum of its joints' world matrices.
    fn drawn(mesh: &Mesh, palette: &[f32], vertex: usize) -> DVec3 {
        let bones: Vec<_> = matrices(palette, mesh.bones as usize).unwrap().collect();
        let p = DVec3::from_array(std::array::from_fn(|i| {
            f64::from(mesh.positions[vertex * 3 + i])
        }));
        let sum: DVec4 = (vertex * 4..vertex * 4 + 4)
            .map(|i| {
                let bone = bones[usize::from(mesh.joints[i])];
                bone * p.extend(1.) * f64::from(mesh.weights[i])
            })
            .sum();
        sum.truncate()
    }

    #[test]
    fn a_palette_moves_vertices_straight_to_the_world() {
        // The first bone turns x to -z, stretches it by two and goes to (10, 3, -7).
        // The second one stays at the origin, but leans x over along y.
        #[rustfmt::skip]
        let palette = [
            0., 0., -2., 0.,  0., 1., 0., 0.,  1., 0., 0., 0.,  10., 3., -7., 1.,
            1., 0., 0., 0.,  0.5, 1., 0., 0.,  0., 0., 1., 0.,  0., 0., 0., 1.,
        ];
        assert_eq!(drawn(&TRIANGLE, &palette, 0), DVec3::new(10., 3., -7.));
        // A quarter of (10, 3, -9) and three of (1, 0, 0).
        assert_eq!(drawn(&TRIANGLE, &palette, 1), DVec3::new(3.25, 0.75, -2.25));
        // Shear survives, which position, turn and scale could not express.
        assert_eq!(drawn(&TRIANGLE, &palette, 2), DVec3::new(0.5, 1., 0.));

        let exact: Vec<_> = matrices(&palette, 2).unwrap().collect();
        let numbers = exact.iter().flat_map(DMat4::to_cols_array);
        assert!(numbers.eq(palette.map(f64::from)));
    }

    #[test]
    fn palettes_that_do_not_fit_are_refused() {
        assert!(matrices(&[0.; 32], 2).is_ok());
        for len in [0, 16, 31, 33, 48] {
            assert!(matrices(&vec![0.; len], 2).is_err(), "{len} numbers");
        }
        let mut palette = [0.; 32];
        palette[20] = f32::INFINITY;
        assert!(matrices(&palette, 2).is_err());
    }

    #[test]
    fn a_missing_level_falls_back_to_the_other() {
        let mut species = Species::default();
        assert_eq!(species.get("fox", 0), Ok(None));
        species.set("fox", 1, "far fox").unwrap();
        assert_eq!(species.get("fox", 0), Ok(Some(&"far fox")));
        assert_eq!(species.get("fox", 1), Ok(Some(&"far fox")));
        assert_eq!(species.get("hare", 0), Ok(None));
        species.set("fox", 0, "near fox").unwrap();
        assert_eq!(species.get("fox", 0), Ok(Some(&"near fox")));
        assert_eq!(species.get("fox", 1), Ok(Some(&"far fox")));
        species.set("hare", 0, "near hare").unwrap();
        assert_eq!(species.get("hare", 1), Ok(Some(&"near hare")));
        assert!(species.set("fox", 2, "no fox").is_err());
        assert!(species.get("fox", 2).is_err());
    }

    #[test]
    fn a_model_replaces_the_one_before() {
        let mut species = Species::default();
        species.set("fox", 0, "old").unwrap();
        species.set("fox", 1, "far").unwrap();
        species.set("fox", 0, "new").unwrap();
        assert_eq!(species.get("fox", 0), Ok(Some(&"new")));
        assert_eq!(species.get("fox", 1), Ok(Some(&"far")));
        assert_eq!(species.count(), 2);
    }
}
