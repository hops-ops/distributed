//! A small fuel bed for a continuously fed brazier. Five coupled cells
//! exchange heat at 20 Hz. Wet wood must dry before the flame can spread.

const STEP: f32 = 0.05;

#[derive(Clone, Debug)]
pub struct Hearth {
    heat: [f32; 5],
    fuel: [f32; 5],
    moisture: [f32; 5],
    carry: f32,
}

impl Default for Hearth {
    fn default() -> Self {
        Self {
            heat: [0.25, 0.5, 1., 0.55, 0.36],
            fuel: [0.8; 5],
            moisture: [0.05; 5],
            carry: 0.,
        }
    }
}

impl Hearth {
    /// Advance the fire by elapsed seconds. Wind and precipitation are in
    /// 0..=1. A sheltered pilot coal keeps the centre alight.
    pub fn advance(&mut self, seconds: f32, wind: f32, precipitation: f32) {
        self.carry += seconds.clamp(0., 0.25);
        while self.carry >= STEP {
            self.carry -= STEP;
            let old = self.heat;
            for (i, &heat) in old.iter().enumerate() {
                let wet = &mut self.moisture[i];
                *wet = (*wet + STEP * (precipitation * 0.59 * (1. - *wet) - heat * 0.88 * *wet))
                    .clamp(0., 1.);
                let upwind = old[i.saturating_sub(1)];
                let downwind = old[(i + 1).min(4)];
                let flow = (upwind - heat) * (1.7 + wind) + (downwind - heat) * (1.7 - wind);
                let fuel = &mut self.fuel[i];
                let burn = (*fuel * 3.).min(1.) * ((heat - 0.12) * 4.).clamp(0., 1.) * (1. - *wet);
                *fuel = (*fuel - STEP * burn * 0.18).max(0.);
                if *fuel < 0.05 {
                    *fuel = 1.;
                    *wet = (*wet + 0.15).min(1.);
                }
                let power = burn * (1.12 + 0.3 * wind) + flow - heat * (1. + 0.22 * precipitation);
                self.heat[i] = (heat + STEP * power).clamp(if i == 2 { 0.85 } else { 0. }, 1.);
            }
        }
    }
    /// Per-cell radiance from upwind to downwind.
    pub fn heat(&self) -> [f32; 5] {
        self.heat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rain_suppresses_the_edges_and_the_coal_reignites_them() {
        let mut bed = Hearth::default();
        for _ in 0..100 {
            bed.advance(0.1, 0.3, 1.);
        }
        let soaked = bed.heat();
        assert!(soaked[2] >= 0.85 && soaked[0] < 0.65);
        for _ in 0..200 {
            bed.advance(0.1, 0.3, 0.);
        }
        assert!(bed.heat()[0] > soaked[0] && bed.heat()[4] > soaked[4]);
    }
}

mod catalog;
#[cfg(feature = "presentation")]
pub mod fireline;
#[cfg(feature = "presentation")]
mod fixture;
mod pyrolysis;
mod source;
mod spread;
mod thermal;
mod volcanic;

pub use catalog::*;
#[cfg(feature = "presentation")]
pub use fixture::*;
pub use pyrolysis::{BurnFlux, FuelMass};
pub(crate) use pyrolysis::{Conditions, Reaction, STEP as BURN_STEP};
pub use source::*;
pub use spread::*;
pub use thermal::*;
pub use volcanic::*;

/// Normalized simulation controls are artistic, in [0, 1]. Time and
/// positions use seconds and metres, following the source API.
pub(crate) fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub(crate) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
pub(crate) fn hash01(mut x: u32) -> f64 {
    // The FireyJS spread/thermal hash uses a second shift of 15 bits.
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    f64::from(x ^ (x >> 16)) / 4_294_967_296.
}
pub(crate) struct Random(u32);
impl Random {
    pub(crate) fn new(seed: u32) -> Self {
        Self(seed)
    }
    pub(crate) fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let s = self.0;
        let mut x = (s ^ (s >> 15)).wrapping_mul(s | 1);
        x ^= x.wrapping_add((x ^ (x >> 7)).wrapping_mul(x | 61));
        f64::from(x ^ (x >> 14)) / 4_294_967_296.
    }
}

#[cfg(all(test, feature = "presentation"))]
mod reference_tests {
    use super::*;
    fn near(a: f64, b: f64, epsilon: f64) {
        assert!((a - b).abs() < epsilon, "{a} != {b}");
    }
    #[test]
    fn source_catalog_and_fixture_geometry_are_complete() {
        assert_eq!(FirePreset::ALL.len(), 25);
        assert_eq!(PaletteId::ALL.len(), 14);
        assert_eq!(Quality::ALL.len(), 3);
        assert_eq!(fixture_names().count(), 17);
        assert_eq!(thruster_names().count(), 4);
        assert_eq!(metalwork_names().count(), 6);
        for n in FirePreset::ALL {
            assert_eq!(FirePreset::from_id(n.id()), Some(n));
            assert!(n.info().height > 0. && n.info().width > 0.);
        }
        for p in PaletteId::ALL {
            assert_eq!(PaletteId::from_id(p.id()), Some(p));
            assert!(p.info().core.iter().all(|v| v.is_finite()));
        }
        for preset in FIXTURE_NAMES {
            let a = fixture_mesh(preset, 6138, 0.9, 0.8).unwrap();
            let b = fixture_mesh(preset, 6138, 0.9, 0.8).unwrap();
            assert_eq!(
                a.geometry.positions,
                b.geometry.positions,
                "{}",
                preset.id()
            );
            assert_eq!(a.geometry.indices, b.geometry.indices);
            assert_eq!(a.geometry.positions.len(), a.geometry.colors.len());
            assert!(a.geometry.positions.iter().all(|v| v.is_finite()));
            assert!(a
                .geometry
                .indices
                .iter()
                .all(|&i| (i as usize) < a.geometry.positions.len() / 3));
            assert!(!a.geometry.indices.is_empty());
            assert!(!a.ports.is_empty());
        }
    }
    #[test]
    fn thermal_profiles_match_upstream_cpu_fixtures() {
        let expected = [
            [
                0.7243582487902106,
                0.,
                0.44288161586011343,
                0.9005443132725455,
                0.,
                0.5976961933595445,
            ],
            [
                0.5954692910482497,
                0.9613674827422385,
                0.,
                0.9957646471312013,
                0.,
                0.15314317208155553,
            ],
            [0.5183317856883287, 0., 0., 0., 0.4859064536556211, 0.],
            [
                0.6343846676531326,
                0.00304784072083208,
                0.,
                0.,
                0.6694851048136825,
                0.,
            ],
            [0.4232006075315307, 0., 0., 0., 0., 0.],
        ];
        for (m, reference) in ThermalMaterial::ALL.into_iter().zip(expected) {
            let mut body = ThermalBody::new(m, 91);
            let controls = ThermalControls {
                power: 0.83,
                cooling: 0.08,
                oxygen: 0.72,
            };
            let result = *body.step(2.3, controls).unwrap();
            for (a, b) in [
                result.heat,
                result.liquid,
                result.char,
                result.fuel,
                result.temper,
                result.flame,
            ]
            .into_iter()
            .zip(reference)
            {
                near(a, b, 1e-12);
            }
            body.reset();
            assert_eq!(result, *body.step(2.3, controls).unwrap());
        }
        let mut strip = ThermalStrip::new(ThermalMaterial::Steel, 5, 0., 0.34).unwrap();
        let state = strip
            .step(
                1.,
                StripControl::Cells(&[0., 0., 1., 0., 0.]),
                StripControl::Scalar(0.1),
            )
            .unwrap();
        for (&a, b) in state.iter().zip([
            0.,
            0.03218486160039902,
            0.27093058824539185,
            0.03218486160039902,
            0.,
        ]) {
            near(f64::from(a), b, 1e-7);
        }
    }
    #[test]
    fn spread_matches_upstream_front_and_ember_fixtures() {
        let mut front = FireFront::with_cells(
            FrontConfig {
                columns: 7,
                rows: 5,
                seed: 571,
                wind: [2., 0.5],
                radiation: 0.4,
                damage_cues: true,
                ..FrontConfig::default()
            },
            |_, _, _| FuelCell {
                char_threshold: 0.02,
                ..FuelCell::default()
            },
        )
        .unwrap();
        front.ignite(0., 0., 0., 1.).unwrap();
        front
            .step(
                0.75,
                FrontWeather {
                    rain: 0.08,
                    ..FrontWeather::default()
                },
            )
            .unwrap();
        assert_eq!(
            (
                front.stats.fixed_steps,
                front.stats.active,
                front.stats.burning
            ),
            (45, 34, 22)
        );
        near(front.stats.fuel_consumed, 0.8118412369121717, 1e-5);
        let actual = [
            front.heat[17],
            front.fuel[17],
            front.moisture[17],
            front.char[17],
            front.smoke[17],
            front.charred_at.as_ref().unwrap()[17],
            front.heat[18],
            front.heat[16],
        ];
        for (a, b) in actual.into_iter().zip([
            1.,
            0.6185224056243896,
            0.,
            0.20147772133350372,
            0.14700782299041748,
            0.0833333358168602,
            1.,
            0.5942573547363281,
        ]) {
            near(f64::from(a), b, 1e-5);
        }
        let mut embers = FireFront::with_cells(
            FrontConfig {
                columns: 17,
                rows: 7,
                seed: (-23_i32) as u32,
                wind: [5., 0.],
                ember_capacity: 48,
                ember_rate: 120.,
                ember_range: 4.,
                ember_lifetime: 0.6,
                ..FrontConfig::default()
            },
            |_, _, i| FuelCell {
                fuel: if i % 17 == 6 { 0. } else { 0.82 },
                ..FuelCell::default()
            },
        )
        .unwrap();
        embers.ignite(-4., 0., 0., 1.).unwrap();
        embers.step(0.8, FrontWeather::default()).unwrap();
        assert_eq!(
            (
                embers.stats.active,
                embers.stats.burning,
                embers.embers.len()
            ),
            (45, 26, 48)
        );
        let e = embers.embers[0];
        assert_eq!((e.from[0], e.to[0]), (8, 10));
        near(f64::from(e.progress), 0.11850304901599884, 1e-6);
        near(f64::from(e.life), 0.7032167911529541, 1e-6);
        assert!(embers
            .char
            .iter()
            .enumerate()
            .any(|(i, c)| i % 17 > 6 && *c > 0.001));
        assert_eq!(front.cell_at(1e200, 0.), None);
    }
    #[test]
    fn fuel_volume_and_splitting_match_upstream_seeded_bytes() {
        for (preset, expected, center, sum) in [
            (
                FirePreset::Campfire,
                0.9810682346455242,
                [
                    -0.007273150482866224,
                    0.24119982929654324,
                    -0.014447805336577423,
                ],
                304057_u64,
            ),
            (
                FirePreset::Brazier,
                1.1517841516804173,
                [
                    -0.0016384657886693175,
                    0.2560055578462254,
                    0.042164613461567135,
                ],
                330626,
            ),
            (
                FirePreset::Torch,
                1.0249838626904015,
                [
                    -0.013722866027882653,
                    0.24282400239126398,
                    -0.00884996534850383,
                ],
                158894,
            ),
        ] {
            let mut field = FuelField::new(6138, preset, Quality::Preview, 1);
            near(field.update(0.73), expected, 1e-10);
            for (a, b) in field.center.into_iter().zip(center) {
                near(a, b, 1e-10);
            }
            let checksum = field.bytes.iter().map(|&b| u64::from(b)).sum::<u64>();
            assert!(checksum.abs_diff(sum) < 10, "{checksum} != {sum}");
            let snapshot = field.bytes.clone();
            field.update(1.1);
            field.update(0.73);
            assert_eq!(field.bytes, snapshot);
        }
        let split = split_at(6138, 0, FirePreset::Brazier);
        near(split.position[0], 0.2406295877953614, 1e-8);
        near(split.position[2], -0.11986529341898576, 1e-8);
        near(split.time, 0.4399814243018907, 1e-12);
        near(split.strength, 0.6542401514139854, 1e-12);
        near(
            jet_supply(FirePreset::Dragon, 4.2),
            0.8053820471497452,
            1e-12,
        );
        near(
            jet_supply(FirePreset::Balloon, 0.4),
            0.9824555542259336,
            1e-12,
        );
    }
    #[test]
    fn source_ignition_cut_and_jet_supply_are_independent_of_frame_subdivision() {
        let mut source = FireSource::with_options(
            FirePreset::Gas,
            6138,
            FireOptions {
                cold_start: true,
                ..FireOptions::default()
            },
        )
        .unwrap();
        assert_eq!(source.state.power, 0.);
        assert_eq!(source.ports.len(), 28);
        source.update(0.1).unwrap();
        assert!(source.state.power > 0. && source.state.power < 1.);
        assert!(source.port_gain.iter().any(|&g| g < 0.1));
        source.update(1.).unwrap();
        assert!(source.state.power > 0.99);
        source.extinguish(1.);
        source.update(1.4).unwrap();
        assert!(source.state.power < 0.001);
        let mut jet = FireSource::with_options(
            FirePreset::Dragon,
            6138,
            FireOptions {
                repeat: true,
                ..FireOptions::default()
            },
        )
        .unwrap();
        jet.update(4.55).unwrap();
        assert_eq!(jet.state.valve, 0.);
        assert!(jet.state.power > 0.);
        assert!(jet
            .particles()
            .iter()
            .all(|p| p.position.iter().all(|v| v.is_finite())));
        let source = FireSource::new(FirePreset::Wall, 6138);
        assert_eq!(source.ports.len(), 9);
        let signals = read_fire_weather(
            FireWeatherSignals {
                wind_speed: Some(2.),
                wind_direction: Some(WindDirection::Vector([3., 4.])),
                rain: Some(2.),
                water_level: Some(3.),
                ..FireWeatherSignals::default()
            },
            false,
        );
        assert_eq!(signals.wind, Some([1.2, 1.6]));
        assert_eq!(signals.rain, Some(1.));
        assert_eq!(signals.water_level, None);
    }
    #[test]
    fn fixtures_can_burn_out_and_relight_metalwork_and_thrusters_are_stateful() {
        let mut candle = Fixture::new(FirePreset::Candle, 6138, 40., false).unwrap();
        candle.update(4.).unwrap();
        assert!(!candle.state.lit && candle.state.fuel < 0.03);
        candle.ignite();
        candle.update(4.3).unwrap();
        assert!(candle.state.lit && candle.state.fuel > 0.03);
        for p in MetalworkPreset::ALL {
            let mut m = Metalwork::new(p, 6138);
            m.update(2.5).unwrap();
            assert!(m.state.heat.is_finite());
            let mesh = m.geometry();
            assert!(!mesh.indices.is_empty() && mesh.positions.iter().all(|v| v.is_finite()));
            let elapsed = m.state.elapsed;
            m.extinguish();
            m.update(3.).unwrap();
            assert_eq!(m.state.elapsed, elapsed);
        }
        for p in ThrusterPreset::ALL {
            let mut t = Thruster::new(p, 6138);
            t.set(1.2, [0.6, -0.5], 0.4).unwrap();
            assert_eq!(t.gimbal, [0.39, -0.39]);
            t.update(1.2).unwrap();
            assert!(t.hot > 0.);
            assert!(!t.geometry().indices.is_empty());
        }
    }
    #[test]
    fn lava_freezes_and_ash_lobes_follow_the_authored_terrain() {
        for preset in [LavaPreset::Lava, LavaPreset::Magma] {
            let mut lava = LavaFlow::new(preset, 6138, Quality::Preview, 1., 0.95).unwrap();
            lava.update(2.).unwrap();
            assert!(lava.state.flow > 0.);
            let flow = lava.state.flow;
            let sample = lava.sample(0., 0.);
            assert!(sample.heat > 0.7 && sample.liquid > 0.4);
            for (x, z) in [(0., 0.), (-0.71, 3.), (6., 9.), (1.15, -7.62)] {
                let skin = lava.sample_skin(x, z);
                let mesh = lava.sample(x, z);
                assert_eq!(
                    [skin.stream, skin.heat, skin.liquid, skin.cap],
                    [mesh.stream, mesh.heat, mesh.liquid, mesh.cap]
                );
            }
            let mesh = lava.mesh(12, 16);
            assert_eq!(mesh.positions.len() / 3, mesh.band.len() / 4);
            assert!(mesh.positions.iter().all(|v| v.is_finite()));
            lava.extinguish(1.);
            lava.update(42.).unwrap();
            assert!(lava.state.crust > 0.85 && lava.state.liquid < 0.05 && lava.state.flow >= flow);
        }
        let route = vec![
            [0., 10., -16.],
            [-1., 6., -9.],
            [1., 1.3, 1.],
            [0., 0., 13.],
        ];
        let mut ash = AshFlow::new(6138, Quality::Preview, route, 9., 8.).unwrap();
        ash.update(4., |_, _| Some(0.)).unwrap();
        assert!(ash.state.progress > 0.2 && ash.state.progress < 0.8);
        assert!(!ash.lobes.is_empty());
        let volume = ash.volume([9, 9, 9], [-12., -1., -19.], [24., 15., 36.]);
        assert!(volume.as_chunks::<4>().0.iter().any(|p| p[0] > 0));
        let front = ash.state.front;
        ash.extinguish();
        ash.update(7., |_, _| Some(0.)).unwrap();
        assert_eq!(ash.state.front, front);
        assert_eq!(ash.state.power, 0.);
    }
    #[test]
    fn source_turbulence_and_ash_gradient_atlas_match_reference_bytes() {
        let flow = flow_texture();
        assert_eq!(flow.len(), 1048576);
        assert_eq!(
            &flow[..16],
            &[201, 196, 116, 109, 192, 190, 120, 113, 178, 183, 124, 129, 171, 183, 124, 156]
        );
        assert_eq!(flow.iter().map(|&b| u64::from(b)).sum::<u64>(), 132709292);
        let ash = ash_relief_texture();
        assert_eq!(ash.len(), 1048576);
        assert_eq!(
            &ash[..16],
            &[43, 69, 200, 104, 79, 33, 178, 136, 107, 43, 186, 153, 134, 55, 189, 177]
        );
        assert_eq!(ash.iter().map(|&b| u64::from(b)).sum::<u64>(), 135412505);
    }
}
