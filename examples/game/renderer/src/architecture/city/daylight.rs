//! The light in a storey of the city, at the places where `cavern.wgsl` looks for
//! that of a house (`masonry::daylight`): by day what comes in through windows and
//! holes, in the evening that of its lanterns. Nothing in there keeps it out.
use super::Lamp;
use distributed_game_world::masonry::{
    daylight::{ALL, GLOW, PLACES, WALLS},
    V3,
};

/// How much light goes on from wall to wall, for each part that comes in.
const BACK: f32 = 0.7;

/// `apart` in `Daylight`: no wall stands between two places.
const OPEN: f32 = 2.;

/// What `shines` in the box of a storey from `lo` to `hi`: x, y and then upward.
pub(crate) fn light([lo, hi]: [V3; 2], shines: &[Lamp]) -> Vec<[f32; 4]> {
    let along =
        |k: usize, i: usize, all: usize| lo[k] + (hi[k] - lo[k]) * (i as f32 + 0.5) / all as f32;
    let here: Vec<(V3, &Lamp)> = shines
        .iter()
        .map(|l| ([l.at[0], l.at[2], l.at[1]], l))
        .filter(|(at, _)| (0..3).all(|k| (lo[k] - 0.1..hi[k] + 0.1).contains(&at[k])))
        .collect();
    let mut grids = [[[0.; 4]; ALL]; 2];
    for &(at, lamp) in &here {
        let hole = lamp.out != [0.; 2];
        // Of a tall window one sees the sky in its upper part, and the street below.
        let parts = if hole {
            (lamp.half[1] / lamp.half[0]).ceil()
        } else {
            1.
        };
        for (i, light) in grids[usize::from(!hole)].iter_mut().enumerate() {
            let place = [
                along(0, i % PLACES[0], PLACES[0]),
                along(1, i / PLACES[0] % PLACES[1], PLACES[1]),
                along(2, i / (PLACES[0] * PLACES[1]), PLACES[2]),
            ];
            for part in 0..parts as usize {
                let mut way: V3 = std::array::from_fn(|k| at[k] - place[k]);
                way[2] += lamp.half[1] * ((2 * part + 1) as f32 / parts - 1.);
                let far = way.iter().map(|v| v * v).sum::<f32>().max(0.3);
                let ray = way.map(|v| v / far.sqrt());
                let much = if hole {
                    let open = lamp.power / parts;
                    let facing = (ray[0] * lamp.out[0] + ray[1] * lamp.out[1]).max(0.);
                    let outside = 0.25 + 0.75 * (0.5 + 3. * ray[2]).clamp(0., 1.);
                    outside * open * facing / (4. * std::f32::consts::PI * far + 2. * open)
                } else {
                    lamp.power / far
                };
                add(light, much, ray);
            }
        }
    }
    for grid in &mut grids {
        // Most of what goes on comes from the floor, so the ceiling gets it.
        let mean = grid.iter().map(|l| l[0]).sum::<f32>() / ALL as f32;
        grid.iter_mut()
            .for_each(|l| add(l, BACK * mean, [0., 0., -0.35]));
    }
    // The eye gets used to how bright a room is by day.
    let mean = grids[0].iter().map(|l| l[0]).sum::<f32>() / ALL as f32;
    grids[0]
        .iter_mut()
        .flatten()
        .for_each(|v| *v /= mean.max(0.008));
    let open = |i: usize| {
        let (side, on) = (i / (WALLS[0] * WALLS[1]), i % (WALLS[0] * WALLS[1]));
        let (k, sign) = (side / 2, if side % 2 == 0 { -1. } else { 1. });
        let u = along(1 - k, on % WALLS[0], WALLS[0]);
        let h = along(2, on / WALLS[0], WALLS[1]);
        let there = here.iter().any(|(at, l)| {
            l.out[k] * sign > 0.5
                && (u - at[1 - k]).abs() < l.half[0]
                && (h - at[2]).abs() < l.half[1]
        });
        f32::from(u8::from(there))
    };
    let walls = (0..WALLS[0] * WALLS[1]).map(|row| std::array::from_fn(|i| open(4 * row + i)));
    grids
        .into_iter()
        .flatten()
        // What falls out of its windows is in the local light grid.
        .chain(std::iter::repeat_n([0.; 4], GLOW * GLOW / 4))
        .chain(walls)
        .chain(std::iter::repeat_n([OPEN; 4], ALL / 2))
        // Patches of sun are not looked for.
        .chain(std::iter::repeat_n([0.; 4], ALL))
        .collect()
}

fn add(light: &mut [f32; 4], much: f32, ray: V3) {
    light[0] += much;
    (0..3).for_each(|k| light[k + 1] += much * ray[k]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::masonry::daylight::falls;

    #[test]
    fn a_room_is_bright_at_its_window_and_around_its_lantern() {
        let room = [[-5., -5., 0.], [5., 5., 3.]];
        let window = Lamp {
            at: [5., 1.5, 0.],
            out: [1., 0.],
            half: [0.7, 1.2],
            power: 3.4,
        };
        let lantern = Lamp {
            at: [0., 2., 0.],
            out: [0.; 2],
            half: [0.1; 2],
            power: 1.,
        };
        let upstairs = Lamp {
            at: [-5., 4.5, 0.],
            out: [-1., 0.],
            ..window
        };
        let light = light(room, &[window, lantern, upstairs]);
        let [west, middle, east] = [0, 5, 9].map(|x| x + 10 * (5 + 10 * 2));
        assert!(light[east][0] > 3. * light[west][0]);
        let [toward, away] = [1., -1.].map(|x| falls(&light[east], [x, 0., 0.]));
        assert!(toward > 2. * away, "{toward} {away}");
        assert!(light[ALL + middle][0] > 3. * light[ALL + east][0]);
        // Only the wall in the east has a window.
        let walls = light[2 * ALL + GLOW * GLOW / 4..].as_flattened();
        let open = |side: usize| {
            let all = WALLS[0] * WALLS[1];
            walls[side * all..][..all].iter().sum::<f32>() / all as f32
        };
        assert!((0.08..0.15).contains(&open(1)), "{}", open(1));
        assert_eq!([0, 2, 3].map(open), [0.; 3]);
    }
}
