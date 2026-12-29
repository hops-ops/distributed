//! Sculpted companions. +X forward, +Y up, +Z right. Each species has its
//! own rest skeleton. The mesh builder and foot solver share the same pivots.
mod attack;
mod attention;
mod coat;
mod collar;
mod feet;
mod gait;
mod groom;
mod head;
mod mesh;
mod muzzle;
mod orbit;
mod placement;
mod tail;
mod track;
mod volume;
mod wet;

#[cfg(target_arch = "wasm32")]
pub(crate) use gait::{Motion, Pose, Stride};
use game_sim::mobpit::companion::{CAT, DOG, GOAT};
#[cfg(target_arch = "wasm32")]
pub(crate) use mesh::Animal;
#[cfg(target_arch = "wasm32")]
pub(crate) use track::Track;
#[cfg(target_arch = "wasm32")]
pub(crate) use wet::{Exposure, Spray};

#[derive(Clone, Copy)]
pub(crate) struct Breed(pub u8);

impl Breed {
    /// Model units to metres. The cat has shorter limbs as well as a smaller body.
    pub fn scale(self) -> f32 {
        match self.0 {
            CAT => 0.61,
            GOAT => 1.11,
            _ => 1.04,
        }
    }

    // Neck pivot and base of the skull. The portrait camera follows
    // the same bones as the head through grazing, sitting and pouncing.
    fn head_bind(self) -> [[f32; 2]; 2] {
        match self.0 {
            CAT => [[0.233, 0.414], [0.36, 0.606]],
            GOAT => [[0.254, 0.532], [0.412, 0.807]],
            _ => [[0.254, 0.484], [0.39, 0.716]],
        }
    }

    fn half_track(self) -> f32 {
        match self.0 {
            CAT => 0.086,
            GOAT => 0.109,
            _ => 0.102,
        }
    }

    /// Shoulder or hip, elbow or stifle, carpus or hock, and planted pad.
    fn leg(self, hind: bool) -> [[f32; 2]; 4] {
        match (self.0, hind) {
            (CAT, false) => [[0.21, 0.422], [0.187, 0.265], [0.223, 0.12], [0.245, 0.045]],
            (CAT, true) => [
                [-0.23, 0.43],
                [-0.178, 0.278],
                [-0.295, 0.136],
                [-0.267, 0.045],
            ],
            (GOAT, false) => [
                [0.229, 0.565],
                [0.205, 0.373],
                [0.244, 0.164],
                [0.255, 0.054],
            ],
            (GOAT, true) => [
                [-0.25, 0.562],
                [-0.205, 0.368],
                [-0.324, 0.193],
                [-0.303, 0.054],
            ],
            (_, false) => [
                [0.236, 0.51],
                [0.202, 0.335],
                [0.248, 0.134],
                [0.266, 0.049],
            ],
            (_, true) => [
                [-0.241, 0.488],
                [-0.186, 0.319],
                [-0.319, 0.157],
                [-0.3, 0.049],
            ],
        }
    }
}

/// Build the immutable bind skeleton from the same measurements as the
/// CPU solver. This leaves the last four of the 16 uniform rows for the
/// moving soles and expressions instead of repeating the rest pose.
pub(crate) fn skin() -> String {
    use std::fmt::Write;
    let mut source = String::from("const leg_bind = array<vec4<f32>,12>(");
    for breed in [Breed(DOG), Breed(CAT), Breed(GOAT)] {
        for hind in [false, true] {
            for [[ax, ay], [bx, by]] in breed.leg(hind).as_chunks::<2>().0 {
                write!(source, "vec4<f32>({ax:?},{ay:?},{bx:?},{by:?}),").unwrap();
            }
        }
    }
    let tracks = [Breed(DOG), Breed(CAT), Breed(GOAT)].map(Breed::half_track);
    writeln!(
        source,
        ");\nconst half_track = vec3<f32>({:?},{:?},{:?});",
        tracks[0], tracks[1], tracks[2]
    )
    .unwrap();
    source.push_str("const head_bind = array<vec4<f32>,3>(");
    for breed in [Breed(DOG), Breed(CAT), Breed(GOAT)] {
        let [[x, y], [a, b]] = breed.head_bind();
        write!(source, "vec4<f32>({x:?},{y:?},{a:?},{b:?}),").unwrap();
    }
    source.push_str(");\n");
    source.push_str("const muzzle_axis = array<vec4<f32>,3>(");
    for breed in [Breed(DOG), Breed(CAT), Breed(GOAT)] {
        let [h, d, a, b] = breed.muzzle_axis();
        write!(source, "vec4<f32>({h:?},{d:?},{a:?},{b:?}),").unwrap();
    }
    source.push_str(");\n");
    writeln!(source, "const lid_travel = {:?};", orbit::LID_TRAVEL).unwrap();
    writeln!(source, "const pause_rate = {:?};", muzzle::PAUSE_RATE).unwrap();
    source.push_str("const eye_axis = array<vec3<f32>,3>(");
    for breed in [Breed(DOG), Breed(CAT), Breed(GOAT)] {
        let [x, y, z] = breed.orbit().forward.to_array();
        write!(source, "vec3<f32>({x:?},{y:?},{z:?}),").unwrap();
    }
    source.push_str(");\n");
    source.push_str("const tag_hinge = array<vec3<f32>,3>(");
    for breed in [Breed(DOG), Breed(CAT), Breed(GOAT)] {
        let [x, y] = breed.hinge();
        let clasp = breed.clasp_height();
        write!(source, "vec3<f32>({x:?},{y:?},{clasp:?}),").unwrap();
    }
    source.push_str(");\n");
    tail::write_bind(&mut source);
    source.push_str(include_str!("render/charm.wgsl"));
    source.push_str(include_str!("render/quadruped.wgsl"));
    source
}

#[cfg(test)]
mod shader_tests {
    #[test]
    fn shadow_and_color_share_the_bind_skeleton() {
        let source = format!(
            "struct Pose {{custom:array<vec4<f32>,16>}}; var<private> u:Pose;\n{}",
            super::skin()
        );
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
