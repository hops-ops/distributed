//! Wet shore reservoirs, drainage and ice column heat balance. The hydraulic
//! bed and retained film are independent: a retreating front can expose a
//! wet bank, strand bubbles on it, and leave water in closed depressions.
use std::cmp::Ordering;
use std::collections::BinaryHeap;

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, Debug)]
pub struct FoamControls {
    pub amount: f32,
    pub lifetime: f32,
    pub wash_off: f32,
    pub absorption: f32,
}
impl Default for FoamControls {
    fn default() -> Self {
        Self {
            amount: 1.,
            lifetime: 1.,
            wash_off: 1.,
            absorption: 1.,
        }
    }
}

/// AnyWater's film and pore reservoir depths in millimetres, plus pinned
/// bubble coverage. Reservoir conductivity and capacity vary with grain.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drainage {
    pub skin: f32,
    pub pore: f32,
    pub foam: f32,
    pub previous_overlap: f32,
}
impl Drainage {
    pub fn advance(
        &mut self,
        dt: f32,
        depth: f32,
        grain: f32,
        foam: f32,
        speed: f32,
        settings: FoamControls,
    ) {
        let wet = (depth / 0.028).clamp(0., 1.);
        let overlap = (depth / 0.092).clamp(0., 1.);
        let swept = (self.previous_overlap - overlap).max(0.);
        self.previous_overlap = overlap;
        let capacity = 3.8 + 0.63 * grain;
        let conductivity = settings.absorption.max(0.) * (1.35 + 0.84 * grain);
        self.skin += (1.25 - self.skin) * wet;
        self.pore *= (-dt / 6.).exp();
        let absorbed = self
            .skin
            .min(dt * conductivity * (1. - self.pore / capacity).max(0.));
        self.pore += absorbed;
        self.skin = (self.skin - absorbed) * (-dt * (1. - wet) * 1.68).exp();
        // Slower waves leave more aerated film at the contact. A retreating
        // front deposits along the swept strip, even when it crosses a cell.
        let supply = (-((depth - 0.029) / 0.043).powi(2)).exp()
            * (0.59 + 0.41 * foam)
            * ((depth + 0.015) / 0.027).clamp(0., 1.)
            * (2.6 + 6.4 * (-speed.abs() * 6.).exp());
        let transfer = swept * (0.72 + 0.22 * grain) * (0.34 + 0.97 * foam);
        let rinse = ((depth - 0.05) / 0.086).clamp(0., 1.) * 9. * settings.wash_off.max(0.);
        let life = settings.lifetime.max(0.05)
            * (2.28 + 0.46 * grain + 0.61 * self.pore / capacity + 0.36 * self.skin);
        self.foam *= (-dt * (life.recip() + rinse)).exp();
        self.foam +=
            (1. - self.foam) * (1. - (-settings.amount.max(0.) * (dt * supply + transfer)).exp());
    }
}

/// Last flooding time produces a longer-lived wet film near the water table.
pub fn film_life(drying: f32, porosity: f32, above: f32, capillary: f32) -> f32 {
    drying * porosity * (1. + 2.5 * (-above.max(0.) / capillary.max(0.001)).exp())
}

#[derive(Clone, Copy)]
struct Edge {
    height: f32,
    index: usize,
}
impl Eq for Edge {}
impl PartialEq for Edge {
    fn eq(&self, other: &Self) -> bool {
        self.height.total_cmp(&other.height) == Ordering::Equal && self.index == other.index
    }
}
impl Ord for Edge {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .height
            .total_cmp(&self.height)
            .then_with(|| self.index.cmp(&other.index))
    }
}
impl PartialOrd for Edge {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Priority flood: smallest escape elevation to any boundary. Six neighbours
/// follow the diagonal used for the triangle heightfield.
pub fn depression_storage(ground: &[f32], columns: usize) -> Vec<f32> {
    assert!(columns >= 2 && ground.len() >= 2 * columns && ground.len().is_multiple_of(columns));
    let rows = ground.len() / columns;
    let mut queue = BinaryHeap::new();
    let mut spill = vec![f32::INFINITY; ground.len()];
    let push = |i: usize, water: f32, spill: &mut [f32], queue: &mut BinaryHeap<Edge>| {
        if spill[i].is_infinite() {
            let h = ground[i].max(water);
            spill[i] = h;
            queue.push(Edge {
                height: h,
                index: i,
            });
        }
    };
    for z in 0..rows {
        for x in 0..columns {
            if x == 0 || z == 0 || x == columns - 1 || z == rows - 1 {
                push(z * columns + x, f32::NEG_INFINITY, &mut spill, &mut queue);
            }
        }
    }
    while let Some(Edge { height, index }) = queue.pop() {
        let x = index % columns;
        let z = index / columns;
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (1, -1), (-1, 1)] {
            let nx = x as isize + dx;
            let nz = z as isize + dz;
            if nx >= 0 && nz >= 0 && (nx as usize) < columns && (nz as usize) < rows {
                push(
                    nz as usize * columns + nx as usize,
                    height,
                    &mut spill,
                    &mut queue,
                );
            }
        }
    }
    spill
        .iter()
        .zip(ground)
        .map(|(s, g)| (s - g).max(0.))
        .collect()
}

/// Thermal ice column adapted from WateryJS. Visual weather acceleration
/// is supplied by callers in days, rather than by baking time into this model.
#[derive(Clone, Copy, Debug)]
pub struct IceColumn {
    pub depth: f32,
    pub current: f32,
    pub temperature: f32,
    pub thickness: f32,
    pub snow: f32,
    pub film: f32,
    pub covered: bool,
    pub damage: f32,
}
impl IceColumn {
    pub fn new(depth: f32, current: f32) -> Self {
        Self {
            depth: depth.max(0.06),
            current: current.max(0.),
            temperature: 0.87,
            thickness: 0.,
            snow: 0.,
            film: 0.,
            covered: false,
            damage: 0.,
        }
    }
    pub fn thermal_step(&mut self, air: f32, sun: f32, snowfall: f32, days: f32) {
        let latent = 917. * 334000.;
        let water_capacity = 4186000. * self.depth;
        let resist = 0.084 + self.snow / 0.23 + self.thickness / 2.16;
        let reflected = if self.snow > 0.002 {
            0.77
        } else if self.thickness > 0.004 {
            0.39
        } else {
            0.13
        };
        let inflow = 2. + self.current * (94. + air.max(0.) * 4.);
        let mut energy = ((if self.covered { 0. } else { self.temperature }) - air) / resist;
        energy = (energy - sun * (1. - reflected) - inflow) * days.max(0.) * 86400.;
        if !self.covered && self.temperature > 0. && energy > 0. {
            let heat = self.temperature * water_capacity;
            self.temperature = ((heat - energy) / water_capacity).clamp(0., 9.);
            energy = (energy - heat).max(0.);
        }
        if !self.covered && air > -0.39 && energy > 0. {
            energy = 0.;
        }
        if energy < 0. {
            let slush = self.snow.min(-energy / (280. * 334000.));
            self.snow -= slush;
            energy += slush * 280. * 334000.;
            self.film += slush * 0.28 + self.thickness.min(-energy / latent);
        } else {
            self.film -= self.film.min(energy / latent);
        }
        self.thickness = (self.thickness + energy / latent).max(0.);
        self.covered = self.thickness > if self.covered { 0.00035 } else { 0.0022 };
        self.film = if self.covered {
            (self.film * (-days * 0.96).exp()).min(0.009)
        } else {
            0.
        };
        if self.covered {
            self.snow += snowfall.max(0.) * days;
        } else {
            self.snow = 0.;
            self.temperature = (self.temperature + (-energy).max(0.) / water_capacity).min(9.);
        }
        if air < 0. {
            self.damage = (self.damage - days * 0.32).max(0.);
        }
    }
    /// Thickness-squared flex strength and failure. A detached chip leaves a
    /// temporary lead which can close again as the column freezes.
    pub fn impact(&mut self, force: f32) -> bool {
        let stress = force.max(0.) * (0.016 / self.thickness.max(0.004)).powi(2);
        if self.covered && stress > 0.35 {
            self.damage = (self.damage + stress * 0.65).min(1.);
        }
        if self.covered && stress > 0.71 {
            self.thickness *= 0.48;
            self.covered = self.thickness > 0.0022;
            self.film = self.film.max(0.003);
            true
        } else {
            false
        }
    }
    pub fn openness(self) -> f32 {
        ramp(0.002, 0.016, self.thickness) * (1. - self.damage)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShoreForcing {
    pub level: f32,
    pub foam: f32,
    pub wind: f32,
    pub rain: f32,
    pub frost: f32,
    pub impact: f32,
}

#[derive(Clone, Copy, Debug)]
struct ShoreCell {
    ground: f32,
    spill: f32,
    grain: f32,
    held: f32,
    film_age: f32,
    high_water: f32,
    last_depth: f32,
    drain: Drainage,
    ice: IceColumn,
}

/// A small world-anchored grid for retained water, shore film, pinned foam
/// and ice. Call at a fixed step; the input closure supplies metric levels.
pub struct ShoreTile {
    cells: Vec<ShoreCell>,
}
impl ShoreTile {
    pub fn new(ground: &[f32], currents: &[f32], width: usize, seed: u32) -> Self {
        assert_eq!(ground.len(), currents.len());
        let storage = depression_storage(ground, width);
        let cells = ground
            .iter()
            .zip(currents)
            .zip(storage)
            .enumerate()
            .map(|(i, ((&ground, &current), storage))| {
                let grain =
                    (crate::variation(seed ^ i as u32) >> 8) as f32 * (2. / 16_777_216.) - 1.;
                ShoreCell {
                    ground,
                    spill: ground + storage,
                    grain,
                    held: 0.,
                    film_age: 1000.,
                    high_water: 0.,
                    last_depth: -ground,
                    drain: Drainage::default(),
                    ice: IceColumn::new(-ground, current),
                }
            })
            .collect();
        Self { cells }
    }
    /// Resurvey a deformed bed without resetting foam, drainage or ice
    /// elsewhere on the tile. A breach can lower the spill point of an
    /// untouched cell, so recalculate the whole catchment's capacity.
    pub fn set_ground(&mut self, ground: &[f32], width: usize) {
        assert_eq!(ground.len(), self.cells.len());
        for ((cell, &h), storage) in self
            .cells
            .iter_mut()
            .zip(ground)
            .zip(depression_storage(ground, width))
        {
            cell.spill = h + storage;
            cell.held = cell.held.min(storage);
            if cell.ground != h {
                cell.ground = h;
                cell.held = 0.;
                cell.film_age = 1000.;
                cell.high_water = 0.;
                cell.last_depth = -h;
                cell.drain = Drainage::default();
                cell.ice = IceColumn::new(-h, cell.ice.current);
            }
        }
    }

    /// Only an intermittently exposed bank needs a historical survey.
    /// Deep beds and ground beyond the maximum runup initialize directly
    /// from the ordinary current step.
    pub fn has_exposed_bank(&self) -> bool {
        self.cells
            .iter()
            .any(|c| (-0.16..=crate::ecology::MAX_RISE + 0.12).contains(&c.ground))
    }

    /// Recover recent inundation when a streamed tile has no current
    /// presentation history. The host provides current, six-second-old
    /// and eighteen-second-old stages relative to the same datum. Infer
    /// the most recent drying time on the intervening linear segments,
    /// without replaying hundreds of hydraulic steps at startup.
    pub fn seed_history(&mut self, mut levels: impl FnMut(usize) -> [f32; 3]) {
        for (i, c) in self.cells.iter_mut().enumerate() {
            if c.ground > crate::ecology::MAX_RISE + 0.12 {
                continue;
            }
            let [now, recent, older] = levels(i);
            let depth = now - c.ground;
            let previous = recent - c.ground;
            let early = older - c.ground;
            let high = now.max(recent).max(older);
            let age = if depth >= 0. {
                0.
            } else if previous > 0. {
                6. * (-depth / (previous - depth))
            } else if early > 0. {
                6. + 12. * (-previous / (early - previous))
            } else {
                1000.
            };
            let capacity = (c.spill - c.ground).clamp(0., 0.08);
            let captured = (high - c.ground).clamp(0., capacity);
            c.held = (captured - age * 0.0006).max(depth.clamp(0., capacity));
            c.film_age = if c.held > 0.006 { 0. } else { age };
            c.high_water = high;
            c.last_depth = depth;
            let wet = (depth.max(c.held - 0.006) / 0.028).clamp(0., 1.);
            let previous_overlap = ((high - c.ground) / 0.092).clamp(0., 1.);
            let overlap = (depth / 0.092).clamp(0., 1.);
            let pore_capacity = 3.8 + 0.63 * c.grain;
            c.drain = Drainage {
                skin: 1.25 * wet.max((-age * 1.68).exp()),
                pore: pore_capacity * 0.55 * (-age / 6.).exp(),
                foam: (previous_overlap - overlap).max(0.) * 0.64 * (-age / 2.9).exp(),
                previous_overlap: overlap,
            };
        }
    }

    pub fn advance(
        &mut self,
        dt: f32,
        settings: FoamControls,
        mut forcing: impl FnMut(usize) -> ShoreForcing,
    ) {
        for (i, c) in self.cells.iter_mut().enumerate() {
            // No need to simulate banks that are well above any runup.
            if c.ground > crate::ecology::MAX_RISE + 0.12 {
                continue;
            }
            let input = forcing(i);
            let level = input.level;
            let depth = level - c.ground;
            // Connected basins follow their actual water table, including
            // a drawdown below the nominal datum. Only the surveyed
            // depression capacity retains a pool after the front retreats.
            let capacity = (c.spill - c.ground).clamp(0., 0.08);
            let captured = depth.clamp(0., capacity);
            let remaining = (c.held - 0.0006 * settings.absorption.max(0.) * dt).max(0.);
            c.held = (remaining.max(captured) + input.rain * dt * 0.0006).min(capacity);
            let wet_depth = if c.held > 0.006 {
                depth.max(c.held - 0.006)
            } else {
                depth
            };
            if wet_depth > 0. || (depth > -0.008 && input.rain > 0.2) {
                c.film_age = 0.;
                c.high_water = c.high_water.max(level).max(c.ground);
            } else {
                c.film_age += dt;
            }
            let speed = (depth - c.last_depth) / dt.max(0.001);
            c.last_depth = depth;
            c.drain
                .advance(dt, wet_depth, c.grain, input.foam, speed, settings);
            if c.ground < 0.03 && (input.frost > 0. || c.ice.thickness > 0.) {
                let air = 12. - 25. * input.frost;
                c.ice.thermal_step(
                    air,
                    10. * (1. - input.frost),
                    0.005 * input.frost,
                    dt * 0.08,
                );
                if input.impact > 0. {
                    c.ice.impact(input.impact);
                }
            }
        }
    }
    /// Four floats consumed by water and bank shaders: wet film, pinned foam,
    /// shallow retained water (m) and fractional ice coverage.
    pub fn samples(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.cells.iter().map(|c| {
            let film = if c.ground > c.high_water {
                0.
            } else {
                (-c.film_age / film_life(4.5, 1. + 0.25 * c.grain, c.ground, 0.025)).exp()
            };
            let wet = film
                .max(c.drain.skin / 1.25)
                .max(c.drain.pore / (3.8 + 0.63 * c.grain));
            [wet.clamp(0., 1.), c.drain.foam, c.held, c.ice.openness()]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_breach_drains_a_depression_without_erasing_the_rest_of_the_shore() {
        let mut bed = [0.05, 0.05, 0.05, 0.05, 0., 0.05, 0.05, 0.05, 0.05];
        let mut shore = ShoreTile::new(&bed, &[0.; 9], 3, 8);
        shore.seed_history(|_| [0.07; 3]);
        let before = shore.samples().collect::<Vec<_>>();
        assert!(before[4][2] > 0.);
        assert!(before[0][0] > 0.);
        bed[5] = -0.2;
        shore.set_ground(&bed, 3);
        let after = shore.samples().collect::<Vec<_>>();
        assert_eq!(after[4][2], 0.);
        assert_eq!(after[0], before[0]);
        let fresh = ShoreTile::new(&bed, &[0.; 9], 3, 8);
        assert_eq!(after[5], fresh.samples().nth(5).unwrap());
    }

    #[test]
    fn flood_finds_lowest_rim() {
        let h = [2., 2., 2., 2., 0., 1., 2., 2., 2.];
        let d = depression_storage(&h, 3);
        assert_eq!(d[4], 1.);
        assert_eq!(d[5], 0.);
    }
    // WateryJS drainage.test.mjs: opposite corners are deliberately closed
    // because only one diagonal belongs to the surveyed triangular surface.
    #[test]
    fn drainage_follows_source_triangle_diagonal() {
        for (corner, expected) in [(0, 7.), (2, 0.), (6, 0.), (8, 7.)] {
            let mut h = [8., 8., 8., 8., 1., 8., 8., 8., 8.];
            h[corner] = 0.;
            assert_eq!(depression_storage(&h, 3)[4], expected);
        }
    }
    #[test]
    fn retained_foam_controls_change_the_same_wave() {
        let scene = |settings| {
            let mut state = Drainage::default();
            for _ in 0..5 {
                state.advance(1. / 16., 0.12, 0., 0.8, 0., settings);
            }
            state.advance(1. / 16., -0.01, 0., 0.6, 1., settings);
            for _ in 0..30 {
                state.advance(1. / 16., -0.2, 0., 0., 0., settings);
            }
            state.foam
        };
        let default = FoamControls::default();
        let normal = scene(default);
        assert_eq!(
            scene(FoamControls {
                amount: 0.,
                ..default
            }),
            0.
        );
        assert!(
            scene(FoamControls {
                lifetime: 3.,
                ..default
            }) > normal
        );
    }
    #[test]
    fn retreat_strands_foam_and_infiltration_then_dries() {
        let mut s = Drainage::default();
        let settings = FoamControls::default();
        for _ in 0..8 {
            s.advance(0.0625, 0.12, 0., 1., 0., settings);
        }
        s.advance(0.0625, -0.01, 0., 0.5, 1., settings);
        assert!(s.foam > 0.25 && s.pore > 0. && s.pore <= 3.8);
        let old = s.foam;
        for _ in 0..400 {
            s.advance(0.0625, -0.15, 0., 0., 0., settings);
        }
        assert!(s.foam < old * 0.01 && s.skin < 0.01);
    }
    #[test]
    fn changing_stage_wets_the_high_bank_and_drains_an_open_low_bank() {
        let controls = FoamControls::default();
        // 0.30m bank is inside the +0.26m flood and +0.12m bore envelope.
        let mut high = ShoreTile::new(&[0.30; 9], &[0.; 9], 3, 0);
        let mut low = ShoreTile::new(&[-0.02; 9], &[0.; 9], 3, 0);
        let force = |level| ShoreForcing {
            level,
            foam: 0.7,
            ..Default::default()
        };
        high.advance(0.1, controls, |_| force(0.36));
        low.advance(0.1, controls, |_| force(0.01));
        assert!(high.samples().nth(4).unwrap()[0] > 0.9);
        assert!(low.samples().nth(4).unwrap()[0] > 0.9);
        high.advance(0.1, controls, |_| force(0.18));
        let flooded_foam = high.samples().nth(4).unwrap()[1];
        assert!(flooded_foam > 0.1);
        for _ in 0..400 {
            high.advance(0.1, controls, |_| force(0.18));
            low.advance(0.1, controls, |_| force(-0.04));
        }
        let high = high.samples().nth(4).unwrap();
        let low = low.samples().nth(4).unwrap();
        assert!(high[0] < 0.1 && low[0] < 0.2, "{high:?} {low:?}");
        assert!(high[1] < flooded_foam * 0.01);
        assert_eq!(high[2], 0.);
        assert_eq!(low[2], 0.);
    }

    #[test]
    fn a_streamed_bank_recovers_recent_inundation_without_replaying_steps() {
        let mut tile = ShoreTile::new(&[0.20; 9], &[0.; 9], 3, 0);
        assert!(tile.has_exposed_bank());
        tile.seed_history(|i| {
            if i == 4 {
                [0.18, 0.28, 0.16]
            } else {
                [0.18, 0.19, 0.16]
            }
        });
        let wet = tile.samples().nth(4).unwrap();
        let dry = tile.samples().next().unwrap();
        assert!(wet[0] > 0.70 && wet[1] > 0.25, "{wet:?}");
        assert!(dry[0] < 0.001 && dry[1] < 0.001);
        assert_eq!(wet[2], 0.);
        for _ in 0..400 {
            tile.advance(0.1, FoamControls::default(), |_| ShoreForcing {
                level: 0.18,
                ..Default::default()
            });
        }
        let dry_later = tile.samples().nth(4).unwrap();
        assert!(dry_later[0] < 0.1 && dry_later[1] < 0.01);
        assert!(!ShoreTile::new(&[-1.; 9], &[0.; 9], 3, 0).has_exposed_bank());
    }

    #[test]
    fn only_closed_depressions_hold_depth_after_a_drawdown() {
        let mut ground = [0.04; 9];
        ground[4] = -0.03;
        let mut tile = ShoreTile::new(&ground, &[0.; 9], 3, 3);
        let controls = FoamControls::default();
        let force = |level| ShoreForcing {
            level,
            ..Default::default()
        };
        tile.advance(0.1, controls, |_| force(0.05));
        tile.advance(0.1, controls, |_| force(-0.04));
        let centre = tile.samples().nth(4).unwrap()[2];
        assert!((0.069..0.071).contains(&centre));
        assert_eq!(tile.samples().next().unwrap()[2], 0.);
    }
    #[test]
    fn column_freezes_fractures_and_melts() {
        let mut c = IceColumn::new(0.2, 0.);
        for _ in 0..40 {
            c.thermal_step(-8., 0., 0., 0.01);
        }
        assert!(c.covered && c.thickness > 0.004);
        let thickness = c.thickness;
        c.impact(10.);
        assert!(c.damage > 0. && c.thickness < thickness);
        for _ in 0..100 {
            c.thermal_step(18., 20., 0., 0.01);
        }
        assert!(!c.covered);
    }
}
