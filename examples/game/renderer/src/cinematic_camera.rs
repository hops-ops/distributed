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

pub const EXPLORATION_MIN_RADIUS: f64 = 1.95;
const MAX_GROUND_AIM: f64 = 0.72;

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
            Self::Exploration => [0.135, EXPLORATION_MIN_RADIUS],
            Self::Combat => [0.18, 5.6],
            Self::Custom | Self::Overview => [0.285, 12.8],
        }
    }

    fn framing(self) -> [f64; 2] {
        match self {
            Self::Exploration => [1.41, 0.35],
            Self::Combat => [1.26, 0.38],
            Self::Custom | Self::Overview => [0.75, 0.],
        }
    }
}

// Recorded camera packets carry this state after the original seven framing
// controls. Historical packets use the original 3.7 m or 2.85 m
// Exploration radius, and may explicitly enable portrait optics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Zoom {
    Legacy,
    Adaptive,
    Manual,
    Portrait,
    CloseAdaptive,
}

#[derive(Clone, Copy)]
pub struct Framing {
    pub preset: Preset,
    pub moving_orbit: bool,
    pub height: f64,
    pub shoulder: f64,
    pub lead: Vector3,
    pub clearance: f64,
    ground_aim: f64,
    zoom: Zoom,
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
            ground_aim: 0.,
            zoom: if preset == Preset::Exploration {
                Zoom::CloseAdaptive
            } else {
                Zoom::Adaptive
            },
        }
    }

    pub fn select(&mut self, preset: Preset, snap: bool, pitch: &mut f64, distance: &mut f64) {
        if snap {
            *self = Self::new(preset);
            [*pitch, *distance] = preset.orbit();
        } else {
            self.preset = preset;
            self.zoom = if preset == Preset::Exploration {
                Zoom::CloseAdaptive
            } else {
                Zoom::Adaptive
            };
            self.moving_orbit = true;
        }
    }

    pub fn advance(
        &mut self,
        pitch: &mut f64,
        distance: &mut f64,
        velocity: [f32; 2],
        ms: f64,
        reduced: bool,
    ) {
        let k = blend(ms, 180., reduced);
        let [p, mut d] = self.preset.orbit();
        let [mut height, mut shoulder] = self.preset.framing();
        let exploration = self.preset == Preset::Exploration;
        let adaptive = exploration && self.adaptive();
        if exploration && self.zoom == Zoom::Legacy {
            d = 3.7;
            [height, shoulder] = [1.32, 0.48];
        } else if exploration && self.zoom == Zoom::Adaptive {
            // Earlier camera recordings used a wider adaptive walk radius.
            d = 2.85;
        }
        if adaptive && !reduced {
            // Sim velocities are metres/second. Leave walking and brief
            // acceleration alone, then ease outward towards the full run.
            let speed = velocity[0].hypot(velocity[1]);
            let fraction = (f64::from(speed / game_sim::arena::MAX_SPEED) * 2. - 1.).clamp(0., 1.);
            let run = fraction * fraction * (3. - 2. * fraction);
            d += 0.25 * run;
            shoulder += 0.03 * run;
        }
        if self.moving_orbit {
            *pitch += (p - *pitch) * k;
            *distance += (d - *distance) * k;
            if (*pitch - p).abs() < 0.0001 && (*distance - d).abs() < 0.001 {
                *pitch = p;
                *distance = d;
                self.moving_orbit = false;
            }
        } else if adaptive {
            // Opening up for a sustained run takes several strides. Relax
            // even more slowly on release to avoid a zoom on every key tap.
            let time = if d > *distance { 420. } else { 650. };
            *distance += (d - *distance) * blend(ms, time, reduced);
            if (*distance - d).abs() < 0.0001 {
                *distance = d;
            }
        }
        self.height += (height - self.height) * k;
        let response = if adaptive && !self.moving_orbit {
            if shoulder > self.shoulder {
                420.
            } else {
                650.
            }
        } else {
            180.
        };
        self.shoulder += (shoulder - self.shoulder) * blend(ms, response, reduced);
    }

    fn adaptive(&self) -> bool {
        matches!(self.zoom, Zoom::Adaptive | Zoom::CloseAdaptive)
    }

    /// Manual wheel control keeps the chosen radius through movement changes.
    /// Exploration keeps street detail sharp throughout its orbit.
    pub fn manual_zoom(&mut self, displacement: f64) {
        // Scrolling against a hard stop leaves the adaptive camera intact.
        if displacement.abs() < 1e-6 {
            return;
        }
        self.moving_orbit = false;
        if matches!(self.zoom, Zoom::Legacy | Zoom::Portrait) {
            return;
        }
        self.zoom = if displacement < 0. && self.preset != Preset::Exploration {
            Zoom::Portrait
        } else {
            Zoom::Manual
        };
    }

    /// Exploration can use the closest shoulder radius. A transition out
    /// of this preset stays free to ease out to the other orbit limits.
    pub fn close_zoom(&self, distance: f64) -> bool {
        self.zoom != Zoom::Legacy
            && (self.preset == Preset::Exploration || self.moving_orbit && distance < 2.85)
    }

    pub fn portrait_zoom(&self, distance: f64) -> f64 {
        if self.preset != Preset::Custom && !matches!(self.zoom, Zoom::Portrait | Zoom::Legacy) {
            return 0.;
        }
        let zoom = if self.preset == Preset::Exploration && self.zoom != Zoom::Legacy {
            ((2.78 - distance) / 0.8).clamp(0., 1.)
        } else {
            ((3.6 - distance) / 0.65).clamp(0., 1.)
        };
        zoom * zoom * (3. - 2. * zoom)
    }

    /// Keep the boom in place while looking toward a falling or grounded actor.
    /// The normal shoulder camera returns after release, without altering
    /// either the orbit or the lens.
    pub fn ground_aim(
        &mut self,
        enabled: bool,
        weight: f64,
        pitch: f64,
        ms: f64,
        reduced: bool,
    ) -> f64 {
        if !enabled
            || reduced
            || self.preset != Preset::Exploration
            || self.zoom != Zoom::CloseAdaptive
            || self.moving_orbit
        {
            self.ground_aim = 0.;
            return 0.;
        }
        // Hand the view to the user continuously. Upward travel has a
        // short orbit limit; downward travel has more room to replace the
        // assisted look with a manually tilted boom without reversing it.
        let nominal = self.preset.orbit()[0];
        let span = if pitch < nominal {
            nominal - (std::f64::consts::FRAC_PI_2 - 1.45)
        } else {
            0.55
        };
        let manual = ((pitch - nominal).abs() / span).clamp(0., 1.);
        let influence = 1. - manual * manual * (3. - 2. * manual);
        let wanted = MAX_GROUND_AIM * weight.clamp(0., 1.) * influence;
        let duration = if wanted > self.ground_aim { 85. } else { 260. };
        self.ground_aim += (wanted - self.ground_aim) * blend(ms, duration, false);
        if (wanted - self.ground_aim).abs() < 0.001 {
            self.ground_aim = wanted;
        }
        self.ground_aim
    }

    /// Following sampled positions lags continuous motion by roughly one
    /// time constant minus half a frame. Keep 75 ms of lag at play rates.
    /// The 55 ms lead then leaves about 10 cm at a full 5 m/s run.
    pub fn follow_blend(&self, ms: f64, on_foot: bool) -> f64 {
        let adaptive = self.preset == Preset::Exploration && self.adaptive();
        let duration = if adaptive && on_foot {
            75. + 0.5 * ms.clamp(0., 50.)
        } else {
            120.
        };
        blend(ms, duration, false)
    }

    pub fn anticipate(&mut self, velocity: [f32; 2], ms: f64, reduced: bool) {
        let [x, y] = velocity.map(f64::from);
        let nominal = if self.preset == Preset::Exploration && self.zoom != Zoom::Legacy {
            0.35
        } else {
            0.48
        };
        let mut wanted = Vector3::new(x, 0., -y) * (0.055 * (self.shoulder / nominal).min(1.));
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

    pub fn capture(self) -> Vec<f64> {
        let mut sample = vec![
            self.preset as u8 as f64,
            f64::from(self.moving_orbit),
            self.height,
            self.shoulder,
            self.lead.x,
            self.lead.z,
            self.clearance,
            self.zoom as u8 as f64,
        ];
        // Record the pre-render easing state so that a seek, or a restore
        // before each replay frame, reproduces the same downward aim.
        if self.zoom == Zoom::CloseAdaptive && self.ground_aim > 0. {
            sample.push(self.ground_aim);
        }
        sample
    }

    pub fn restore(values: &[f64]) -> Option<Self> {
        let &[preset, moving, height, shoulder, x, z, clearance, ref mode @ ..] = values else {
            return None;
        };
        let preset = match preset {
            1. => Preset::Exploration,
            2. => Preset::Combat,
            3. => Preset::Overview,
            _ => return None,
        };
        let (zoom, ground_aim) = match mode {
            [] | [0.] => (Zoom::Legacy, 0.),
            [1.] => (Zoom::Adaptive, 0.),
            [2.] => (Zoom::Manual, 0.),
            [3.] => (Zoom::Portrait, 0.),
            [4.] if preset == Preset::Exploration => (Zoom::CloseAdaptive, 0.),
            [4., aim] if preset == Preset::Exploration && (0.0..=MAX_GROUND_AIM).contains(aim) => {
                (Zoom::CloseAdaptive, *aim)
            }
            _ => return None,
        };
        let max_height = if zoom == Zoom::Legacy { 1.32 } else { 1.41 };
        if !matches!(moving, 0. | 1.)
            || !(0.75..=max_height).contains(&height)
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
            ground_aim,
            zoom,
        })
    }
}

/// A bent standing fighter remains above this band. The camera reaches its
/// full downward correction only when a head approaches the pavement.
pub fn ground_aim_weight(head_height: f64) -> f64 {
    let fraction = ((1.15 - head_height) / 0.65).clamp(0., 1.);
    fraction * fraction * (3. - 2. * fraction)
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
    fn exploration_frames_the_avatar_over_the_shoulder_at_native_vertical_fov() {
        let f = Framing::new(Preset::Exploration);
        let [pitch, radius] = f.preset.orbit();
        let eye = f.height + pitch.sin() * radius;
        assert!((eye - 1.672).abs() < 0.001);
        let vertical = |height: f64| {
            let up = (height - f.height) * pitch.cos();
            let depth = radius - (height - f.height) * pitch.sin();
            up / (depth * (0.93_f64 / 2.).tan())
        };
        let head = (1. - vertical(1.8)) / 2.;
        assert!((head - 0.296).abs() < 0.002, "{head}");
        assert!(vertical(0.) < -1.);
        assert_eq!(f.shift(0.).x, 0.35);
        assert_eq!(f.shift(std::f64::consts::FRAC_PI_2).z, -0.35);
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
            a.advance(&mut pitch, &mut radius, [0.; 2], 20., false);
        }
        b.advance(&mut p, &mut r, [0.; 2], 180., false);
        assert!((radius - r).abs() < 1e-10);
        assert!((a.height - b.height).abs() < 1e-10);
        assert!((EXPLORATION_MIN_RADIUS..5.6).contains(&radius));
        a.moving_orbit = false;
        a.advance(&mut pitch, &mut radius, [0.; 2], 600., false);
        assert!((radius - r).abs() < 1e-10);
        a.select(Preset::Overview, false, &mut pitch, &mut radius);
        a.advance(&mut pitch, &mut radius, [0.; 2], 16., true);
        assert_eq!([pitch, radius], Preset::Overview.orbit());
        assert_eq!(a.shoulder, 0.);
        assert!(Framing::restore(&a.capture()).is_some());
    }

    #[test]
    fn moving_follow_and_lead_keep_a_full_stride_in_frame() {
        for hz in [24, 30, 60, 120] {
            let mut f = Framing::new(Preset::Exploration);
            let dt = 1000. / f64::from(hz);
            let mut follow = 0.;
            let mut player = 0.;
            for _ in 0..3 * hz {
                player += 5. * dt * 0.001;
                follow += (player - follow) * f.follow_blend(dt, true);
                f.anticipate([0., 5.], dt, false);
            }
            let lag = player - (follow - f.lead.z);
            assert!((0.098..0.11).contains(&lag), "{hz} Hz: {lag} m");
            assert_eq!(f.follow_blend(dt, false), blend(dt, 120., false));
            f.manual_zoom(-0.2);
            assert_eq!(f.follow_blend(dt, true), blend(dt, 120., false));
        }
    }

    #[test]
    fn exploration_opens_for_a_run_without_pumping_on_each_input() {
        let speed = game_sim::arena::MAX_SPEED;
        let mut f = Framing::new(Preset::Exploration);
        let [mut pitch, mut radius] = f.preset.orbit();
        f.advance(&mut pitch, &mut radius, [speed * 0.5, 0.], 1000., false);
        assert_eq!(radius, EXPLORATION_MIN_RADIUS);
        assert_eq!(f.shoulder, 0.35);
        f.advance(&mut pitch, &mut radius, [speed, 0.], 16., false);
        assert!((1.95..1.96).contains(&radius));
        f.advance(&mut pitch, &mut radius, [0.; 2], 16., false);
        assert!((1.95..1.96).contains(&radius));

        let mut a = f;
        let (mut p, mut r) = (pitch, radius);
        for _ in 0..60 {
            f.advance(&mut pitch, &mut radius, [speed, 0.], 50., false);
        }
        a.advance(&mut p, &mut r, [0., -speed], 3000., false);
        assert!((radius - r).abs() < 1e-10);
        assert!((f.shoulder - a.shoulder).abs() < 1e-10);
        assert!((2.199..=2.2).contains(&radius));
        assert!((0.379..=0.38).contains(&f.shoulder));
        assert_eq!(f.height, 1.41);
        assert_eq!(pitch, 0.135);
        f.advance(&mut pitch, &mut radius, [0.; 2], 100., false);
        assert!((2.15..2.2).contains(&radius));
        f.advance(&mut pitch, &mut radius, [speed, 0.], 16., true);
        assert_eq!(radius, EXPLORATION_MIN_RADIUS);
        assert_eq!(f.shoulder, 0.35);
    }

    #[test]
    fn manual_zoom_keeps_street_detail_and_survives_a_run_and_recording() {
        let mut f = Framing::new(Preset::Exploration);
        let [_, mut radius] = f.preset.orbit();
        assert!(f.close_zoom(radius));
        assert_eq!(f.portrait_zoom(radius), 0.);
        assert_eq!(f.portrait_zoom(2.1), 0.); // A wall is not a focus cue.
        f.manual_zoom(0.2);
        radius = 3.25;
        let mut pitch = 0.25;
        f.advance(&mut pitch, &mut radius, [5., 0.], 1000., false);
        assert_eq!((pitch, radius), (0.25, 3.25));
        assert_eq!(f.portrait_zoom(radius), 0.);
        f.manual_zoom(-0.2);
        radius = 2.1;
        f = Framing::restore(&f.capture()).unwrap();
        assert_eq!(f.portrait_zoom(radius), 0.);
        f.advance(&mut pitch, &mut radius, [0.; 2], 1000., false);
        assert_eq!(radius, 2.1);
        assert_eq!(f.portrait_zoom(2.5), 0.);
        assert_eq!(f.portrait_zoom(EXPLORATION_MIN_RADIUS), 0.);
        assert_eq!(f.portrait_zoom(2.85), 0.);
        f.select(Preset::Exploration, false, &mut pitch, &mut radius);
        assert_eq!(f.portrait_zoom(radius), 0.);
        f.advance(&mut pitch, &mut radius, [5., 0.], 2000., false);
        assert!((radius - 2.2).abs() < 0.001);
        assert_eq!(f.zoom, Zoom::CloseAdaptive);
        f = Framing::restore(&f.capture()).unwrap();
        f.advance(&mut pitch, &mut radius, [0.; 2], 16., true);
        assert_eq!([pitch, radius], Preset::Exploration.orbit());
        f.select(Preset::Combat, true, &mut pitch, &mut radius);
        f.select(Preset::Exploration, true, &mut pitch, &mut radius);
        assert_eq!([pitch, radius], [0.135, EXPLORATION_MIN_RADIUS]);
        assert_eq!(f.portrait_zoom(radius), 0.);
    }

    #[test]
    fn a_historical_preset_packet_retains_original_framing() {
        let mut old = Framing::restore(&[1., 0., 1.32, 0.48, 0., 0., 1.]).unwrap();
        let [mut pitch, mut radius] = [0.135, 3.7];
        old.advance(&mut pitch, &mut radius, [5., 0.], 1000., false);
        assert_eq!(radius, 3.7);
        assert_eq!(old.height, 1.32);
        assert_eq!(old.shoulder, 0.48);
        assert!(old.portrait_zoom(2.85) > 0.99);
        assert!(!old.close_zoom(radius));
        assert_eq!(Framing::restore(&old.capture()).unwrap().zoom, Zoom::Legacy);
    }

    #[test]
    fn earlier_recordings_keep_their_adaptive_radius_and_portrait_lens() {
        let mut frame = Framing::restore(&[1., 0., 1.41, 0.35, 0., 0., 1., 1.]).unwrap();
        let [mut pitch, mut radius] = [0.135, 2.85];
        frame.advance(&mut pitch, &mut radius, [0.; 2], 1000., false);
        assert_eq!(radius, 2.85);
        assert_eq!(frame.portrait_zoom(radius), 0.);
        let portrait = Framing::restore(&[1., 0., 1.41, 0.35, 0., 0., 1., 3.]).unwrap();
        assert!(portrait.portrait_zoom(2.1) > 0.9);
        assert!(portrait.portrait_zoom(2.5) > 0.);
        assert_eq!(portrait.portrait_zoom(2.85), 0.);
    }

    #[test]
    fn low_action_aim_eases_in_and_out_without_moving_the_orbit() {
        assert_eq!(ground_aim_weight(1.5), 0.);
        assert_eq!(ground_aim_weight(0.5), 1.);
        assert!(ground_aim_weight(0.8) > ground_aim_weight(1.0));
        let mut frame = Framing::new(Preset::Exploration);
        let [pitch, radius] = frame.preset.orbit();
        assert_eq!(frame.ground_aim(true, 0., pitch, 16., false), 0.);
        let first = frame.ground_aim(true, 1., pitch, 16., false);
        assert!((0.1..0.2).contains(&first));
        let low = frame.ground_aim(true, 1., pitch, 500., false);
        assert!((0.71..=0.72).contains(&low));
        let sample = frame.capture();
        assert_eq!(sample.len(), 9);
        assert_eq!(sample[8], low);
        let mut restored = Framing::restore(&sample).unwrap();
        let release = frame.ground_aim(true, 0., pitch, 16., false);
        assert!(release < low && release > 0.6);
        assert_eq!(restored.ground_aim(true, 0., pitch, 16., false), release);
        assert!(Framing::restore(&[2., 0., 1.26, 0.38, 0., 0., 1., 4.]).is_none());
        assert!(Framing::restore(&[1., 0., 1.41, 0.35, 0., 0., 1., 4., 0.8]).is_none());
        assert_eq!(frame.ground_aim(true, 0., pitch, 2000., false), 0.);
        assert_eq!(frame.capture().len(), 8);
        assert_eq!(frame.preset.orbit(), [pitch, radius]);
        assert_eq!(frame.portrait_zoom(radius), 0.);
    }

    #[test]
    fn low_action_aim_hands_off_continuously_to_manual_pitch() {
        let mut frame = Framing::new(Preset::Exploration);
        let [pitch, _] = frame.preset.orbit();
        let initial = frame.ground_aim(true, 1., pitch, 1000., false);
        let slight = frame.ground_aim(true, 1., pitch - 0.005, 16., false);
        assert!(slight < initial && slight > 0.65);
        let manual = frame.ground_aim(true, 1., std::f64::consts::FRAC_PI_2 - 1.45, 2000., false);
        assert_eq!(manual, 0.);
        let full = frame.ground_aim(true, 1., pitch, 1000., false);
        let near = frame.ground_aim(true, 1., pitch + 0.005, 16., false);
        assert!((full - near).abs() < 0.001);
        let tilted = frame.ground_aim(true, 1., pitch + 0.3, 2000., false);
        assert!((0.2..0.4).contains(&tilted));
        assert_eq!(frame.ground_aim(true, 1., pitch + 0.55, 2000., false), 0.);
    }

    #[test]
    fn no_op_wheel_at_an_orbit_limit_keeps_adaptive_framing() {
        let mut frame = Framing::new(Preset::Exploration);
        let [mut pitch, mut radius] = frame.preset.orbit();
        frame.manual_zoom(0.);
        assert_eq!(frame.zoom, Zoom::CloseAdaptive);
        assert!(frame.ground_aim(true, 1., pitch, 100., false) > 0.);
        frame.advance(&mut pitch, &mut radius, [5., 0.], 1000., false);
        assert!(radius > EXPLORATION_MIN_RADIUS);
        frame.manual_zoom(0.2);
        assert_eq!(frame.zoom, Zoom::Manual);
    }

    #[test]
    fn low_action_aim_respects_manual_and_alternate_views() {
        let mut frame = Framing::new(Preset::Exploration);
        let [mut pitch, mut radius] = frame.preset.orbit();
        assert!(frame.ground_aim(true, 1., pitch, 100., false) > 0.);
        assert_eq!(frame.ground_aim(false, 1., pitch, 16., false), 0.);
        assert_eq!(frame.ground_aim(true, 1., pitch, 16., true), 0.);
        assert_eq!(frame.ground_aim(true, 1., pitch + 0.6, 16., false), 0.);
        frame.manual_zoom(0.2);
        assert_eq!(frame.ground_aim(true, 1., pitch, 16., false), 0.);
        frame.select(Preset::Combat, true, &mut pitch, &mut radius);
        assert_eq!(frame.ground_aim(true, 1., pitch, 16., false), 0.);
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
