//! Momentum after a street Irish whip. The victim is once again an
//! independent walker. They keep their heading, trip and push back up.
use super::*;
use game_sim::mobpit::fight::STUMBLE_TICKS;

pub(super) struct Runout {
    heading: f32,
    stride: u8,
    pub stumble: u8,
}

impl Runout {
    pub(super) fn new(heading: f32) -> Self {
        Self {
            heading,
            stride: 0,
            stumble: 0,
        }
    }

    fn forward(&self, [x, y, z]: [f32; 3], distance: f32) -> [f32; 3] {
        [
            x + distance * self.heading.cos(),
            y + distance * self.heading.sin(),
            z,
        ]
    }

    pub(super) fn ahead(&self, from: [f32; 3]) -> [f32; 3] {
        self.forward(from, if self.stumble == 0 { 2.25 } else { 0.72 })
    }

    pub(super) fn advance(&mut self, r: &mut Resident, floor: &Footing<'_>) -> bool {
        let [x, y, _] = r.at;
        if self.stumble == 0 {
            // Reserve enough room for the rest of the braking stride and
            // the outstretched hands. The street can shorten the run.
            let [a, b, _] = self.forward(r.at, 1.85);
            if self.stride >= 26 || floor.sweep(r.at, [a, b], RADIUS).is_none() {
                self.stumble = 1;
            }
        } else {
            self.stumble += 1;
        }
        let speed = if self.stumble == 0 {
            self.stride += 1;
            (2.65 + 0.45 * f32::from(self.stride)).min(5.68)
        } else {
            // The feet skid ahead of the final hand plant.
            5.4 * (1. - f32::from(self.stumble) / 11.).max(0.)
        };
        let [a, b, _] = self.forward(r.at, speed / HZ);
        let [clear_x, clear_y, _] = self.forward(r.at, 0.84 + speed / HZ);
        if speed > 0. && floor.sweep(r.at, [clear_x, clear_y], RADIUS).is_some() {
            if let Some(next) = floor.sweep(r.at, [a, b], RADIUS) {
                r.at = next;
            }
        }
        r.face = self.heading;
        r.velocity = [(r.at[0] - x) * HZ, (r.at[1] - y) * HZ];
        self.stumble < STUMBLE_TICKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Collider;

    #[test]
    fn the_whip_uses_the_crosswalk_but_brakes_before_a_wall() {
        let room = RoomMovement::new(PitRoomContext {
            seed: rooms::DEFAULT_SEED,
            x: 20,
            y: -60,
        });
        for wall in [false, true] {
            let mut solids = room.colliders();
            if wall {
                solids.push(
                    Collider::aabb([-0.02, 4.], [0.02, 5.5], 2.).on_layers(rooms::LAYER_PIECE),
                );
            }
            let floor = Footing::new(&room, &solids, &[]);
            let mut person = Resident::new(Walk {
                x: -3.,
                y: 4.731,
                vx: 0.,
                vy: 0.,
                yaw: 0.,
            });
            let mut run = Runout::new(0.);
            let mut plants = 0;
            for _ in 0..100 {
                let before = person.at;
                let moving = run.advance(&mut person, &floor);
                assert!((0.0..=0.2).contains(&(person.at[0] - before[0])));
                assert_eq!(person.at[1], before[1]);
                if wall {
                    assert!(person.at[0] < -1., "body reached wall {:?}", person.at);
                }
                if run.stumble > 0 {
                    plants += 1;
                    if run.stumble >= 11 {
                        assert_eq!(person.at, before);
                    }
                }
                if !moving {
                    break;
                }
            }
            assert_eq!(plants, STUMBLE_TICKS);
            assert_eq!(person.velocity, [0., 0.]);
            let travel = person.at[0] + 3.;
            let expected = if wall { 1.0..2.0 } else { 5.3..5.95 };
            assert!(expected.contains(&travel), "{travel} m, wall {wall}");
        }
    }
}
