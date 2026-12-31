//! The orbit normally trails vertical movement by 120 ms in Habitats and
//! stays on the ground in the arena. Follow takeoff and descent more closely
//! without changing horizontal damping, ordinary jumps or first-person aim.
use game_sim::mobpit::living;

#[derive(Default)]
pub struct Follow {
    active: bool,
    weight: f64,
    target: f64,
}

impl Follow {
    pub fn track(&mut self, travel: u8, airborne: bool, feet: f64, dt_ms: f64) {
        // A jump leaves the floor one tick before the flight flag arrives.
        // Keep following the descent even if the player swaps out Skyweave.
        let lift = travel & (living::LIFT | living::MODE) == living::LIFT;
        let was_active = self.active;
        self.active = airborne && (lift || was_active);
        let dt = dt_ms.max(0.);
        let rate = if self.active { 45. } else { 180. };
        self.weight += (f64::from(self.active) - self.weight) * (1. - (-dt / rate).exp());
        // The authored hover pose lifts the torso above the idle pose.
        let center = feet + if lift && airborne { 1.10 } else { 0.91 };
        if self.active && !was_active {
            self.target = center;
        } else {
            self.target += (center - self.target) * (1. - (-dt / 32.).exp());
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn active(&self) -> bool {
        self.active || self.weight > 0.01
    }

    pub fn height(&self, ordinary: f64) -> f64 {
        ordinary + (self.target - ordinary) * self.weight
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{step, PitInput, PitState};

    #[test]
    fn closest_orbit_keeps_the_player_in_frame_through_lift_and_landing() {
        for equipped in [false, true] {
            let mut state = PitState {
                travel: if equipped { living::LIFT } else { 0 },
                ..Default::default()
            };
            let mut camera = Follow::default();
            let dt = 1000. / 30.;
            let mut normal = 0.75;
            for tick in 0..150 {
                state = step(
                    state,
                    PitInput {
                        buttons: if tick < 60 { PitInput::JUMP } else { 0 },
                        ..Default::default()
                    },
                );
                let feet = f64::from(state.z);
                normal += (feet + 0.75 - normal) * (1. - (-dt / 120_f64).exp());
                camera.track(state.travel, !state.grounded(), feet, dt);
                if equipped {
                    let center = camera.height(normal) - feet;
                    // At the closest 2.85 m orbit, the vertical half-view
                    // spans 1.43 m. Include hair and the hovering pose.
                    assert!((0.73..1.42).contains(&center), "tick {tick}: {center}");
                    assert!(camera.height(0.) - feet > -0.30);
                } else {
                    assert_eq!(camera.height(normal), normal);
                    assert_eq!(camera.height(0.), 0.);
                }
            }
            assert!(state.grounded());
            assert!((camera.height(normal) - 0.75).abs() < 0.001);
        }
    }
}
