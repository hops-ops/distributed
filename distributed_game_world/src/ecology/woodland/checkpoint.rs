//! Sparse, lossless room checkpoint. This is private authority state,
//! never part of the replicated 6-bit scar or per-observer fire rows.
//! Floats retain their original bit patterns through JSON. A final length
//! prevents truncation on a record boundary from silently losing other fires.
use super::{
    wire::{put, Reader},
    *,
};
use crate::combustion::{Conditions, Ember, Reaction};

const FORMAT: u8 = b'2';
// At most 1600 sites with 14 nonzero floats, an additional flood
// residual at every site, 100 patch headers, and 24 in-flight brands.
const MAX_LENGTH: usize = 160_000;
const FOOTER: usize = 3;

fn float(out: &mut String, x: f32) {
    put(out, x.to_bits().into(), 6);
}

fn double(out: &mut String, x: f64) {
    put(out, x.to_bits(), 11);
}

fn write_site(out: &mut String, s: &Reaction) {
    let mut flags =
        u64::from(s.feeding) | (u64::from(s.reached) << 1) | (u64::from(s.quenched) << 2);
    let fields = [
        s.stock.green,
        s.stock.cured,
        s.stock.litter,
        s.stock.wood,
        s.shoots,
        s.gas,
        s.coal,
        s.bound,
        s.heat,
        s.release,
        s.glow,
        s.smoke,
        s.age,
        s.cool,
    ];
    for (n, &v) in fields.iter().enumerate() {
        flags |= u64::from(v != 0.) << (n + 3);
    }
    put(out, flags, 3);
    for v in fields {
        if v != 0. {
            float(out, v);
        }
    }
}

impl Reader<'_> {
    fn float(&mut self, max: f32) -> Option<f32> {
        let x = f32::from_bits(self.take(6)?.try_into().ok()?);
        (0. ..=max).contains(&x).then_some(x)
    }

    fn double(&mut self) -> Option<f64> {
        let value = f64::from_bits(self.take(11)?);
        (value.is_finite() && value >= 0.).then_some(value)
    }

    fn reaction(&mut self) -> Option<Reaction> {
        let flags = self.take(3)?;
        if flags >> 17 != 0 {
            return None;
        }
        let mut field = |i: u32, max| {
            if flags & (1 << (i + 3)) != 0 {
                self.float(max)
            } else {
                Some(0.)
            }
        };
        Some(Reaction {
            stock: FuelMass {
                green: field(0, 16.)?,
                cured: field(1, 16.)?,
                litter: field(2, 16.)?,
                wood: field(3, 16.)?,
            },
            shoots: field(4, 64.)?,
            gas: field(5, 64.)?,
            coal: field(6, 64.)?,
            bound: field(7, 1.)?,
            heat: field(8, 1.)?,
            release: field(9, 1.)?,
            glow: field(10, 1.)?,
            smoke: field(11, 1.)?,
            age: field(12, 65_535.)?,
            cool: field(13, 1_000_000.)?,
            feeding: flags & 1 != 0,
            reached: flags & 2 != 0,
            quenched: flags & 4 != 0,
        })
    }
}

struct Record {
    index: usize,
    moisture: f32,
    generation: u16,
    scar: Scar,
    sites: Vec<(usize, Reaction)>,
    soak: [f32; SITES],
}

struct State {
    tick: u64,
    revision: u32,
    steps: u64,
    seconds: f64,
    consumed: f64,
    carry: f64,
    embers: Vec<Ember>,
    cells: Vec<Record>,
}

impl State {
    fn read(data: &str) -> Option<Self> {
        if data.len() > MAX_LENGTH || data.as_bytes().first() != Some(&FORMAT) {
            return None;
        }
        let (content, length) = data
            .as_bytes()
            .split_at_checked(data.len().checked_sub(FOOTER)?)?;
        if Reader(length).take(FOOTER)? != content.len() as u64 {
            return None;
        }
        let mut r = Reader(content.get(1..)?);
        let tick = r.take(6)?;
        let revision = r.take(6)?.try_into().ok()?;
        let steps = r.take(11)?;
        if steps > u64::MAX / 2 {
            return None;
        }
        let seconds = r.double()?;
        let consumed = r.double()?;
        let carry = r.double()?;
        if carry > 1. / 60. {
            return None;
        }
        let count = r.take(1)? as usize;
        if count > flights::LOCAL_LIMIT {
            return None;
        }
        let mut embers = Vec::with_capacity(count);
        for _ in 0..count {
            let from = r.take(2)? as usize;
            let to = r.take(2)? as usize;
            if from >= CELLS || to >= CELLS {
                return None;
            }
            let e = Ember {
                from: [from % GRID, from / GRID],
                to: [to % GRID, to / GRID],
                progress: r.float(1.)?,
                life: r.float(10.)?,
                size: r.float(10.)?,
                heat: r.float(1.)?,
            };
            if e.life == 0. {
                return None;
            }
            embers.push(e);
        }
        let mut cells = Vec::new();
        let mut next = 0;
        while !r.0.is_empty() {
            let index = r.take(2)? as usize;
            if index >= CELLS || index < next {
                return None;
            }
            next = index + 1;
            let moisture = r.float(1.)?;
            let generation = r.take(3)?.try_into().ok()?;
            let scar = Scar {
                heat: r.float(1.)?,
                char: r.float(1.)?,
            };
            let flooded = u16::try_from(r.take(3)?).ok()?;
            let mut soak = [0.; SITES];
            for (j, water) in soak.iter_mut().enumerate() {
                if flooded & (1 << j) != 0 {
                    *water = r.float(1.)?;
                }
            }
            let mask = u16::try_from(r.take(3)?).ok()?;
            let mut sites = Vec::with_capacity(mask.count_ones() as usize);
            for j in 0..SITES {
                if mask & (1 << j) != 0 {
                    sites.push((j, r.reaction()?));
                }
            }
            cells.push(Record {
                index,
                moisture,
                generation,
                scar,
                sites,
                soak,
            });
        }
        Some(State {
            tick,
            revision,
            steps,
            seconds,
            consumed,
            carry,
            embers,
            cells,
        })
    }
}

impl Woodland {
    pub fn checkpoint(&self) -> String {
        if self.front.embers.is_empty()
            && self.bed.tiles.iter().enumerate().all(|(i, t)| {
                t.sites.is_none()
                    && t.soak == [0.; SITES]
                    && (self.front.moisture[i] - self.initial[i].moisture).abs() < 0.001
            })
        {
            // Historical-only rooms still use the existing precise scar.
            return String::new();
        }
        let mut out = String::from(FORMAT as char);
        put(&mut out, self.bed.tick, 6);
        put(&mut out, self.bed.publication.revision.into(), 6);
        put(&mut out, self.front.stats.fixed_steps, 11);
        double(&mut out, self.front.stats.time);
        double(&mut out, self.front.stats.fuel_consumed);
        double(&mut out, self.bed.carry);
        put(&mut out, self.front.embers.len() as u64, 1);
        for e in &self.front.embers {
            for [x, y] in [e.from, e.to] {
                put(&mut out, (y * GRID + x) as u64, 2);
            }
            for v in [e.progress, e.life, e.size, e.heat] {
                float(&mut out, v);
            }
        }
        for (i, t) in self.bed.tiles.iter().enumerate() {
            let m = self.front.moisture[i];
            let scar = self.exact_scar(i);
            if m == self.initial[i].moisture
                && scar == Scar::default()
                && t.sites.is_none()
                && t.soak == [0.; SITES]
            {
                continue;
            }
            put(&mut out, i as u64, 2);
            float(&mut out, m);
            put(&mut out, t.generation.into(), 3);
            float(&mut out, scar.heat);
            float(&mut out, scar.char);
            let mut flooded = 0u16;
            for (j, &water) in t.soak.iter().enumerate() {
                flooded |= u16::from(water > 0.) << j;
            }
            put(&mut out, flooded.into(), 3);
            for water in t.soak {
                if water > 0. {
                    float(&mut out, water);
                }
            }
            let mut changed = 0u16;
            if let Some(sites) = &t.sites {
                for (j, s) in sites.iter().enumerate() {
                    if s.reached || s.warm() {
                        changed |= 1 << j;
                    }
                }
            }
            put(&mut out, changed.into(), 3);
            if let Some(sites) = &t.sites {
                for (j, s) in sites.iter().enumerate() {
                    if changed & (1 << j) != 0 {
                        write_site(&mut out, s);
                    }
                }
            }
        }
        let length = out.len() as u64;
        put(&mut out, length, FOOTER);
        debug_assert!(out.len() <= MAX_LENGTH);
        out
    }

    /// Decode fully before replacing any state. Invalid or older snapshots
    /// can fall back to the existing precise and six-bit scar paths.
    pub fn restore_checkpoint(&mut self, encoded: &str, gap: f32) -> bool {
        if !gap.is_finite() {
            return false;
        }
        let Some(saved) = State::read(encoded) else {
            return false;
        };
        let now = self.bed.tick;
        self.front.reset();
        self.bed.incoming.iter_mut().for_each(Vec::clear);
        self.bed.outgoing.iter_mut().for_each(Vec::clear);
        self.front.stats.fixed_steps = saved.steps;
        self.front.stats.time = saved.seconds;
        self.front.stats.fuel_consumed = saved.consumed;
        self.front.embers = saved.embers;
        let skipped = (gap.max(0.) * 4.).round() as u64;
        self.bed.tick = saved.tick.max(now.saturating_sub(skipped));
        // The checkpoint sits at the end of that survey. A caller can
        // still supply an explicit tick for the next live integration.
        self.bed.external_time = false;
        self.bed.carry = saved.carry;
        self.bed.publication = wire::Publication::default();
        // Rebuilding the publication writes the first snapshot once,
        // preserving its revision on an instantaneous round trip.
        self.bed.publication.revision = if gap > 0. {
            saved.revision
        } else {
            saved.revision.saturating_sub(1)
        };
        for t in &mut self.bed.tiles {
            t.sites = None;
            t.generation = 0;
            t.soak.fill(0.);
            t.flux = BurnFlux::default();
        }
        for cell in saved.cells {
            let i = cell.index;
            let base = self.initial[i];
            if base.fuel <= 0.005 {
                continue;
            }
            self.front.moisture[i] = cell.moisture;
            let t = &mut self.bed.tiles[i];
            t.generation = cell.generation;
            t.soak = cell.soak;
            if cell.sites.is_empty() {
                self.front.heat[i] = cell.scar.heat;
                self.front.char[i] = base.fuel * cell.scar.char;
                self.front.fuel[i] = base.fuel - self.front.char[i];
            }
            for (j, s) in cell.sites {
                if t.ground[j].mass.total() > 0.005 {
                    t.wake(Scar::default())[j] = s;
                }
            }
        }
        self.awake = true;
        self.age_existing(gap);
        true
    }

    /// Unattended pockets exhaust their own fuel only. No neighbor wakeups,
    /// ember launches, or replay of an entire missed incident. Integrate
    /// short gaps at full resolution, then use bounded local burn-down.
    pub fn age_existing(&mut self, gap: f32) {
        if !self.awake {
            return;
        }
        let gap = gap.max(0.);
        self.bed.tick = self.bed.tick.saturating_add((gap * 4.).round() as u64);
        if gap > 0. {
            self.bed.incoming.iter_mut().for_each(Vec::clear);
            self.bed.outgoing.iter_mut().for_each(Vec::clear);
            self.front.embers.retain_mut(|e| {
                e.progress += gap / e.life;
                e.progress < 1.
            });
        }
        let decay = (-DRYING_RATE * gap).exp();
        let growth = 0.004 * self.bed.growth();
        self.awake = !self.front.embers.is_empty();
        self.front.stats.embers = self.front.embers.len();
        self.front.stats.burning = 0;
        self.front.stats.active = 0;
        for i in 0..CELLS {
            let base = self.initial[i];
            let m = self.front.moisture[i];
            if gap > 0. {
                self.front.moisture[i] = base.moisture + (m - base.moisture) * decay;
                self.bed.tiles[i].drain(decay);
            }
            if self.bed.tiles[i].sites.is_none() {
                let scar = self.exact_scar(i).after_sleep(gap);
                self.front.heat[i] = scar.heat;
                self.front.char[i] = scar.char * base.fuel;
                self.front.fuel[i] = base.fuel - self.front.char[i];
            } else {
                let t = &mut self.bed.tiles[i];
                t.flux = BurnFlux::default();
                let wet: [f32; SITES] =
                    std::array::from_fn(|j| t.moisture(j, base.moisture, self.front.moisture[i]));
                for (j, s) in t.sites.as_mut().unwrap().iter_mut().enumerate() {
                    let ground = t.ground[j];
                    let mut left = gap;
                    let mut steps = 0;
                    while s.warm() && left > 0. && steps < 360 {
                        let dt = left.min(if steps < 60 { 1. / 60. } else { 0.25 });
                        s.advance(
                            ground.mass,
                            Conditions {
                                dt,
                                incoming: 0.,
                                moisture: wet[j],
                                rain: 0.,
                                rate: ground.rate,
                            },
                            &mut t.flux,
                        );
                        if s.reached {
                            s.recover(ground.mass, dt, growth, &mut t.flux);
                        }
                        steps += 1;
                        left -= dt;
                    }
                    // Even an unusually slow log cannot freeze in flame
                    // once the bounded integration window has elapsed.
                    if left > 0. && s.warm() {
                        s.quench(&mut t.flux);
                    }
                    if left > 0. && s.reached {
                        s.recover(ground.mass, left, growth, &mut t.flux);
                    }
                    if gap > 0. && wet[j] <= SATURATION {
                        s.quenched = false;
                    }
                }
                self.front.stats.fuel_consumed +=
                    f64::from(t.flux.decomposed.total()) / SITES as f64;
                t.project(i, &mut self.front, base);
                if t.sites
                    .as_ref()
                    .is_some_and(|ss| ss.iter().all(|s| !s.reached && !s.warm()))
                {
                    t.sites = None;
                }
            }
            self.front.stats.burning +=
                usize::from(self.bed.tiles[i].sites.is_some() && self.front.heat[i] > 0.18);
            self.front.stats.active += usize::from(self.front.heat[i] > 0.025);
            self.awake |= self.bed.tiles[i].sites.is_some()
                || self.front.heat[i] > 0.
                || self.bed.tiles[i].soak.iter().any(|&v| v > 0.)
                || self.front.char[i] > 0.
                || self.front.moisture[i] > base.moisture + 0.02;
        }
        self.encode();
    }
}
