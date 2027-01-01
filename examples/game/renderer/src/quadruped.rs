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

/// Additional points of support for ground cover and contact shadows.
/// Positions and radii share the paws' local model space.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GroundContact {
    /// Slope along and across the body, seated weight and ground contact.
    pub floor: [f32; 4],
    /// The low section of the brush. Zero radius means no contact.
    pub brush: [[f32; 4]; 5],
}

/// The nearest companions in Climate. A negative rank keeps the local
/// animal first, where the camera and the vegetation expect it.
pub(crate) type Contacts = [Footing; 4];

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Footing {
    pub center: [f32; 4],
    pub guide: [f32; 4],
    pub pads: [[f32; 4]; 4],
    pub ground: GroundContact,
}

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
    fn validate(source: &str) -> naga::Module {
        let shader = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&shader)
        .unwrap();
        shader
    }

    #[test]
    fn ground_contacts_fit_between_traffic_and_lamps() {
        use super::{Contacts, Footing, GroundContact};
        use crate::grounding::{HOUSE_HEADER, LIGHT_ROWS};
        use naga::TypeInner;
        use std::mem::offset_of;

        let shader = validate(include_str!("render/climate.wgsl"));

        let layout = |name| {
            shader
                .types
                .iter()
                .find_map(|(_, ty)| match &ty.inner {
                    TypeInner::Struct { members, span } if ty.name.as_deref() == Some(name) => {
                        Some((members, *span as usize))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let (climate, bytes) = layout("Climate");
        assert!(bytes <= 64 * 1024);
        let offset = |field| {
            climate
                .iter()
                .find(|m| m.name.as_deref() == Some(field))
                .unwrap()
                .offset as usize
        };
        // Environment uploads three house bounds rows, followed by the
        // daylight fields and the packed wall and floor information. A
        // mismatch here would shift every later environmental field.
        let row = size_of::<[f32; 4]>();
        assert_eq!(
            offset("light") - offset("house"),
            HOUSE_HEADER * row,
            "house bounds"
        );
        assert_eq!(
            offset("woods") - offset("light"),
            LIGHT_ROWS * row,
            "daylight fields"
        );
        assert_eq!(offset("contacts") - offset("woods"), row, "woods header");
        assert_eq!(
            offset("companions") - offset("contacts"),
            size_of::<crate::traffic::ground::Contacts>(),
            "vehicle, person and tread contact rows"
        );
        assert_eq!(
            offset("lamps") - offset("companions"),
            size_of::<Contacts>(),
            "companion contact rows"
        );
        let (animal, stride) = layout("Footing");
        assert_eq!(stride, size_of::<Footing>());
        let offsets = [
            offset_of!(Footing, center),
            offset_of!(Footing, guide),
            offset_of!(Footing, pads),
            offset_of!(Footing, ground),
            offset_of!(Footing, ground) + offset_of!(GroundContact, brush),
        ];
        assert!(animal.iter().map(|m| m.offset as usize).eq(offsets));
    }

    #[test]
    fn shadow_and_color_share_the_bind_skeleton() {
        let source = format!(
            "struct Pose {{custom:array<vec4<f32>,16>}}; var<private> u:Pose;\n{}",
            super::skin()
        );
        validate(&source);
    }
}
