//! A metre of vegetation. All stocks use the same normalized dry-mass
//! units. Water delays decomposition. Only released vapour can make a
//! flame, and solid carbon can keep glowing after the vapour runs out.
//!
//! This is a compressed game clock, not an operational fire forecast.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FuelMass {
    pub green: f32,
    pub cured: f32,
    pub litter: f32,
    pub wood: f32,
}

impl FuelMass {
    pub fn total(self) -> f32 {
        self.green + self.cured + self.litter + self.wood
    }

    pub(crate) fn scale(self, by: f32) -> Self {
        Self {
            green: self.green * by,
            cured: self.cured * by,
            litter: self.litter * by,
            wood: self.wood * by,
        }
    }

    pub(crate) fn valid(self) -> bool {
        [self.green, self.cured, self.litter, self.wood]
            .into_iter()
            .all(|v| v.is_finite() && (0. ..=16.).contains(&v))
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.green += other.green;
        self.cured += other.cured;
        self.litter += other.litter;
        self.wood += other.wood;
    }
}

/// Integrated flows since the previous survey. No net-biomass subtraction:
/// recovery and oxidation can coexist with nearby fuel consumption.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BurnFlux {
    pub decomposed: FuelMass,
    pub gas_burned: f32,
    pub char_oxidized: f32,
    /// Inert mineral residue, dispersed gas and material extinguished by water.
    pub inert: f32,
    pub growth: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reaction {
    pub stock: FuelMass,
    /// New shoots cover black soil before they can sustain a flame.
    pub shoots: f32,
    pub gas: f32,
    pub coal: f32,
    /// Bound water in leaves responds much more slowly than surface wetness.
    pub bound: f32,
    pub heat: f32,
    pub release: f32,
    pub glow: f32,
    pub smoke: f32,
    pub age: f32,
    pub cool: f32,
    pub feeding: bool,
    pub reached: bool,
    pub quenched: bool,
}

pub(crate) const STEP: f32 = 1. / 60.;
const EPSILON: f32 = 0.000_01;

#[derive(Clone, Copy)]
pub(crate) struct Conditions {
    pub dt: f32,
    pub incoming: f32,
    pub moisture: f32,
    pub rain: f32,
    pub rate: f32,
}

impl Reaction {
    pub fn new(mass: FuelMass) -> Self {
        Self {
            stock: mass,
            bound: 1.,
            ..Self::default()
        }
    }

    pub fn remaining(&self) -> f32 {
        self.stock.total() + self.shoots
    }

    pub fn spent(&self, capacity: FuelMass) -> f32 {
        if capacity.total() <= EPSILON {
            return 0.;
        }
        (1. - self.remaining() / capacity.total()).clamp(0., 1.)
    }

    pub fn warm(&self) -> bool {
        self.heat > 0. || self.gas > 0. || self.coal > 0. || self.release > 0. || self.feeding
    }

    /// A new ignition needs a connected load of *available* dry matter.
    /// Neither a residual temperature nor a first green shoot buys a restart.
    pub fn receptive(&self, capacity: FuelMass) -> bool {
        let load = self.stock.total();
        load > 0.005 && load >= capacity.total() * 0.12 && !self.quenched
    }

    fn ignition(&self, moisture: f32) -> f32 {
        let dry = self.stock.cured + self.stock.litter;
        let grass = self.stock.green + dry;
        let fine = (dry / grass.max(0.01)).clamp(0., 1.);
        let shelter = (1. - 2.5 * fine).max(0.);
        let thatch = 0.26 + 0.54 * moisture + 0.45 * shelter * self.bound;
        if dry > 0.018 * grass.max(0.10) {
            thatch
        } else if self.stock.wood > 0.01 {
            0.57 + 0.40 * moisture
        } else if self.bound < 0.26 {
            0.52 + 0.67 * self.bound + 0.32 * moisture
        } else {
            // Green tissue must have dried enough to decompose before
            // it can be marked reached, even under a very hot spark.
            f32::INFINITY
        }
    }

    pub fn can_light(&self, capacity: FuelMass, energy: f32, moisture: f32) -> bool {
        energy.is_finite()
            && (0. ..=1.).contains(&moisture)
            && self.receptive(capacity)
            && energy.min(1.) >= self.ignition(moisture)
    }

    pub fn strike(
        &mut self,
        capacity: FuelMass,
        energy: f32,
        moisture: f32,
        flow: &mut BurnFlux,
    ) -> bool {
        if !self.can_light(capacity, energy, moisture) {
            return false;
        }
        let energy = energy.min(1.);
        if self.feeding {
            return true;
        }
        self.light(energy);
        // Model the initial flash as an actual debit, even when an action
        // lands between surveys. Repeated input cannot refill the gas pool.
        let mass = self.decompose(STEP * 0.24 * energy, capacity);
        self.convert(mass, 1., STEP, flow);
        self.release > 0.
    }

    fn light(&mut self, heat: f32) {
        self.heat = self.heat.max(heat);
        self.feeding = true;
        self.reached = true;
        self.age = 0.;
        self.cool = 0.;
    }

    pub fn quench(&mut self, flow: &mut BurnFlux) {
        flow.inert += self.coal + self.gas;
        self.coal = 0.;
        self.gas = 0.;
        self.heat = 0.;
        self.release = 0.;
        self.glow = 0.;
        self.smoke = 0.;
        self.feeding = false;
        self.quenched = self.reached;
        self.bound = 1.;
    }

    /// Reserve fine material, litter and slower coarse fuel independently.
    /// Fine leaves can stay green over a burning litter layer.
    fn decompose(&mut self, budget: f32, base: FuelMass) -> FuelMass {
        let take = |stock: &mut f32, amount: f32| {
            let used = amount.max(0.).min(*stock);
            *stock -= used;
            used
        };
        let fuel = &mut self.stock;
        let fine = fuel.cured + fuel.litter;
        let stem_share = fuel.cured / fine.max(EPSILON);
        let cured = take(&mut fuel.cured, budget * stem_share);
        let litter = take(&mut fuel.litter, (budget - cured) * 0.82);
        let live = if self.bound < 0.26 && self.heat >= 0.45 {
            take(&mut fuel.green, (budget - cured - litter).max(0.) * 0.92)
        } else {
            0.
        };
        let wood_rate = if self.heat > 0.46 || fine <= EPSILON {
            0.41
        } else {
            0.08
        };
        let wood = take(
            &mut fuel.wood,
            budget * wood_rate * (0.72 + 0.22 * base.wood).min(1.2),
        );
        FuelMass {
            cured,
            litter,
            green: live,
            wood,
        }
    }

    fn convert(&mut self, m: FuelMass, mixed: f32, dt: f32, flux: &mut BurnFlux) {
        // The same gram cannot become both a volatile and a glowing solid.
        let gas = 0.76 * m.cured + 0.67 * m.litter + 0.64 * m.green + 0.63 * m.wood;
        let carbon = 0.13 * m.cured + 0.22 * m.litter + 0.15 * m.green + 0.30 * m.wood;
        self.gas += gas;
        self.coal += carbon;
        flux.decomposed.add(m);
        flux.inert += m.total() - gas - carbon;
        let consumed = self.gas * mixed;
        self.gas -= consumed;
        flux.gas_burned += consumed;
        self.release = (consumed * (5.8 / dt)).min(1.);
    }

    /// Consume a fixed period using exposure from the *previous* step.
    /// No neighbor is allowed to spend this site's stock on its behalf.
    pub fn advance(&mut self, base: FuelMass, c: Conditions, flux: &mut BurnFlux) {
        let dt = c.dt;
        if self.reached {
            self.age = (self.age + dt).min(65_535.);
        }
        let rain = c.rain;
        let previous = self.heat;
        let evaporation = (previous * previous * 0.57 + c.incoming * 0.18) * (1. - rain);
        self.bound =
            (self.bound + dt * ((1. - self.bound) * (0.025 + rain) - evaporation)).clamp(0., 1.);
        let loss = previous * (0.40 + c.moisture * 0.72 + 3.6 * rain);
        let drive = c.incoming * (1. - 0.66 * c.moisture) + self.release * 1.27 + self.glow * 0.075;
        self.heat = (previous + dt * (drive - loss)).clamp(0., 1.);
        if !self.feeding
            && c.incoming > 0.04
            && self.receptive(base)
            && self.heat >= self.ignition(c.moisture)
            && rain <= 0.6
        {
            self.light(self.heat);
        }
        let mut used = FuelMass::default();
        if self.feeding && self.heat > 0.16 {
            let rate = c.rate * (1. - 0.93 * rain) * (1. - 0.45 * c.moisture);
            used = self.decompose(dt * rate * (0.66 + 0.34 * self.heat), base);
        }
        self.feeding &= used.total() > 0.;
        let woody = base.wood > 0.01;
        let mix_time = if woody {
            0.31
        } else {
            0.17 + 0.13 * base.litter.min(1.)
        };
        let oxygen = (1. - 0.84 * rain - 0.24 * c.moisture).max(0.08);
        self.convert(used, (1. - (-dt / mix_time).exp()) * oxygen, dt, flux);
        let dispersed = self.gas * (dt * (0.08 + rain * 2.4)).min(1.);
        self.gas -= dispersed;
        flux.inert += dispersed;
        let oxidation = if woody { 0.13 } else { 0.77 };
        let oxidized = self.coal * (1. - (-dt * oxidation).exp());
        self.coal -= oxidized;
        flux.char_oxidized += oxidized;
        self.glow = ((oxidized / dt) * if woody { 21. } else { 8. } * oxygen).min(1.);
        self.smoke = (self.glow * 0.69
            + self.release * (0.27 + 0.24 * c.moisture + 0.4 * rain)
            + dispersed / dt * 3.)
            .min(1.);
        if !self.feeding {
            if self.gas < EPSILON {
                flux.inert += self.gas;
                self.gas = 0.;
            }
            if self.coal < 0.000_4 {
                flux.inert += self.coal;
                self.coal = 0.;
            }
        }
        if self.heat < 0.001 && c.incoming == 0. {
            self.heat = 0.;
            // A completely cold, unlit leaf returns to the surveyed stand.
            // Keep this equilibrium independent of whether a neighboring
            // scar happens to keep the enclosing patch resident.
            if !self.reached {
                self.bound = 1.;
            }
        }
    }

    fn rest_period(base: FuelMass) -> f32 {
        if base.wood > 0.01 {
            34.
        } else {
            16.
        }
    }

    /// Rehydrate a historical loss without creating a fresh flame or
    /// undoing a later burn. Temperature can linger without combustible gas.
    pub fn absorb_history(&mut self, base: FuelMass, loss: f32, warmth: f32) -> bool {
        if base.total() <= 0.005 {
            return false;
        }
        let target = base.total() * (1. - loss.clamp(0., 1.));
        let consumed = self.remaining() > target;
        let hotter = !self.quenched && self.heat < warmth;
        if !consumed && !hotter {
            return false;
        }
        if consumed {
            let keep = target / self.remaining();
            self.stock = self.stock.scale(keep);
            self.shoots *= keep;
        }
        if hotter {
            self.heat = warmth;
        }
        if !self.reached && !self.warm() {
            // A cold legacy scar was already recovering when saved.
            self.cool = Self::rest_period(base);
        }
        self.reached = true;
        true
    }

    /// Growth is new biomass. Keep it out of the combustible stock while
    /// sparse, and only recruit a new cohort after a sustained cool period.
    pub fn recover(&mut self, base: FuelMass, seconds: f32, growth_rate: f32, flux: &mut BurnFlux) {
        let delay = Self::rest_period(base);
        if self.feeding || self.heat >= 0.045 || self.coal > 0. || self.gas > 0. {
            self.cool = 0.;
            return;
        }
        let start = self.cool;
        self.cool = (start + seconds).min(1_000_000.);
        let growing = (self.cool - delay).clamp(0., seconds);
        let available = (base.total() - self.remaining()).max(0.);
        let growth = (growing * growth_rate * base.total()).min(available);
        self.shoots += growth;
        flux.growth += growth;
        if growth >= available && self.reached && !self.warm() {
            *self = Self::new(base);
        } else if self.shoots >= base.total() * if base.wood > 0.01 { 0.55 } else { 0.33 } {
            // Mature recruits have the surveyed class mix of this season.
            self.stock.add(base.scale(self.shoots / base.total()));
            self.shoots = 0.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRY: Conditions = Conditions {
        dt: STEP,
        incoming: 0.,
        moisture: 0.12,
        rain: 0.,
        rate: 0.25,
    };
    const LEAVES: FuelMass = FuelMass {
        green: 0.85,
        cured: 0.,
        litter: 0.,
        wood: 0.,
    };
    const STRAW: FuelMass = FuelMass {
        green: 0.,
        cured: 0.85,
        litter: 0.,
        wood: 0.,
    };

    fn balanced(r: &Reaction, mass: FuelMass, flux: BurnFlux) {
        let stock = r.remaining();
        let used = flux.decomposed.total();
        let accounted = r.gas + r.coal + flux.gas_burned + flux.char_oxidized + flux.inert;
        assert!(r.stock.valid() && r.gas >= 0. && r.coal >= 0. && r.shoots >= 0.);
        assert!(
            (mass.total() + flux.growth - stock - used).abs() < 0.0001,
            "stock {stock}, lost {flux:?}, capacity {mass:?}"
        );
        assert!(
            (accounted - used).abs() < 0.0001,
            "converted {accounted}, used {used}"
        );
    }

    #[test]
    fn a_cold_unlit_leaf_agrees_with_the_sparse_restore_default() {
        let mut leaf = Reaction::new(LEAVES);
        let mut flow = BurnFlux::default();
        for _ in 0..60 {
            leaf.advance(
                LEAVES,
                Conditions {
                    incoming: 0.45,
                    ..DRY
                },
                &mut flow,
            );
        }
        assert!(!leaf.reached && leaf.warm() && leaf.bound < 0.95);
        for _ in 0..1200 {
            leaf.advance(LEAVES, DRY, &mut flow);
            if !leaf.warm() {
                break;
            }
        }
        assert!(!leaf.warm() && !leaf.reached);
        assert_eq!(leaf.bound, Reaction::new(LEAVES).bound);
        assert_eq!(leaf.stock, LEAVES);
        assert_eq!(flow.decomposed.total(), 0.);
    }

    #[test]
    fn a_spark_can_burn_litter_below_live_tips_but_drying_the_tips_takes_a_front() {
        let mut flux = BurnFlux::default();
        let mut green = Reaction::new(LEAVES);
        assert!(!green.strike(LEAVES, 0.48, 0.12, &mut flux));
        assert!(!green.strike(LEAVES, 1., 0.12, &mut flux));
        green.bound = 0.32;
        for energy in [1., 3., f32::NAN] {
            assert!(!green.strike(LEAVES, energy, 0.12, &mut flux));
            assert!(!green.feeding && !green.reached && green.release == 0.);
        }
        green.bound = 1.;
        let mut straw = Reaction::new(STRAW);
        assert!(!straw.strike(STRAW, 0.48, 0.67, &mut flux));
        assert!(straw.strike(STRAW, 0.48, 0.12, &mut flux));
        assert!(straw.release > 0.3);
        let layered = FuelMass {
            green: 0.75,
            litter: 0.10,
            ..FuelMass::default()
        };
        let mut bed = Reaction::new(layered);
        let mut flux = BurnFlux::default();
        assert!(bed.strike(layered, 0.85, 0.12, &mut flux));
        for _ in 0..120 {
            bed.advance(layered, DRY, &mut flux);
        }
        assert!(flux.decomposed.litter > 0.09 && flux.decomposed.green == 0.);
        assert_eq!(bed.stock.green, layered.green);
        balanced(&bed, layered, flux);

        let mut flux = BurnFlux::default();
        let strong = Conditions {
            incoming: 1.35,
            ..DRY
        };
        for _ in 0..20 {
            green.advance(LEAVES, strong, &mut flux);
        }
        assert!(green.heat > 0.2 && green.release == 0.);
        for _ in 0..160 {
            green.advance(LEAVES, strong, &mut flux);
        }
        assert!(flux.decomposed.green > 0.1 && green.release > 0.42);
        balanced(&green, LEAVES, flux);
    }

    #[test]
    fn the_gas_tail_runs_out_before_the_char_and_wood_outlasts_grass() {
        let log = FuelMass {
            wood: 1.65,
            ..Default::default()
        };
        for (mass, range) in [(STRAW, 2.8..5.), (log, 9.0..30.)] {
            let mut r = Reaction::new(mass);
            let mut flux = BurnFlux::default();
            assert!(r.strike(mass, 1., DRY.moisture, &mut flux));
            let mut residence = 0.;
            let mut gas_tail = false;
            let mut glow_only = false;
            for frame in 1..=60 * 60 {
                r.advance(mass, DRY, &mut flux);
                balanced(&r, mass, flux);
                if r.release > 0.025 {
                    residence = frame as f32 * STEP;
                }
                gas_tail |= r.stock.total() < 1e-6 && r.release > 0.02;
                glow_only |= r.release == 0. && r.glow > 0.01 && r.smoke > 0.;
            }
            eprintln!("fuel {mass:?}: gas residence {residence:.2}s");
            assert!(range.contains(&residence) && gas_tail && glow_only);
            assert_eq!(r.release, 0.);
            assert!(r.spent(mass) > 0.999);
        }
    }

    #[test]
    fn quench_preserves_mass_and_cool_dwell_prevents_an_ash_restart() {
        let mut r = Reaction::new(STRAW);
        let mut flux = BurnFlux::default();
        assert!(r.strike(STRAW, 1., 0.12, &mut flux));
        for _ in 0..230 {
            r.advance(STRAW, DRY, &mut flux);
        }
        assert!(r.coal > 0. && r.stock.total() < 0.001);
        r.quench(&mut flux);
        assert_eq!(r.gas + r.coal + r.heat + r.release + r.smoke + r.glow, 0.);
        r.quenched = false;
        r.recover(STRAW, 14., 0.004, &mut flux);
        assert_eq!(r.remaining(), 0.);
        r.heat = 0.05;
        r.recover(STRAW, 5., 0.004, &mut flux);
        r.heat = 0.;
        r.recover(STRAW, 16.25, 0.004, &mut flux);
        assert!((r.shoots / STRAW.total() - 0.001).abs() < 1e-6);
        assert!(!r.strike(STRAW, 1., 0.12, &mut flux));
        assert_eq!(r.release, 0.);
        r.recover(STRAW, 251., 0.004, &mut flux);
        assert!(!r.reached && r.receptive(STRAW));
        assert!(r.strike(STRAW, 0.7, 0.12, &mut flux));
        balanced(&r, STRAW, flux);
    }
}
