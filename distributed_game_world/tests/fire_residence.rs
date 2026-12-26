//! End-to-end timing of an ordinary burn, from actual room consumption to
//! the interpolated metre roots before culling. See the recorded seed in
//! examples/game/renderer/ports/fire-behavior.md.
#![cfg(feature = "presentation")]

use distributed_game_world::{
    combustion::{
        fireline::{Authority, Fireline, SAMPLES},
        FuelCell,
    },
    ecology::woodland::{FireView, Woodland, CELLS, GRID},
};

const SEED: u32 = 73;
const CENTRE: usize = 55;

fn replay() -> Vec<FireView> {
    let mut woods = Woodland::new(SEED, 40., |[x, y]| FuelCell {
        fuel: if (x - 2.).abs().max((y - 2.).abs()) <= 8. {
            0.85
        } else {
            0.
        },
        fuel_rate: 0.725,
        moisture: 0.17,
        elevation: 0.,
        char_threshold: 0.37,
    });
    assert!(woods.kindle([2., 2.], 1.));
    let mut view = FireView::default();
    let mut frames = Vec::new();
    let mut seen = [0u16; CELLS];
    let mut max_bytes = 0;
    let mut depleted = false;
    for tick in 0..=256 {
        if tick != 0 {
            woods.step(0.25, [4., 0.], 0., |_| -5.);
        }
        let rows: Vec<_> = woods
            .fire_patches()
            .iter()
            .map(|r| r.data.clone())
            .collect();
        assert!(view.observe(woods.fireline(), &rows));
        for p in &view.patches {
            seen[p.index as usize] |= p.reached;
        }
        max_bytes =
            max_bytes.max(rows.iter().map(String::len).sum::<usize>() + woods.fireline().len());
        if depleted && woods.front.fuel[CENTRE] < 0.003 * 0.85 {
            // A mixing tail can carry the last gas. There is no more solid
            // decomposition until a sufficiently recovered stand ignites.
            assert_eq!(woods.flux(CENTRE).unwrap().decomposed.total(), 0.);
        }
        depleted |= woods.front.fuel[CENTRE] <= 1e-6;
        frames.push(view.clone());
    }
    let reached: u32 = seen.iter().map(|s| s.count_ones()).sum();
    assert_eq!(reached, 400);
    assert!(depleted);
    assert!(woods.front.heat.iter().all(|&r| r == 0.));
    eprintln!("seed {SEED}, reached {reached} sites, max complete room {max_bytes} bytes");
    frames
}

const WIDTH: usize = GRID * 4;
fn largest_cluster(loss: &mut [u16; CELLS]) -> usize {
    let mut largest = 0;
    let mut stack = Vec::new();
    for i in 0..CELLS {
        while loss[i] != 0 {
            let j = loss[i].trailing_zeros() as usize;
            stack.push((i % GRID * 4 + j % 4, i / GRID * 4 + j / 4));
            let mut count = 0;
            while let Some((x, y)) = stack.pop() {
                if x >= WIDTH || y >= WIDTH {
                    continue;
                }
                let mask = &mut loss[x / 4 + y / 4 * GRID];
                let flag = 1 << (x % 4 + y % 4 * 4);
                if *mask & flag != 0 {
                    *mask &= !flag;
                    count += 1;
                    stack.extend([
                        (x.wrapping_sub(1), y),
                        (x + 1, y),
                        (x, y.wrapping_sub(1)),
                        (x, y + 1),
                    ]);
                }
            }
            largest = largest.max(count);
        }
    }
    largest
}

#[test]
fn ordinary_burnout_never_drops_a_whole_tile_in_one_frame() {
    let frames = replay();
    for hz in [30, 60, 120] {
        for offset in [0., 0.113] {
            let mut line = Fireline::default();
            let mut prior = [[0u16; CELLS]; 2];
            let mut peak = [0; 2];
            let mut worst = [0; 2];
            let mut cluster = [0; 2];
            let mut end = 0.;
            let dt = 1. / hz as f32;
            for n in 0..=64 * hz {
                let time = n as f32 * dt - offset;
                if time < 0. {
                    continue;
                }
                let view = &frames[(time * 4.).floor() as usize];
                let mut active = [[0u16; CELLS]; 2];
                line.begin(SEED, dt);
                for row in &view.patches {
                    let i = row.index as usize;
                    let key = [(i % GRID) as i64, (i / GRID) as i64];
                    if row.sites.iter().all(|s| s.release == 0.) && !line.has_release_history(key) {
                        continue;
                    }
                    line.observe_release(
                        key,
                        Authority {
                            tick: row.tick,
                            elapsed: time - row.tick as f32 * 0.25,
                            patch: Some(row),
                            bed: [0.; SAMPLES],
                            ground: u16::MAX,
                            char: 0.,
                            wind: [4., 0.],
                        },
                    );
                    let p = line.patch(key).unwrap();
                    for j in 0..SAMPLES {
                        let gas = p.emission(j).unwrap().release;
                        // Previous visible threshold and current draw floor.
                        for (mask, threshold) in active.iter_mut().zip([0.17, 0.0025]) {
                            if gas >= threshold {
                                mask[i] |= 1 << j;
                            }
                        }
                    }
                }
                line.finish();
                for k in 0..2 {
                    let count = active[k].iter().map(|x| x.count_ones()).sum::<u32>();
                    peak[k] = peak[k].max(count);
                    if k == 0 && count > 0 {
                        end = time
                    }
                    let mut lost = std::array::from_fn(|i| prior[k][i] & !active[k][i]);
                    let n = lost.iter().map(|x| x.count_ones()).sum::<u32>();
                    if n != 0 {
                        assert!(
                            !lost.contains(&u16::MAX),
                            "tile popped at {time} s, {hz} Hz"
                        );
                        worst[k] = worst[k].max(n);
                        cluster[k] = cluster[k].max(largest_cluster(&mut lost));
                    }
                }
                prior = active;
            }
            eprintln!("{hz} Hz, phase {offset:.3}, peak {peak:?}, max lost {worst:?}, contiguous {cluster:?}, last {end:.2} s");
            assert!(peak[0] > 40 && end > 6. && end < 60.);
            assert!(worst.iter().all(|&n| n < 16));
            assert!(cluster.iter().all(|&n| n < 8));
            assert_eq!(prior, [[0; CELLS]; 2]);
        }
    }
}
