//! Where the view opens what is in its way.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;

/// Where `sight_mask` in `sight.wgsl` and `opened` in `ruin/rooms.wgsl` leave
/// out what stands. Both are 0 wherever this says that there are none.
pub(crate) struct Holes {
    pub eye: Vector3,
    pub ahead: Vector3,
    pub hero: f64,
    /// Whether its room goes out of sight or comes in (`sight_fog`).
    pub fading: bool,
}

impl Holes {
    /// Whether there may be some within `radius` of a place.
    pub fn reach(&self, center: Vector3, radius: f64) -> bool {
        if self.fading {
            return true;
        }
        let to = center - self.eye;
        if self.hero < 0.25 {
            return false;
        }
        // All that is close in front of the eye, however wide the view is.
        let close = (0.18 * self.hero).clamp(1.35, 3.6) + 0.84;
        let deep = to.dot(self.ahead);
        let beside = to - self.ahead * deep.clamp(0., self.hero);
        deep - radius < close || beside.length() - radius < 3.4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_in_the_way_or_goes_out_of_sight_may_have_holes() {
        let mut holes = Holes {
            eye: Vector3::new(0., 2., 0.),
            ahead: Vector3::NEG_Z,
            hero: 8.,
            fading: false,
        };
        let open = |holes: &Holes, x, z| holes.reach(Vector3::new(x, 2., z), 1.);
        // Between the eye and the hero, and beside the eye.
        assert!(open(&holes, 1., -5.) && open(&holes, 12., -2.5));
        // Beside the hero, behind them and further on.
        assert!(!open(&holes, 6., -7.) && !open(&holes, 0., -13.));
        assert!(!open(&holes, 0., -51.));
        // Nothing is in the way in the first person.
        holes.hero = 0.;
        assert!(!open(&holes, 0., -2.));
        holes.fading = true;
        assert!(open(&holes, 0., -51.));
    }
}
