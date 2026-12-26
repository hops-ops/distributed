//! Directed lightning timeline and its line-light approximation.
//! Port of AllWeatherJS `src/weather/strikes.js` (MIT).
use super::{
    channel::{build_strike, Channel, ChannelError, StrikeGeometry},
    storm::{Strike, Stroke},
};
use glam::{dvec2, DVec3};

const HOT: [f64; 3] = [0.82, 0.89, 1.];
const COOL: [f64; 3] = [0.46, 0.50, 1.];
fn sat(v: f64) -> f64 {
    v.clamp(0., 1.)
}
fn ease(v: f64) -> f64 {
    v * v * (3. - 2. * v)
}

/// A scripted discharge. Time is the moment of initial contact. Strength
/// lies in (0, 1], and the default ignition/discharge/afterglow match upstream.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectedStrike {
    pub time: f64,
    pub geometry: StrikeGeometry,
    pub cloud: Option<DVec3>,
    pub strength: f64,
    pub width: Option<f64>,
    pub ignition: f64,
    pub discharge: f64,
    pub afterglow: f64,
}
impl Default for DirectedStrike {
    fn default() -> Self {
        Self {
            time: 0.,
            geometry: StrikeGeometry::default(),
            cloud: None,
            strength: 1.,
            width: None,
            ignition: 0.05,
            discharge: 0.135,
            afterglow: 0.36,
        }
    }
}
impl DirectedStrike {
    pub fn new(time: f64, start: DVec3, end: DVec3) -> Self {
        Self {
            time,
            geometry: StrikeGeometry {
                start,
                end,
                ..StrikeGeometry::default()
            },
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DirectedEvent {
    pub id: u32,
    pub strike: DirectedStrike,
    pub width: f64,
    pub from: f64,
    pub until: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPoint {
    pub position: DVec3,
    pub intensity: f64,
}
#[derive(Clone, Debug)]
pub struct DirectedLight {
    pub stroke: Stroke,
    pub active: bool,
    pub age: f64,
    pub cooling: f64,
    pub intensity: f64,
    pub color: [f64; 3],
    pub position: DVec3,
    pub points: Vec<LightPoint>,
    pub contact: Option<LightPoint>,
    pub cloud: LightPoint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    pub position: DVec3,
    pub distance: f64,
}

fn sections(channel: &Channel, count: usize) -> Vec<DVec3> {
    let trunk = &channel.paths[0];
    let mut marks = Vec::with_capacity(count);
    let mut i = 0;
    let mut passed = 0.;
    for n in 0..count {
        let goal = trunk.length * (n as f64 + 0.5) / count as f64;
        loop {
            let a = trunk.points[i];
            let b = trunk.points[i + 1];
            let d = a.distance(b);
            if passed + d >= goal || i == trunk.points.len() - 2 {
                marks.push(a + (b - a) * sat((goal - passed) / d.max(1e-9)));
                break;
            }
            passed += d;
            i += 1;
        }
    }
    marks
}

/// Timeline has no accumulated animation state: every light and channel is
/// available at arbitrary time, including jumps backwards and zero steps.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub events: Vec<DirectedEvent>,
    pub channels: Vec<Channel>,
    marks: Vec<Vec<DVec3>>,
}
impl Timeline {
    pub fn new(
        strikes: Vec<DirectedStrike>,
        light_points: usize,
        ground_at: Option<&dyn Fn(f64, f64) -> f64>,
    ) -> Result<Self, ChannelError> {
        if !(1..=16).contains(&light_points) {
            return Err(ChannelError::InvalidLights);
        }
        let mut events = Vec::with_capacity(strikes.len());
        let mut channels = Vec::with_capacity(strikes.len());
        let mut marks = Vec::with_capacity(strikes.len());
        for (i, strike) in strikes.into_iter().enumerate() {
            if !strike.time.is_finite()
                || !strike.strength.is_finite()
                || strike.strength <= 0.
                || strike.strength > 1.
                || [strike.ignition, strike.discharge, strike.afterglow]
                    .iter()
                    .any(|v| !v.is_finite() || *v <= 0.)
                || strike.width.is_some_and(|v| !v.is_finite() || v <= 0.)
            {
                return Err(ChannelError::InvalidTiming);
            }
            if strike.cloud.is_some_and(|p| !p.is_finite()) {
                return Err(ChannelError::NonFinite);
            }
            let channel = build_strike(&strike.geometry, ground_at)?;
            let width = strike
                .width
                .unwrap_or((channel.length * 0.0018).clamp(0.04, 1.));
            let from = strike.time - strike.ignition;
            let until = strike.time + strike.discharge + strike.afterglow;
            marks.push(sections(&channel, light_points));
            events.push(DirectedEvent {
                id: i as u32 + 1,
                strike,
                width,
                from,
                until,
            });
            channels.push(channel);
        }
        Ok(Self {
            events,
            channels,
            marks,
        })
    }

    /// A sustained discharge with the original monotonic return and cooling
    /// envelope. Light points distribute intensity uniformly along the arc.
    pub fn sample(&self, seconds: f64, index: usize) -> Option<DirectedLight> {
        if !seconds.is_finite() {
            return None;
        }
        let event = self.events.get(index)?;
        let s = &event.strike;
        let age = seconds - s.time;
        let active = age >= -s.ignition && age < s.discharge + s.afterglow;
        let cloud = s.cloud.unwrap_or(s.geometry.start);
        let mut stroke = Stroke {
            source: Strike {
                id: event.id,
                time: s.time,
                cloud,
                ground: dvec2(s.geometry.end.x, s.geometry.end.z),
                strength: s.strength,
            },
            ..Stroke::default()
        };
        let mut intensity = 0.;
        let mut cooling = 0.;
        if active {
            if age < 0. {
                let u = 1. + age / s.ignition;
                stroke.leader = u.sqrt();
                stroke.bolt = s.strength * 0.1 * u;
                stroke.charge = s.strength * 0.07 * u;
                intensity = s.strength * 0.03 * u;
            } else {
                stroke.leader = 1.;
                let x = sat(age / s.discharge);
                let y = sat((age - s.discharge) / s.afterglow);
                let rest = 1. - y;
                let pulse = (1. - 0.42 * ease(x)) * rest.powi(5);
                let glow = 0.8 * ease(sat(x * 1.4)) * rest.powf(1.8);
                cooling = y;
                stroke.return_stroke = s.strength * pulse;
                stroke.bolt = s.strength * pulse.max(0.58 * rest.powi(3));
                stroke.impact = s.strength * (1. - 0.3 * x) * rest.powf(2.4);
                stroke.afterglow = s.strength * glow;
                stroke.charge = s.strength * sat(0.64 * pulse + 0.5 * glow);
                intensity = s.strength * (pulse + 0.12 * glow);
            }
        }
        let fade = 1. - (1. - cooling).powi(2);
        let color = std::array::from_fn(|i| HOT[i] + (COOL[i] - HOT[i]) * fade);
        let marks = &self.marks[index];
        let count = marks.len() as f64;
        let position = marks.iter().copied().map(|p| p / count).sum();
        let points = marks
            .iter()
            .copied()
            .map(|position| LightPoint {
                position,
                intensity: intensity / count,
            })
            .collect();
        let contact = s.geometry.ground.then_some(LightPoint {
            position: s.geometry.end,
            intensity: stroke.impact,
        });
        Some(DirectedLight {
            stroke,
            active,
            age,
            cooling,
            intensity,
            color,
            position,
            points,
            contact,
            cloud: LightPoint {
                position: cloud,
                intensity: stroke.charge,
            },
        })
    }

    pub fn sample_all(&self, time: f64) -> Vec<DirectedLight> {
        (0..self.events.len())
            .filter_map(|i| self.sample(time, i))
            .collect()
    }

    pub fn strongest(&self, time: f64) -> Option<DirectedLight> {
        let mut best: Option<DirectedLight> = None;
        for light in self.sample_all(time) {
            if light.active
                && best
                    .as_ref()
                    .is_none_or(|b| light.stroke.charge > b.stroke.charge)
            {
                best = Some(light);
            }
        }
        best
    }

    /// Copy the automatic weather stroke, replacing it only when a directed
    /// discharge's charge is at least as strong. Weather fields live outside
    /// this independent numerical timeline.
    pub fn apply_to(&self, time: f64, weather: Stroke) -> Stroke {
        self.strongest(time)
            .filter(|light| light.stroke.charge >= weather.charge)
            .map_or(weather, |light| light.stroke)
    }

    /// Continuous closest point along the trunk, including its waypoints.
    pub fn closest(&self, index: usize, target: DVec3) -> Option<Closest> {
        if !target.is_finite() {
            return None;
        }
        let trunk = &self.channels.get(index)?.paths[0];
        let mut best = Closest {
            position: trunk.points[0],
            distance: f64::INFINITY,
        };
        for pair in trunk.points.windows(2) {
            let a = pair[0];
            let d = pair[1] - a;
            let u = sat((target - a).dot(d) / d.length_squared().max(1e-12));
            let position = a + u * d;
            let distance = target.distance(position);
            if distance < best.distance {
                best = Closest { position, distance };
            }
        }
        Some(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec3;

    fn event() -> DirectedStrike {
        DirectedStrike {
            time: 1.,
            geometry: StrikeGeometry {
                start: dvec3(-40., 340., -300.),
                end: dvec3(5., 2., -90.),
                seed: 4,
                ground: true,
                ..StrikeGeometry::default()
            },
            ..DirectedStrike::default()
        }
    }

    #[test]
    fn directed_timeline_matches_reference_and_returns_monotonic_pulse() {
        let timeline = Timeline::new(vec![event()], 4, None).unwrap();
        let light = timeline.sample(1.15, 0).unwrap();
        assert!(
            light.position.distance(dvec3(
                -26.032124994398878,
                172.49825672753423,
                -200.46570735754415
            )) < 1e-8
        );
        assert!((light.stroke.charge - 0.6705495466861392).abs() < 1e-12);
        assert!((light.intensity - 0.5577455565009382).abs() < 1e-12);
        assert!(
            (light.points.iter().map(|p| p.intensity).sum::<f64>() - light.intensity).abs() < 1e-12
        );
        assert!(!timeline.sample(1. - 2. / 30., 0).unwrap().active);
        assert!(timeline.sample(1. - 1. / 30., 0).unwrap().active);
        assert_eq!(timeline.sample(1., 0).unwrap().intensity, 1.);
        let mut previous = f64::INFINITY;
        let mut frames = 0;
        for i in 0..30 {
            let l = timeline.sample(1. + i as f64 / 30., 0).unwrap();
            assert!(l.stroke.return_stroke <= previous);
            previous = l.stroke.return_stroke;
            frames += usize::from(l.active);
        }
        assert!((12..=18).contains(&frames));
        assert_eq!(
            timeline
                .sample(1. + frames as f64 / 30., 0)
                .unwrap()
                .intensity,
            0.
        );
        assert_eq!(timeline.sample(1.15, 0).unwrap().intensity, light.intensity);
        assert_eq!(timeline.apply_to(1., Stroke::default()).source.id, 1);
        assert_eq!(timeline.apply_to(4., Stroke::default()).charge, 0.);
        assert!(timeline.closest(0, event().geometry.end).unwrap().distance < 1e-9);
        assert!(Timeline::new(
            vec![DirectedStrike {
                strength: 2.,
                ..event()
            }],
            4,
            None
        )
        .is_err());
    }
    #[test]
    fn strongest_strike_and_closest_waypoint_are_independent_of_sampling_order() {
        let via = dvec3(3., 3., 2.);
        let second = DirectedStrike {
            time: 1.1,
            strength: 0.6,
            geometry: StrikeGeometry {
                start: dvec3(200., 330., -300.),
                end: dvec3(9., 1., 30.),
                via: vec![via],
                seed: 9,
                ..StrikeGeometry::default()
            },
            ..DirectedStrike::default()
        };
        let timeline = Timeline::new(vec![event(), second], 3, None).unwrap();
        let best = timeline.strongest(1.1).unwrap();
        timeline.sample_all(0.);
        timeline.sample_all(9.);
        assert_eq!(
            timeline.strongest(1.1).unwrap().stroke.charge,
            best.stroke.charge
        );
        assert!(timeline.closest(1, via).unwrap().distance < 1e-9);
    }
}
