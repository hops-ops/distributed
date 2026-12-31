//! Third-person framing for on-foot Habitats play. The orbit remains the
//! input authority. Framing composes a parallel shoulder shift and a small
//! movement lead with that orbit.

#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Custom,
    Exploration,
    Combat,
    Overview,
}

impl Preset {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "exploration" => Some(Self::Exploration),
            "combat" => Some(Self::Combat),
            "overview" => Some(Self::Overview),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Exploration => "exploration",
            Self::Combat => "combat",
            Self::Overview => "overview",
        }
    }

    pub fn orbit(self) -> [f64; 2] {
        match self {
            Self::Exploration => [0.135, 3.7],
            Self::Combat => [0.18, 5.6],
            Self::Custom | Self::Overview => [0.285, 12.8],
        }
    }

    fn framing(self) -> [f64; 2] {
        match self {
            Self::Exploration => [1.32, 0.48],
            Self::Combat => [1.26, 0.38],
            Self::Custom | Self::Overview => [0.75, 0.],
        }
    }
}

#[derive(Clone, Copy)]
pub struct Framing {
    pub preset: Preset,
    pub moving_orbit: bool,
    pub height: f64,
    pub shoulder: f64,
    pub lead: Vector3,
    pub clearance: f64,
}

impl Framing {
    pub fn new(preset: Preset) -> Self {
        let [height, shoulder] = preset.framing();
        Self {
            preset,
            moving_orbit: false,
            height,
            shoulder,
            lead: Vector3::ZERO,
            clearance: 1.,
        }
    }

    pub fn select(&mut self, preset: Preset, snap: bool, pitch: &mut f64, distance: &mut f64) {
        if snap {
            *self = Self::new(preset);
            [*pitch, *distance] = preset.orbit();
        } else {
            self.preset = preset;
            self.moving_orbit = true;
        }
    }

    pub fn advance(&mut self, pitch: &mut f64, distance: &mut f64, ms: f64, reduced: bool) {
        let k = blend(ms, 180., reduced);
        if self.moving_orbit {
            let [p, d] = self.preset.orbit();
            *pitch += (p - *pitch) * k;
            *distance += (d - *distance) * k;
            if (*pitch - p).abs() < 0.0001 && (*distance - d).abs() < 0.001 {
                *pitch = p;
                *distance = d;
                self.moving_orbit = false;
            }
        }
        let [height, shoulder] = self.preset.framing();
        self.height += (height - self.height) * k;
        self.shoulder += (shoulder - self.shoulder) * k;
    }

    pub fn anticipate(&mut self, velocity: [f32; 2], ms: f64, reduced: bool) {
        let [x, y] = velocity.map(f64::from);
        let mut wanted = Vector3::new(x, 0., -y) * (0.055 * self.shoulder / 0.48);
        wanted *= (0.28 / wanted.length().max(1e-6)).min(1.);
        self.lead = self.lead.lerp(
            if reduced { Vector3::ZERO } else { wanted },
            blend(ms, 150., reduced),
        );
    }

    pub fn shift(&self, yaw: f64) -> Vector3 {
        Vector3::new(yaw.cos(), 0., -yaw.sin()) * self.shoulder + self.lead
    }

    pub fn clear(&mut self, limit: f64, ms: f64, reduced: bool) -> f64 {
        // Contract promptly as a corner comes into view. Release gently to
        // avoid a lateral jump as the avatar walks through a doorway.
        self.clearance += (limit - self.clearance) * blend(ms, 340., reduced);
        self.clearance = self.clearance.min(limit);
        self.clearance
    }

    pub fn reset_motion(&mut self) {
        self.lead = Vector3::ZERO;
        self.clearance = 1.;
    }

    pub fn capture(self) -> [f64; 7] {
        [
            self.preset as u8 as f64,
            f64::from(self.moving_orbit),
            self.height,
            self.shoulder,
            self.lead.x,
            self.lead.z,
            self.clearance,
        ]
    }

    pub fn restore(values: &[f64]) -> Option<Self> {
        let &[preset, moving, height, shoulder, x, z, clearance] = values else {
            return None;
        };
        let preset = match preset {
            1. => Preset::Exploration,
            2. => Preset::Combat,
            3. => Preset::Overview,
            _ => return None,
        };
        if !matches!(moving, 0. | 1.)
            || !(0.75..=1.32).contains(&height)
            || !(0.0..=0.48).contains(&shoulder)
            || x.hypot(z) > 0.281
            || !(0.0..=1.).contains(&clearance)
        {
            return None;
        }
        Some(Self {
            preset,
            moving_orbit: moving == 1.,
            height,
            shoulder,
            lead: Vector3::new(x, 0., z),
            clearance,
        })
    }
}

fn blend(ms: f64, duration: f64, reduced: bool) -> f64 {
    if reduced {
        1.
    } else {
        1. - (-ms.max(0.) / duration).exp()
    }
}

/// Distance along a subject-to-eye segment before it touches a solid. Test
/// an expanded box for lens clearance, but if the subject already occupies
/// that clearance margin only stop a ray heading into the actual wall.
pub fn box_clearance(from: Vector3, delta: Vector3, min: Vector3, max: Vector3) -> f64 {
    let slab = |margin: f64| {
        let mut enter: f64 = 0.;
        let mut leave: f64 = 1.;
        for (start, step, lo, hi) in [
            (from.x, delta.x, min.x, max.x),
            (from.y, delta.y, min.y, max.y),
            (from.z, delta.z, min.z, max.z),
        ] {
            let lo = lo - margin;
            let hi = hi + margin;
            if step.abs() < 1e-6 {
                if start < lo || start > hi {
                    return None;
                }
                continue;
            }
            let a = (lo - start) / step;
            let b = (hi - start) / step;
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
            if leave <= enter {
                return None;
            }
        }
        Some(enter)
    };
    match slab(0.18) {
        Some(0.) => slab(0.).map_or(1., |hit| (hit - 0.18 / delta.length().max(1e-6)).max(0.)),
        Some(hit) => hit,
        None => 1.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exploration_frames_a_full_avatar_at_native_vertical_fov() {
        let f = Framing::new(Preset::Exploration);
        let [pitch, radius] = f.preset.orbit();
        let eye = f.height + pitch.sin() * radius;
        assert!((eye - 1.82).abs() < 0.01);
        let vertical = |height: f64| {
            let up = (height - f.height) * pitch.cos();
            let depth = radius - (height - f.height) * pitch.sin();
            up / (depth * (0.93_f64 / 2.).tan())
        };
        let fraction = (vertical(1.8) - vertical(0.)) / 2.;
        assert!((fraction - 0.467).abs() < 0.01, "{fraction}");
        assert_eq!(f.shift(0.).x, 0.48);
        assert_eq!(f.shift(std::f64::consts::FRAC_PI_2).z, -0.48);
        assert_eq!(Preset::parse(f.preset.name()), Some(Preset::Exploration));
        let custom = Framing::new(Preset::Custom);
        assert_eq!(custom.shift(0.), Vector3::ZERO);
    }

    #[test]
    fn transition_is_frame_rate_independent_and_manual_orbit_is_preserved() {
        let mut a = Framing::new(Preset::Exploration);
        let [mut pitch, mut radius] = a.preset.orbit();
        a.select(Preset::Combat, false, &mut pitch, &mut radius);
        let mut b = a;
        let (mut p, mut r) = (pitch, radius);
        for _ in 0..9 {
            a.advance(&mut pitch, &mut radius, 20., false);
        }
        b.advance(&mut p, &mut r, 180., false);
        assert!((radius - r).abs() < 1e-10);
        assert!((a.height - b.height).abs() < 1e-10);
        assert!((3.7..5.6).contains(&radius));
        a.moving_orbit = false;
        a.advance(&mut pitch, &mut radius, 600., false);
        assert!((radius - r).abs() < 1e-10);
        a.select(Preset::Overview, false, &mut pitch, &mut radius);
        a.advance(&mut pitch, &mut radius, 16., true);
        assert_eq!([pitch, radius], Preset::Overview.orbit());
        assert_eq!(a.shoulder, 0.);
        assert!(Framing::restore(&a.capture()).is_some());
    }

    #[test]
    fn movement_lead_is_bounded_and_disabled_for_reduced_motion() {
        let mut f = Framing::new(Preset::Exploration);
        f.anticipate([100., 50.], 300., false);
        assert!(f.lead.x > 0. && f.lead.z < 0. && f.lead.length() <= 0.28);
        f.anticipate([100., 50.], 16., true);
        assert_eq!(f.lead, Vector3::ZERO);
        f.anticipate([1., 0.], 16., false);
        assert!(f.lead.x > 0.);
        f.reset_motion();
        assert_eq!(f.lead, Vector3::ZERO);
    }

    #[test]
    fn near_wall_contracts_the_shoulder_and_releases_smoothly() {
        let wall_min = Vector3::new(0.35, 0., -1.);
        let wall_max = Vector3::new(0.55, 3., 5.);
        let from = Vector3::new(0., 1.32, 0.);
        let shift = Vector3::new(0.48, 0., 0.);
        let limit = box_clearance(from, shift, wall_min, wall_max);
        assert!((limit - 0.17 / 0.48).abs() < 1e-8);
        let mut frame = Framing::new(Preset::Exploration);
        assert_eq!(frame.clear(limit, 16., false), limit);
        let recovering = frame.clear(1., 16., false);
        assert!(recovering > limit && recovering < 1.);
        assert_eq!(frame.clear(1., 16., true), 1.);
    }
}
