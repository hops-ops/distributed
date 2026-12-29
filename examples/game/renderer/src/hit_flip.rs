//! Playback windows and packing for the TsubuNova combat flipbooks.
//! The GPU pass lives in `render/hits.rs`. This module stays host-testable.

/// Hard cap so a room full of simultaneous hits stays one cheap draw.
pub const CAP: usize = 24;
/// Atlas layout of every committed sheet.
pub const TILE: u32 = 128;
pub const GRID: u32 = 8;
pub const FRAMES: u32 = 64;
pub const SHEETS: u32 = 2;
/// Bytes per instance written to the storage buffer.
pub const RECORD: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub first: u32,
    pub last: u32,
    pub seconds: f32,
    pub size: f32,
}

/// Order matches the packed atlas layers and the client's sheet indices.
pub const LOOKS: [Sheet; SHEETS as usize] = [
    Sheet {
        first: 24,
        last: 29,
        seconds: 0.34,
        size: 0.78,
    },
    Sheet {
        first: 14,
        last: 36,
        seconds: 0.36,
        size: 0.88,
    },
];

#[derive(Clone, Copy, Debug)]
pub struct Burst {
    pub id_hash: u32,
    pub origin: [f32; 3],
    pub sheet: u32,
    pub age: f32,
    pub size: f32,
    pub distance: f32,
}

impl Burst {
    pub fn frame(self) -> f32 {
        let look = LOOKS[self.sheet.min(SHEETS - 1) as usize];
        let span = (look.last.saturating_sub(look.first)).max(1) as f32;
        look.first as f32 + (self.age.clamp(0., 1.) * span).round()
    }
}

/// A vertical cylinder the card must not be pulled through.
#[derive(Clone, Copy, Debug)]
pub struct Solid {
    pub x: f32,
    pub z: f32,
    pub r: f32,
}

/// Pull a card toward the eye so the victim mesh does not swallow it.
/// Walls and bodies closer than the biased point still win the depth test.
pub fn clear_of_body(origin: [f32; 3], eye: [f32; 3], clearance: f32) -> [f32; 3] {
    let delta = [eye[0] - origin[0], eye[1] - origin[1], eye[2] - origin[2]];
    let dist = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if dist <= clearance || dist < 1e-4 {
        return origin;
    }
    let step = clearance / dist;
    [
        origin[0] + delta[0] * step,
        origin[1] + delta[1] * step,
        origin[2] + delta[2] * step,
    ]
}

/// Metres toward the camera. A brute is a 1.5 m box, so the card has to
/// clear more than a grunt before depth testing stops swallowing it.
pub const BODY_CLEARANCE: f32 = 1.15;

/// Stop a pulled card on the hit side of any cylinder the pull would cross.
/// The card is a camera-facing plane, so its centre has to stay behind the
/// wall or the whole slash draws on top of it.
pub fn stop_before_solids(origin: [f32; 3], pulled: [f32; 3], solids: &[Solid]) -> [f32; 3] {
    let dx = pulled[0] - origin[0];
    let dz = pulled[2] - origin[2];
    let span = (dx * dx + dz * dz).sqrt();
    if span < 1e-4 {
        return pulled;
    }
    let mut limit = 1.0f32;
    for solid in solids {
        let ox = origin[0] - solid.x;
        let oz = origin[2] - solid.z;
        let radius = solid.r.max(0.05);
        let inside = ox * ox + oz * oz < radius * radius;
        if inside {
            return origin;
        }
        let a = dx * dx + dz * dz;
        let b = 2.0 * (ox * dx + oz * dz);
        let c = ox * ox + oz * oz - radius * radius;
        let disc = b * b - 4.0 * a * c;
        if disc < 0.0 {
            continue;
        }
        let hit = (-b - disc.sqrt()) / (2.0 * a);
        if hit > 0.0 && hit < limit {
            limit = hit;
        }
    }
    if limit >= 1.0 {
        return pulled;
    }
    let back = (0.08 / span).min(limit);
    let t = (limit - back).max(0.0);
    [
        origin[0] + (pulled[0] - origin[0]) * t,
        origin[1] + (pulled[1] - origin[1]) * t,
        origin[2] + (pulled[2] - origin[2]) * t,
    ]
}

/// Keep the nearest `CAP` bursts. Ties keep the earlier id so a burst does
/// not flicker between frames.
pub fn retain(bursts: &mut Vec<Burst>) {
    if bursts.len() <= CAP {
        bursts.sort_by(|a, b| {
            b.distance
                .total_cmp(&a.distance)
                .then(a.id_hash.cmp(&b.id_hash))
        });
        return;
    }
    bursts.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.id_hash.cmp(&b.id_hash))
    });
    bursts.truncate(CAP);
    bursts.sort_by(|a, b| {
        b.distance
            .total_cmp(&a.distance)
            .then(a.id_hash.cmp(&b.id_hash))
    });
}

pub fn pack(burst: Burst) -> [f32; 8] {
    [
        burst.origin[0],
        burst.origin[1],
        burst.origin[2],
        burst.age.clamp(0., 1.),
        burst.sheet.min(SHEETS - 1) as f32,
        burst.frame(),
        burst.size,
        1.,
    ]
}

pub fn hash_id(id: &str) -> u32 {
    id.bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_stays_inside_the_sheet_window() {
        let burst = Burst {
            id_hash: 1,
            origin: [0.; 3],
            sheet: 0,
            age: 0.5,
            size: 1.,
            distance: 1.,
        };
        let frame = burst.frame();
        assert!(frame >= LOOKS[0].first as f32 && frame <= LOOKS[0].last as f32);
        assert_eq!(Burst { age: 0., ..burst }.frame(), LOOKS[0].first as f32);
        assert_eq!(Burst { age: 1., ..burst }.frame(), LOOKS[0].last as f32);
        assert_eq!(Burst { age: 0.1, ..burst }.frame(), 25.);
        assert_eq!(frame.fract(), 0.);
    }

    #[test]
    fn retain_keeps_the_nearest_bursts_and_sorts_them_back_to_front() {
        let mut bursts: Vec<_> = (0..30)
            .map(|i| Burst {
                id_hash: i,
                origin: [0.; 3],
                sheet: 0,
                age: 0.2,
                size: 1.,
                distance: i as f32,
            })
            .collect();
        retain(&mut bursts);
        assert_eq!(bursts.len(), CAP);
        assert!(bursts.windows(2).all(|w| w[0].distance >= w[1].distance));
        assert_eq!(bursts.last().unwrap().distance, 0.);
        assert_eq!(bursts.first().unwrap().distance, (CAP - 1) as f32);
    }

    #[test]
    fn atlas_layout_matches_the_committed_sheets() {
        assert_eq!(TILE * GRID, 1024);
        assert_eq!(FRAMES, GRID * GRID);
        assert_eq!(LOOKS.len() as u32, SHEETS);
        assert_eq!(RECORD, 32);
        assert_eq!(hash_id("hit"), hash_id("hit"));
        assert_ne!(hash_id("a"), hash_id("b"));
        let cleared = clear_of_body([0., 0., 0.], [0., 0., 4.], BODY_CLEARANCE);
        assert!((cleared[2] - BODY_CLEARANCE).abs() < 1e-5);
        assert_eq!(cleared[0], 0.);
        assert_eq!(
            clear_of_body([1., 2., 3.], [1., 2., 3.2], BODY_CLEARANCE),
            [1., 2., 3.]
        );
        let pillar = [Solid {
            x: 0.,
            z: 0.6,
            r: 0.4,
        }];
        let stopped = stop_before_solids([0., 1., 0.], [0., 1., 1.15], &pillar);
        assert!(
            stopped[2] < 0.2,
            "card crossed the pillar at {}",
            stopped[2]
        );
        assert_eq!(
            stop_before_solids([0., 1., 0.], [0., 1., 1.15], &[]),
            [0., 1., 1.15]
        );
        for look in LOOKS {
            assert!(look.first < look.last && look.last < FRAMES);
            assert!(look.seconds > 0.2 && look.seconds < 0.7);
            assert!(look.size >= 0.7 && look.size <= 1.0);
        }
        // Volcanic Blow still shows a preview dummy through frame 22,
        // and the preview ring returns on frames 31–32.
        assert!(LOOKS[0].first >= 24);
        assert!(LOOKS[0].last <= 29);
        let atlas = include_bytes!("../hits/atlas.webp");
        assert!(atlas.len() < 250_000);
        assert_eq!(&atlas[..4], b"RIFF");
    }

    #[test]
    fn pack_writes_origin_age_sheet_and_frame() {
        let packed = pack(Burst {
            id_hash: 7,
            origin: [1., 2., 3.],
            sheet: 1,
            age: 0.,
            size: 1.20,
            distance: 4.,
        });
        assert_eq!(&packed[..3], &[1., 2., 3.]);
        assert_eq!(packed[4], 1.);
        assert_eq!(packed[5], LOOKS[1].first as f32);
        assert_eq!(packed[6], 1.20);
    }

    #[test]
    fn hit_shader_parses_with_instance_index() {
        let source = include_str!("render/hits.wgsl");
        let hooks = String::from(
            r#"
            var<private> vertex_instance_index: u32;
            struct VertexOut {
                uv: vec2<f32>,
                view_position: vec3<f32>,
                instance_index: u32,
            }
            struct Uniforms { view: mat4x4<f32>, camera: vec4<f32> }
            @group(0) @binding(0) var<uniform> u: Uniforms;
            "#,
        ) + source;
        let shader = naga::front::wgsl::parse_str(&hooks)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&hooks)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&hooks)));
    }
}
