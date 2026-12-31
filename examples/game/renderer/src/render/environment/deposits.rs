//! Retained snow and surface wetness in the streamed 5×5 window. Evaluate
//! four intervals per room in the same signed metre frame as fuel and
//! drainage. Remapping the floating origin cannot change an overlapping
//! sample. Only the two visible time slices are uploaded.
use game_sim::mobpit::{living, PitRoomContext, ROOM_SIZE};

const SIDE: usize = 21;
const COUNT: usize = SIDE * SIDE;
const PERIOD: f64 = 4.;
const POINTS_PER_ROOM: i32 = 4;
const TEMPORAL: usize = 3;
const PREFETCH: usize = 8;
const HEADER: usize = 16;
pub(super) const SIZE: usize = HEADER + 16 * COUNT.div_ceil(4);

type Cell = [u8; 2];
type Grid = [Cell; COUNT];

pub(super) struct Deposits {
    page: Option<(PitRoomContext, i64)>,
    data: Box<[Grid; TEMPORAL]>,
    prepared: usize,
    bytes: Box<[u8; SIZE]>,
}

impl Default for Deposits {
    fn default() -> Self {
        Self {
            page: None,
            data: Box::new([[[0; 2]; COUNT]; TEMPORAL]),
            prepared: 0,
            bytes: Box::new([0; SIZE]),
        }
    }
}

fn local(i: usize) -> [f32; 2] {
    [i % SIDE, i / SIDE]
        .map(|cell| (cell as i32 - SIDE as i32 / 2) as f32 * ROOM_SIZE / POINTS_PER_ROOM as f32)
}

fn sample(ctx: &PitRoomContext, epoch: i64, index: usize) -> Cell {
    let w = living::fuel_weather(ctx, local(index), epoch as f64 * PERIOD);
    [w.snow, w.wetness].map(|v| (v * 255.).round() as u8)
}

impl Deposits {
    fn load(&mut self, ctx: PitRoomContext, epoch: i64) {
        if self.page == Some((ctx, epoch)) {
            return;
        }
        if self.page == Some((ctx, epoch - 1)) {
            for i in self.prepared..COUNT {
                self.data[2][i] = sample(&ctx, epoch + 1, i);
            }
            self.data.rotate_left(1);
        } else {
            // A single room transfer can retain 17 of the 21 rows. Use
            // exact signed room offsets even out at the million-room rim.
            let previous = self
                .page
                .filter(|(old, t)| old.seed == ctx.seed && *t == epoch);
            for n in 0..2 {
                let old = self.data[n];
                for (i, value) in self.data[n].iter_mut().enumerate() {
                    let src = previous.and_then(|(owner, _)| {
                        let x = (i % SIDE) as i32 + POINTS_PER_ROOM * (ctx.x - owner.x);
                        let y = (i / SIDE) as i32 + POINTS_PER_ROOM * (ctx.y - owner.y);
                        if (0..SIDE as i32).contains(&x) && (0..SIDE as i32).contains(&y) {
                            Some(old[y as usize * SIDE + x as usize])
                        } else {
                            None
                        }
                    });
                    *value = src.unwrap_or_else(|| sample(&ctx, epoch + n as i64, i));
                }
            }
        }
        self.prepared = 0;
        self.page = Some((ctx, epoch));
        for (i, dst) in self.bytes[HEADER..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .take(COUNT)
            .enumerate()
        {
            let [snow, wet] = self.data[0][i];
            let [next_snow, next_wet] = self.data[1][i];
            dst.copy_from_slice(&[snow, wet, next_snow, next_wet]);
        }
    }

    pub(super) fn update(&mut self, live: Option<(PitRoomContext, f64)>) {
        let Some((ctx, time)) = live else {
            self.bytes[..HEADER].fill(0);
            return;
        };
        let t = time / PERIOD;
        let epoch = t.floor() as i64;
        self.load(ctx, epoch);
        // Prepare the next field incrementally rather than baking a whole
        // page on the first frame after each clock boundary.
        let end = (self.prepared + PREFETCH).min(COUNT);
        for i in self.prepared..end {
            self.data[2][i] = sample(&ctx, epoch + 2, i);
        }
        self.prepared = end;
        self.bytes[..4].copy_from_slice(&1_f32.to_le_bytes());
        self.bytes[4..8].copy_from_slice(&((t - t.floor()) as f32).to_le_bytes());
    }

    /// Snow and wetness at a place, east and north of the middle of the window (m), as
    /// `deposition` in climate.wgsl has them in the open. None without a climate.
    pub(super) fn at(&self, place: [f64; 2]) -> Option<[f32; 2]> {
        let [live, part] = [0, 4].map(|i| {
            let bytes = self.bytes[i..i + 4].try_into().expect("four bytes");
            f32::from_le_bytes(bytes)
        });
        if live < 0.5 {
            return None;
        }
        let last = (SIDE - 1) as f64;
        let [x, y] = place.map(|v| {
            let v = (v / f64::from(ROOM_SIZE) * f64::from(POINTS_PER_ROOM) + 0.5 * last)
                .clamp(0., last);
            let from = v.floor().min(last - 1.);
            (from as usize, (v - from) as f32)
        });
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        Some([0, 1].map(|k| {
            let node = |i: usize, j: usize| {
                let [now, next] =
                    [0, 1].map(|n| f32::from(self.data[n][(y.0 + j) * SIDE + x.0 + i][k]) / 255.);
                mix(now, next, part)
            };
            let row = |j: usize| mix(node(0, j), node(1, j), x.1);
            mix(row(0), row(1), y.1)
        }))
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn snow_joins_signed_rooms_and_remounts_even_during_time_page_rollovers() {
        let time = 1_798_011_322.;
        let mut map = Deposits::default();
        for (x, y) in [(-16, 16), (-88, -94), (-999_999, 999_999)] {
            let origin = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            for _ in 0..64 {
                map.update(Some((origin, time)));
            }
            assert_eq!(map.prepared, COUNT);
            let old = map.data[1];
            map.update(Some((origin, time + PERIOD)));
            assert_eq!(old, map.data[0]);
            let adjacent = PitRoomContext {
                x: x + 1,
                y: y - 1,
                ..origin
            };
            map.update(Some((adjacent, time + PERIOD)));
            let mut fresh = Deposits::default();
            fresh.update(Some((adjacent, time + PERIOD)));
            assert_eq!(map.bytes(), fresh.bytes());
            assert_eq!(map.data[0][10 * SIDE + 10], old[6 * SIDE + 14]);
            map.update(None);
            assert!(map.bytes()[..HEADER].iter().all(|b| *b == 0));
            map.update(Some((adjacent, time + PERIOD)));
            assert_eq!(map.bytes(), fresh.bytes());
        }
    }

    #[test]
    fn the_hero_stands_in_the_snow_that_the_ground_shows() {
        let mut map = Deposits::default();
        assert_eq!(map.at([0.; 2]), None);
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -16,
            y: 16,
        };
        let time = 1_798_011_322.;
        map.update(Some((ctx, time)));
        let part = (time / PERIOD).fract() as f32;
        for place in [[0., 0.], [10., -20.], [-90., 70.], [100., 100.]] {
            let own = place.map(|v| v as f32);
            let [now, next] = [0., 1.].map(|n| {
                let epoch = (time / PERIOD).floor() + n;
                let w = living::fuel_weather(&ctx, own, epoch * PERIOD);
                [w.snow, w.wetness]
            });
            let there = map.at(place).unwrap();
            for k in 0..2 {
                let lies = now[k] + (next[k] - now[k]) * part;
                assert!((there[k] - lies).abs() < 0.005, "{place:?}: {there:?}");
            }
        }
        let [a, b, half] = [0., 10., 5.].map(|x| map.at([x, 0.]).unwrap()[0]);
        assert!((0.5 * (a + b) - half).abs() < 1e-5);
        assert_eq!(map.at([1e6, 0.]), map.at([100., 0.]), "none beyond its end");
        map.update(None);
        assert_eq!(map.at([0.; 2]), None);
    }

    #[test]
    fn packed_samples_distinguish_snowbound_and_dry_fuel_during_a_lull() {
        let mut map = Deposits::default();
        assert_eq!(SIZE, 16 + 111 * 16);
        for (x, y, bound) in [(-16, 16, true), (-88, -94, false)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            map.update(Some((ctx, 1_798_011_322.)));
            let mid = HEADER + 4 * (COUNT / 2);
            let samples = &map.bytes()[mid..mid + 4];
            assert_eq!(samples[0] >= 130, bound);
            assert_eq!(samples[2] >= 130, bound);
        }
    }
}
