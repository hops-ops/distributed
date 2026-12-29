//! Orthographic visibility from a fixed afternoon sun. For each covered
//! cell, store the topmost intersection of that shaft of sunlight with
//! the room's cover and the amount of sky blocked at the floor.
//! Generated once, only for the selected practice floor.
use super::*;
pub const SLOPE: [f32; 2] = [0.82, 0.55];
const SCALE: f32 = 16.;
const WEST: f32 = -24.;
const SOUTH: f32 = -24.;
const WIDTH: usize = 768;
// Keep one f32 per sample. The integer is height in 1/1024 m increments,
// the fraction is the local occlusion. Even the tallest mast leaves ten
// fractional bits. The paired decode lives in training.wgsl.
const PRECISION: f32 = 1024.;

struct Sun {
    depth: Vec<f32>,
    rows: usize,
}
impl Sun {
    fn capture(b: yard::Block, depth: &mut [f32], rows: usize) {
        let low = [b.x - b.w * 0.5, b.y - b.d * 0.5];
        let high = [b.x + b.w * 0.5, b.y + b.d * 0.5];
        let bottom = b.z - FLOOR;
        let top = bottom + b.h;
        // The ray from [x,0,y] to the sun travels west and south.
        let lo =
            |v: f32, min: f32, s: f32| ((v + s * bottom - min) * SCALE).floor().max(0.) as usize;
        let hi = |v: f32, min: f32, s: f32| ((v + s * top - min) * SCALE).ceil().max(0.) as usize;
        let columns = lo(low[0], WEST, SLOPE[0])..hi(high[0], WEST, SLOPE[0]).min(WIDTH);
        for row in lo(low[1], SOUTH, SLOPE[1])..hi(high[1], SOUTH, SLOPE[1]).min(rows) {
            let y = (row as f32 + 0.5) / SCALE + SOUTH;
            let entry = bottom.max((y - high[1]) / SLOPE[1]);
            let exit = top.min((y - low[1]) / SLOPE[1]);
            for col in columns.clone() {
                let x = (col as f32 + 0.5) / SCALE + WEST;
                let near = entry.max((x - high[0]) / SLOPE[0]);
                let far = exit.min((x - low[0]) / SLOPE[0]);
                if near < far {
                    let cell = &mut depth[row * WIDTH + col];
                    *cell = cell.max((far * PRECISION).round());
                }
            }
        }
    }

    // Ambient light also falls off on the sunny side of an obstacle.
    // Bake a short skirt at ground level, independent of sun direction.
    fn contact(b: yard::Block, depth: &mut [f32], rows: usize) {
        if b.z > FLOOR + 0.01 {
            return;
        }
        let reach = (b.h * 0.48).clamp(0.2, 0.86);
        let span = |v: f32, radius: f32, limit: usize| {
            ((v - radius - reach) * SCALE).floor().max(0.) as usize
                ..(((v + radius + reach) * SCALE).ceil() as usize).min(limit)
        };
        let (x, y) = (b.x - WEST, b.y - SOUTH);
        let columns = span(x, b.w * 0.5, WIDTH);
        for row in span(y, b.d * 0.5, rows) {
            let dy = (((row as f32 + 0.5) / SCALE - y).abs() - b.d * 0.5).max(0.);
            for col in columns.clone() {
                let dx = (((col as f32 + 0.5) / SCALE - x).abs() - b.w * 0.5).max(0.);
                let f = (1. - (dx * dx + dy * dy).sqrt() / reach).max(0.);
                let cell = &mut depth[row * WIDTH + col];
                *cell = cell.max(cell.floor() + 0.68 * f * f);
            }
        }
    }
    fn for_room(room: (i32, i32)) -> Self {
        let rows = if room == yard::RANGE { 2048 } else { WIDTH };
        let mut depth = vec![0.; WIDTH * rows];
        for b in casters(room) {
            Self::capture(b, &mut depth, rows);
        }
        for b in yard::obstacles(room) {
            Self::contact(b, &mut depth, rows);
        }
        Self { depth, rows }
    }
}

fn casters(room: (i32, i32)) -> impl Iterator<Item = yard::Block> {
    // Only the silhouettes important at ground level. These volumes
    // affect light, never collision or a player's line of fire.
    let beam = |[x, y, bottom]: [f32; 3], [w, d, h]: [f32; 3]| yard::Block {
        x,
        y,
        z: FLOOR + bottom,
        w,
        d,
        h,
        kind: yard::BAFFLE,
        thickness: 0,
        material: 1,
    };
    let roof = beam([0., range::FIRING_Y - 0.98, 3.765], [21., 6.2, 0.17]);
    let masts = lane::masts().flat_map(move |(x, y, h)| {
        [
            beam([x, y, 0.], [0.17, 0.17, h]),
            beam([x, y, h - 0.09], [2.34, 0.22, 0.98]),
        ]
    });
    let markers = lane::markers().flat_map(move |(x, y, distance, scale)| {
        [
            beam([x, y + 0.4, 0.], [0.113, 0.12, 3.52]),
            beam(
                [
                    lane::sign_x(x, distance, scale),
                    y + 0.31,
                    2.85 - 0.135 * scale,
                ],
                [lane::sign_width(distance, scale), 0.09, scale * 1.37],
            ),
        ]
    });
    let lighting = std::iter::once(roof).chain(masts).chain(markers);
    yard::obstacles(room).chain(
        (room == yard::RANGE)
            .then_some(lighting)
            .into_iter()
            .flatten(),
    )
}

/// A bar above the head can clear a wall that conceals the whole body.
/// Only show damage if the line to the torso is clear. This is a finite
/// segment in room coordinates, including a camera parallel to a slab.
pub fn visible(room: (i32, i32), eye: Point, torso: Point) -> bool {
    !yard::obstacles(room).any(|b| {
        let center = [b.x, b.y, b.z + b.h * 0.5];
        let sizes = [b.w, b.d, b.h];
        let (mut enter, mut exit) = (0_f32, 1_f32);
        for i in 0..3 {
            let d = torso[i] - eye[i];
            let gap = center[i] - eye[i];
            let half = sizes[i] * 0.5;
            if d.abs() < 1e-6 {
                if gap.abs() > half {
                    return false;
                }
            } else {
                let t = gap / d;
                let r = half / d.abs();
                enter = enter.max(t - r);
                exit = exit.min(t + r);
            }
        }
        exit >= enter
    })
}

/// The weapon has its own projection. Evaluate two sun rays against the
/// casters in room metres instead of keeping a second copy of the map.
/// Soften the transition over the width of the hand at the edge of shade.
pub fn sunlight(room: (i32, i32), probes: [[f32; 3]; 2]) -> [f32; 2] {
    let mut light = [1_f32; 2];
    for b in casters(room) {
        for (amount, [x, y, z]) in light.iter_mut().zip(probes) {
            let dx = x - b.x;
            let dy = y - b.y;
            let enter = (b.z - z)
                .max(0.)
                .max((dx - 0.5 * b.w) / SLOPE[0])
                .max((dy - 0.5 * b.d) / SLOPE[1]);
            let exit = (b.z + b.h - z)
                .min((dx + 0.5 * b.w) / SLOPE[0])
                .min((dy + 0.5 * b.d) / SLOPE[1]);
            *amount = amount.min((0.5 + (enter - exit) * 4.).max(0.));
        }
    }
    light
}

pub fn field(room: (i32, i32)) -> Vec<f32> {
    let light = Sun::for_room(room);
    let mut packed = Vec::with_capacity(8 + light.depth.len());
    packed.extend([
        WEST,
        SOUTH,
        SCALE,
        FLOOR,
        SLOPE[0],
        SLOPE[1],
        WIDTH as f32,
        light.rows as f32,
    ]);
    packed.extend(light.depth);
    // The silver plates sample the static yard only. Reuse the collision
    // bounds and draw colors, so reflections never reveal a hidden player.
    // The last word before the bounds is the record count (9 floats each).
    let start = packed.len();
    packed.push(0.);
    if room == yard::ROOM {
        for b in yard::obstacles(room).filter(|b| b.kind != yard::MIRROR) {
            packed.extend([b.x - b.w * 0.5, b.z, b.y - b.d * 0.5]);
            packed.extend([b.x + b.w * 0.5, b.z + b.h, b.y + b.d * 0.5]);
            packed.extend(pigment(b));
            packed[start] += 1.;
        }
    }
    packed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_damage_meter_cannot_advertise_someone_behind_cover() {
        let z = FLOOR + 1.35;
        for (from, to, clear) in [
            ([-15., 0., z], [15., 0., z], false),
            ([15., 0., z], [-15., 0., z], false),
            ([-15., 0., z], [-13., 0., z], true),
            ([-15., 0., z + 6.], [15., 0., z + 6.], true),
        ] {
            assert_eq!(visible(yard::ROOM, from, to), clear);
        }
    }
    #[test]
    fn shadow_is_cast_downrange_from_cover_and_does_not_reach_the_far_target() {
        let yard = field(yard::ROOM);
        let at = |map: &[f32], x: f32, y: f32| {
            map[8 + ((y - SOUTH) * SCALE) as usize * WIDTH + ((x - WEST) * SCALE) as usize]
        };
        assert!((at(&yard, 2.1, 1.).floor() / PRECISION - 2.7).abs() < 0.001);
        // The same texel carries a soft contact on the unshadowed side.
        let edge = at(&yard, -0.8, 1.);
        assert_eq!(edge.floor(), 0.);
        assert!(edge.fract() > at(&yard, -1.1, 1.).fract());
        assert!(at(&yard, -1.1, 1.).fract() > 0.);
        assert_eq!(at(&yard, -2., 1.), 0.);
        let range = field(yard::RANGE);
        assert!(at(&range, 0., -14.).floor() / PRECISION > 3.8);
        assert!(at(&range, 0., 84.) == 0.);
    }
    #[test]
    fn the_barrel_can_emerge_from_the_shadow_of_the_range_roof() {
        let z = FLOOR + 1.36;
        let edge = range::FIRING_Y - 0.98 + 3.1 + SLOPE[1] * (FLOOR + 3.935 - z);
        let sample = |dy| [0., edge + dy, z];
        assert_eq!(
            sunlight(yard::RANGE, [sample(-0.3), sample(0.28)]),
            [0., 1.]
        );
        let [middle, above] = sunlight(yard::RANGE, [sample(0.), [0., edge, FLOOR + 4.2]]);
        assert!((middle - 0.5).abs() < 0.001);
        assert_eq!(above, 1.);
    }
    #[test]
    fn plates_reflect_only_the_static_cover_in_the_yard() {
        let map = field(yard::ROOM);
        let end = 8 + WIDTH * WIDTH;
        let boxes = &map[end + 1..];
        let solids: Vec<_> = yard::obstacles(yard::ROOM)
            .filter(|b| b.kind != yard::MIRROR)
            .collect();
        assert_eq!(map[end], solids.len() as f32);
        assert_eq!(boxes.len(), solids.len() * 9);
        for (data, b) in boxes.as_chunks::<9>().0.iter().zip(solids) {
            assert_eq!(data[3] - data[0], (b.x + b.w * 0.5) - (b.x - b.w * 0.5));
            assert!(data[4] > data[1] && data[5] > data[2]);
            assert_eq!(&data[6..], &pigment(b));
        }
        assert_eq!(field(yard::RANGE).last(), Some(&0.));
    }
}
