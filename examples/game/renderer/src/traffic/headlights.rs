//! Actor sync supplies a pose. The frame's masonry determines the beam.
use super::presentation::street_clearance;
use crate::architecture::city::Lamp;
use distributed_game_three::cluster::{LocalLight, Shape};
use game_sim::mobpit::city::{CitySolid, Damage};
use game_sim::mobpit::ROOM_SIZE;
use glam::{DQuat, DVec3};

pub(crate) struct Headlight {
    pub at: DVec3,
    pub turn: DQuat,
    pub half: f32,
    pub power: f32,
}

impl Headlight {
    /// Keep the widest of three rays, including the pitch and roll of the
    /// chassis. Pass narrow posts but stop at the first wall on each ray.
    pub fn cast<'a>(
        &self,
        (rx, ry): (i32, i32),
        blocks: impl IntoIterator<Item = ((i32, i32), &'a [CitySolid], &'a Damage)>,
    ) -> Lamp {
        const FAR: f64 = 34.;
        // An adjacent car can shine into the next block beyond it. Cull
        // against each ray's horizontal span, including the 22 cm wall
        // expansion in street_clearance, independently of the viewer.
        const HALF: f32 = ROOM_SIZE * 0.5 + 0.25;
        let point = |v: DVec3| [v.x as f32, -v.z as f32, v.y as f32];
        let rays =
            [-0.13, 0., 0.13].map(|side| point((self.turn * DVec3::new(1., 0., side)) * FAR));
        let mut limits = [1_f32; 3];
        for ((x, y), walls, damage) in blocks {
            if walls.is_empty() {
                continue;
            }
            let base = DVec3::new(f64::from(x - rx), 0., f64::from(ry - y)) * f64::from(ROOM_SIZE);
            let from = point(self.at - base);
            for (limit, delta) in limits.iter_mut().zip(rays) {
                if (0..2).any(|i| {
                    let end = from[i] + delta[i];
                    from[i].min(end) > HALF || from[i].max(end) < -HALF
                }) {
                    continue;
                }
                let wide = walls
                    .iter()
                    .filter(|w| (w.x1 - w.x0).max(w.y1 - w.y0) > 0.8);
                *limit = (*limit).min(street_clearance(from, delta, wide, damage));
            }
        }
        let free = limits.into_iter().fold(0., f32::max) * FAR as f32 + 0.3;
        let ahead = self.turn * DVec3::X;
        let flat = ahead.x.hypot(ahead.z).max(1e-6);
        Lamp {
            at: self.at.as_vec3().to_array(),
            out: [ahead.x / flat, ahead.z / flat].map(|v| v as f32),
            half: [self.half, -free],
            power: self.power,
        }
    }
}

/// The surface shader softens the last 60 cm of the beam. The end of
/// that ramp also limits its contribution to mist and nearby probes.
pub(crate) fn spot(lamp: Lamp, layers: u32) -> LocalLight {
    let [x, z] = lamp.out;
    LocalLight {
        position: lamp.at,
        power: [1., 0.89, 0.70].map(|c| c * lamp.power),
        range: 36.,
        air_range: (-lamp.half[1] + 0.6).min(36.),
        layers,
        shape: Shape::Spot {
            direction: [x, 0., z],
            inner: 0.98,
            outer: 0.75,
        },
        custom: lamp.half,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_three::render::probes::{Access, Emitter, Field};

    #[test]
    fn beams_and_probes_follow_each_visible_wall_across_a_handoff() {
        let wall = |x| CitySolid {
            x0: x,
            x1: x + 0.25,
            y0: 6.,
            y1: 12.,
            base: 0.,
            top: 3.,
            member: 0,
        };
        let post = CitySolid {
            y0: 8.8,
            y1: 9.2,
            member: 1,
            ..wall(18.25)
        };
        // One side ray still clears this jamb after the first breach.
        let jamb = CitySolid {
            y0: 9.15,
            member: 2,
            ..wall(19.5)
        };
        let here = [post, wall(19.), jamb];
        let east = [wall(-18.)];
        let mut lamp = Headlight {
            at: DVec3::new(17.5, 2., -9.),
            turn: DQuat::IDENTITY,
            half: 0.15,
            power: 300.,
        };
        let intact = Damage::default();
        let breached = Damage::read(&[3]);
        let mut origin = DVec3::ZERO;
        let mut field = Field::default();
        // Both damage reports arrive after the last vehicle pose. The
        // nearby wall swaps immediately. The next one waits for budget.
        // The east wall starts two rooms from focus. Neither a diagonal
        // nor an eastward crossing should change its reach before the swap.
        for (first, second, (rx, ry), free, lit) in [
            (&intact, &intact, (-1, -1), 1.58, 0),
            (&breached, &intact, (-1, -1), 4.58, 1),
            (&breached, &intact, (0, 0), 4.58, 1),
            (&breached, &intact, (1, 0), 4.58, 1),
            (&breached, &breached, (1, 0), 34.3, 2),
        ] {
            let base = DVec3::new(f64::from(rx), 0., -f64::from(ry)) * f64::from(ROOM_SIZE);
            lamp.at += origin - base;
            origin = base;
            let blocks = [
                ((0, 0), here.as_slice(), first),
                ((1, 0), east.as_slice(), second),
            ];
            let beam = spot(lamp.cast((rx, ry), blocks), 1);
            let Shape::Spot { direction, .. } = beam.shape else {
                panic!("expected a headlamp")
            };
            assert!((-beam.custom[1] - free).abs() < 1e-4);
            let radius = beam.range.min(beam.air_range);
            assert!((radius - (free + 0.6)).abs() < 1e-4);

            // Only two receiving probes, one just beyond each wall.
            let source = Emitter {
                point: (origin + DVec3::from_array(beam.position.map(f64::from))).to_array(),
                power: beam.power,
                normal: direction,
                radius,
            };
            assert!(field.refresh(
                [21., 2., -9.],
                |p| if p == [21., 2., -9.] || p == [24., 2., -9.] {
                    Access::Sky(1.)
                } else {
                    Access::Solid
                },
                [source],
            ));
            assert_eq!(field.stats().illuminated, lit);
        }
    }
}
