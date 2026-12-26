//! A mob drawn as a person. A room replicates where a mob is and how far
//! its wind-up has come. A player's body wants what a player's row says: a
//! velocity to walk with and a cut that lands when the wind-up ends.

/// What the room says of a raider this frame.
pub(crate) struct Seen {
    /// World position on the floor (m).
    pub at: [f32; 2],
    /// It is winding up a blow.
    pub winding: bool,
    /// How far the wind-up has come, 0..=255.
    pub tele: f64,
}

/// What its body is told.
#[derive(Debug, PartialEq)]
pub(crate) struct Shown {
    pub velocity: [f32; 2],
    /// A player's swing counter: 6 when a cut begins, down to 0.
    pub swing: u8,
    /// Which cut of the combo, 1..=3, while it swings.
    pub combo: u8,
}

#[derive(Default)]
pub(crate) struct Raider {
    at: Option<[f32; 2]>,
    velocity: [f32; 2],
    /// The last wind-up progress seen, and how fast it rises (per second).
    tele: f64,
    rate: f64,
    /// This wind-up's cut has begun.
    cut: bool,
    combo: u8,
    swing: f32,
}

impl Raider {
    pub(crate) fn drive(&mut self, seen: Seen, dt: f32) -> Shown {
        if let (Some(last), true) = (self.at, dt > 0.) {
            let step = [seen.at[0] - last[0], seen.at[1] - last[1]];
            // A spawn or a doorway is not a sprint.
            let speed = if step[0].hypot(step[1]) > 12. * dt + 0.5 {
                [0.; 2]
            } else {
                step.map(|d| d / dt)
            };
            let ease = 1. - (-dt * 12.).exp();
            for (v, s) in self.velocity.iter_mut().zip(speed) {
                *v += (s - *v) * ease;
            }
        }
        self.at = Some(seen.at);
        if seen.winding && dt > 0. && seen.tele > self.tele {
            self.rate = (seen.tele - self.tele) / f64::from(dt);
        }
        if !seen.winding {
            (self.cut, self.rate) = (false, 0.);
        } else if !self.cut && self.rate > 0. {
            // The blow lands as the wind-up ends: begin the cut that long
            // before, however long this mob's wind-up is.
            let next = self.combo % 3 + 1;
            if (255. - seen.tele) / self.rate <= crate::melee::lands(next, true) {
                (self.cut, self.combo, self.swing) = (true, next, 6.);
            }
        }
        self.tele = if seen.winding { seen.tele } else { 0. };
        let swing = self.swing.ceil() as u8;
        self.swing = (self.swing - dt * 30.).max(0.);
        Shown {
            velocity: self.velocity,
            swing,
            combo: if swing > 0 { self.combo } else { 0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1. / 60.;

    /// A wind-up of `seconds`, seen every frame: the frames a cut begins on.
    fn cuts(raider: &mut Raider, seconds: f32) -> Vec<(f32, u8)> {
        let frames = (seconds / DT) as usize;
        let mut begun = Vec::new();
        let mut last = 0;
        for frame in 0..=frames {
            let tele = f64::from(frame as f32 / frames as f32 * 255.);
            let shown = raider.drive(
                Seen {
                    at: [0.; 2],
                    winding: true,
                    tele,
                },
                DT,
            );
            if shown.swing > last {
                begun.push((frame as f32 * DT, shown.combo));
            }
            last = shown.swing;
        }
        begun
    }

    fn rest(raider: &mut Raider, frames: usize) {
        for _ in 0..frames {
            raider.drive(
                Seen {
                    at: [0.; 2],
                    winding: false,
                    tele: 0.,
                },
                DT,
            );
        }
    }

    #[test]
    fn one_cut_a_wind_up_and_it_lands_as_the_wind_up_ends() {
        let mut raider = Raider::default();
        for (seconds, combo) in [(0.8, 1), (0.8, 2), (0.4, 3), (1.5, 1)] {
            let begun = cuts(&mut raider, seconds);
            assert_eq!(begun.len(), 1, "{seconds} s: {begun:?}");
            let (at, cut) = begun[0];
            assert_eq!(cut, combo, "the cuts take turns");
            let lands = at + crate::melee::lands(cut, true) as f32;
            assert!(
                (lands - seconds).abs() < 0.05,
                "{seconds} s wind-up: the cut lands at {lands}"
            );
            rest(&mut raider, 40);
        }
    }

    #[test]
    fn a_swing_runs_out_and_a_resting_raider_does_not_swing() {
        let mut raider = Raider::default();
        cuts(&mut raider, 0.8);
        let mut swings = Vec::new();
        for _ in 0..30 {
            let shown = raider.drive(
                Seen {
                    at: [0.; 2],
                    winding: false,
                    tele: 0.,
                },
                DT,
            );
            swings.push((shown.swing, shown.combo));
        }
        assert!(swings.windows(2).all(|w| w[0].0 >= w[1].0), "{swings:?}");
        assert_eq!(swings.last(), Some(&(0, 0)));
    }

    #[test]
    fn it_walks_at_the_speed_it_moves_and_a_jump_in_place_is_not_a_sprint() {
        let mut raider = Raider::default();
        let mut shown = None;
        for frame in 0..120 {
            shown = Some(raider.drive(
                Seen {
                    at: [frame as f32 * DT * 3., 0.],
                    winding: false,
                    tele: 0.,
                },
                DT,
            ));
        }
        let [vx, vy] = shown.expect("frames").velocity;
        assert!((vx - 3.).abs() < 0.05 && vy.abs() < 1e-3, "{vx} {vy}");
        // The slot wakes somewhere else for the next wave.
        let woken = raider.drive(
            Seen {
                at: [-14., 9.],
                winding: false,
                tele: 0.,
            },
            DT,
        );
        assert!(woken.velocity[0].hypot(woken.velocity[1]) < 3., "{woken:?}");
    }
}
