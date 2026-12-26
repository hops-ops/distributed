//! Shallow-water swash, reservoir connections and falling sheets. Host code
//! may keep these metric solvers coupled to a physical level independent of
//! decorative water geometry.
const G: f32 = 9.81;

#[derive(Clone, Copy, Default, Debug)]
pub struct FlowCell {
    pub depth: f32,
    pub momentum: [f32; 2],
    pub foam: f32,
    pub wetness: f32,
}

/// Nonlinear shallow-water equations on a surveyed bed. Hydrostatic face
/// reconstruction preserves a lake at rest and handles dry cells; a Rusanov
/// flux transports volume, momentum and foam through the same face.
pub struct SwashGrid {
    width: usize,
    height: usize,
    cell: f32,
    bed: Vec<f32>,
    pub state: Vec<FlowCell>,
    delta: Vec<[f32; 4]>,
    pub friction: f32,
    pub infiltration: f32,
    pub foam_lifetime: f32,
}
impl SwashGrid {
    pub fn new(width: usize, height: usize, cell: f32, bed: Vec<f32>, level: f32) -> Self {
        assert!(
            width >= 2 && height >= 2 && width.checked_mul(height) == Some(bed.len()) && cell > 0.
        );
        let state = bed
            .iter()
            .map(|y| FlowCell {
                depth: (level - y).max(0.),
                ..FlowCell::default()
            })
            .collect();
        Self {
            width,
            height,
            cell,
            delta: vec![[0.; 4]; bed.len()],
            state,
            bed,
            friction: 0.0042,
            infiltration: 0.0023,
            foam_lifetime: 6.,
        }
    }
    pub fn volume(&self) -> f32 {
        self.state
            .iter()
            .map(|c| c.depth * self.cell * self.cell)
            .sum()
    }
    /// Supply a local sheet/impact wave (volume in m³), together with a
    /// horizontal velocity. Flux limiting prevents negative donor depth.
    pub fn add_water(&mut self, index: usize, volume: f32, velocity: [f32; 2]) {
        let c = &mut self.state[index];
        let h = (volume / (self.cell * self.cell)).max(-c.depth);
        c.depth += h;
        for (m, v) in c.momentum.iter_mut().zip(velocity) {
            *m += h * v;
        }
    }
    /// Move the surveyed equilibrium depth without losing a travelling
    /// wave's excess volume or manufacturing momentum when the catchment
    /// draws down. The host retains the baseline separately from the
    /// transient bore so a changed stage cannot become a phantom wave.
    pub fn follow_stage(&mut self, baseline: &mut [f32], mut depth_at: impl FnMut(usize) -> f32) {
        assert_eq!(baseline.len(), self.state.len());
        for (i, (cell, previous)) in self.state.iter_mut().zip(baseline).enumerate() {
            let next = depth_at(i).max(0.);
            let depth = (cell.depth + next - *previous).max(0.);
            if depth < cell.depth {
                let fraction = depth / cell.depth.max(0.0001);
                cell.momentum = cell.momentum.map(|m| m * fraction);
                cell.foam *= fraction;
            }
            cell.depth = depth;
            *previous = next;
        }
    }

    pub fn advance(&mut self, dt: f32) {
        let mut left = dt.clamp(0., 1.);
        while left > 1e-6 {
            let speed = self
                .state
                .iter()
                .map(|c| {
                    c.momentum[0].hypot(c.momentum[1]) / c.depth.max(0.001) + (G * c.depth).sqrt()
                })
                .fold(0.1_f32, f32::max);
            let step = left.min(self.cell * 0.18 / speed).max(1e-6);
            self.step(step);
            left -= step;
        }
    }
    fn face(&mut self, a: usize, b: usize, axis: usize, dt: f32) {
        let l = self.state[a];
        let r = self.state[b];
        let crest = self.bed[a].max(self.bed[b]);
        let hl = (self.bed[a] + l.depth - crest).max(0.);
        let hr = (self.bed[b] + r.depth - crest).max(0.);
        let ul = l.momentum.map(|m| m / l.depth.max(0.0001));
        let ur = r.momentum.map(|m| m / r.depth.max(0.0001));
        let speed = (ul[axis].abs() + (G * hl).sqrt()).max(ur[axis].abs() + (G * hr).sqrt());
        let conserved = |c: FlowCell, h: f32, u: [f32; 2]| {
            [h, h * u[0], h * u[1], c.foam * h / c.depth.max(1e-4)]
        };
        let cl = conserved(l, hl, ul);
        let cr = conserved(r, hr, ur);
        let flux = |c: [f32; 4], u: [f32; 2]| {
            let mut f = c.map(|q| q * u[axis]);
            f[axis + 1] += 0.5 * G * c[0] * c[0];
            f
        };
        let fl = flux(cl, ul);
        let fr = flux(cr, ur);
        let scale = dt / self.cell;
        let mut face: [f32; 4] =
            std::array::from_fn(|i| 0.5 * (fl[i] + fr[i] - speed * (cr[i] - cl[i])) * scale);
        // Each cell has four neighbours; reserve at most a quarter of the
        // donor's depth for any one face, including under strong run-up.
        let limited = face[0].clamp(-0.25 * r.depth, 0.25 * l.depth);
        if face[0] != 0. {
            let gain = limited / face[0];
            face[0] = limited;
            face[3] *= gain;
        }
        for (i, f) in face.iter().enumerate() {
            self.delta[a][i] -= f;
            self.delta[b][i] += f;
        }
        self.delta[a][axis + 1] -= 0.5 * G * (l.depth * l.depth - hl * hl) * scale;
        self.delta[b][axis + 1] += 0.5 * G * (r.depth * r.depth - hr * hr) * scale;
        // A bore creates foam proportional to convergence and a depth jump.
        let convergence = (ul[axis] - ur[axis]).max(0.);
        let birth = dt * convergence * (hl - hr).abs() * 1.1;
        self.delta[a][3] += birth * 0.5;
        self.delta[b][3] += birth * 0.5;
    }
    fn step(&mut self, dt: f32) {
        self.delta.fill([0.; 4]);
        for z in 0..self.height {
            for x in 0..self.width {
                let i = z * self.width + x;
                if x + 1 < self.width {
                    self.face(i, i + 1, 0, dt);
                } else {
                    self.delta[i][1] -= 0.5 * G * self.state[i].depth.powi(2) * dt / self.cell;
                }
                if x == 0 {
                    self.delta[i][1] += 0.5 * G * self.state[i].depth.powi(2) * dt / self.cell;
                }
                if z + 1 < self.height {
                    self.face(i, i + self.width, 1, dt);
                } else {
                    self.delta[i][2] -= 0.5 * G * self.state[i].depth.powi(2) * dt / self.cell;
                }
                if z == 0 {
                    self.delta[i][2] += 0.5 * G * self.state[i].depth.powi(2) * dt / self.cell;
                }
            }
        }
        for (i, c) in self.state.iter_mut().enumerate() {
            c.depth = (c.depth + self.delta[i][0]).max(0.);
            let before = c.depth;
            c.depth = (before - dt * self.infiltration * (1. - c.wetness).clamp(0., 1.)).max(0.);
            if c.depth < 0.0001 {
                c.momentum = [0.; 2];
            } else {
                for j in 0..2 {
                    c.momentum[j] += self.delta[i][j + 1];
                }
                let speed = c.momentum[0].hypot(c.momentum[1]) / c.depth;
                let damp = 1.
                    / (1.
                        + dt * (self.friction * speed / c.depth.max(0.001)
                            + 6e-6 / c.depth.max(0.001).powi(2)));
                for m in &mut c.momentum {
                    *m *= damp * c.depth / before.max(1e-6);
                }
            }
            c.foam =
                (c.foam + self.delta[i][3]).max(0.) * (-dt / self.foam_lifetime.max(0.01)).exp();
            c.foam = c.foam.min(c.depth + 0.01);
            c.wetness = if c.depth > 0.0006 {
                1.
            } else {
                c.wetness * (-dt / 18.).exp()
            };
        }
    }
}

/// Prismatic reservoirs connected by free/drowned weirs. The delay queue
/// stores actual water in flight; the volume ledger includes all pipes.
#[derive(Clone, Copy, Debug)]
pub struct Reservoir {
    pub area: f64,
    pub floor: f64,
    pub volume: f64,
    pub source: f64,
}
impl Reservoir {
    pub fn level(self) -> f64 {
        self.floor + self.volume / self.area
    }
}
#[derive(Clone, Debug)]
pub struct Connection {
    pub from: usize,
    pub to: usize,
    pub sill: f64,
    pub width: f64,
    pub coefficient: f64,
    delay: usize,
    fraction: f64,
    queue: Vec<f64>,
}
impl Connection {
    pub fn new(from: usize, to: usize, sill: f64, width: f64, delay_seconds: f64) -> Self {
        assert!((0. ..=600.).contains(&delay_seconds) && width > 0. && from != to);
        let steps = delay_seconds * 60.;
        let delay = steps.floor() as usize;
        Self {
            from,
            to,
            sill,
            width,
            coefficient: 0.41,
            delay,
            fraction: steps - delay as f64,
            queue: vec![0.; delay + 2],
        }
    }
}
pub struct WaterNetwork {
    pub bodies: Vec<Reservoir>,
    pub connections: Vec<Connection>,
    tick: usize,
    remainder: f64,
    pub supplied: f64,
    pub drained: f64,
}
impl WaterNetwork {
    pub fn new(bodies: Vec<Reservoir>, connections: Vec<Connection>) -> Self {
        assert!(bodies.iter().all(|b| b.area > 0. && b.volume >= 0.));
        assert!(connections.iter().all(|c| c.from < bodies.len()
            && c.to < bodies.len()
            && c.sill >= bodies[c.from].floor));
        Self {
            bodies,
            connections,
            tick: 0,
            remainder: 0.,
            supplied: 0.,
            drained: 0.,
        }
    }
    pub fn total_volume(&self) -> f64 {
        self.bodies.iter().map(|b| b.volume).sum::<f64>()
            + self.connections.iter().flat_map(|e| &e.queue).sum::<f64>()
    }
    pub fn advance(&mut self, dt: f64) {
        self.remainder += dt.clamp(0., 60.);
        while self.remainder >= 1. / 60. {
            self.step();
            self.remainder -= 1. / 60.;
        }
    }
    fn step(&mut self) {
        let mut volumes: Vec<_> = self
            .connections
            .iter()
            .map(|e| {
                let a = self.bodies[e.from];
                let b = self.bodies[e.to];
                let above = (a.level() - e.sill).max(0.);
                let head = (a.level() - e.sill.max(b.level())).max(0.);
                let q =
                    e.coefficient * e.width * (2. * 9.81_f64).sqrt() * above * head.sqrt() / 60.;
                // A receiver below the sill still rises. Stop at equal
                // surface heights or the donor's sill, whichever comes first.
                let equal = (a.level() - b.level()).max(0.) / (1. / a.area + 1. / b.area);
                q.min(equal).min(above * a.area)
            })
            .collect();
        // The highest outlets may withdraw only the water over their sill.
        // Group equal sill heights before scaling to preserve order independence.
        for (index, body) in self.bodies.iter().enumerate() {
            let mut outlets: Vec<_> = self
                .connections
                .iter()
                .enumerate()
                .filter_map(|(i, e)| (e.from == index).then_some(i))
                .collect();
            outlets.sort_by(|&a, &b| {
                self.connections[b]
                    .sill
                    .total_cmp(&self.connections[a].sill)
            });
            let mut used = 0.;
            let mut cursor = 0;
            while cursor < outlets.len() {
                let first = cursor;
                let sill = self.connections[outlets[cursor]].sill;
                while cursor < outlets.len() && self.connections[outlets[cursor]].sill == sill {
                    cursor += 1;
                }
                let group = &outlets[first..cursor];
                let demand: f64 = group.iter().map(|&i| volumes[i]).sum();
                let available = ((body.level() - sill) * body.area - used).max(0.);
                let scale = if demand > available {
                    available / demand
                } else {
                    1.
                };
                for &i in group {
                    volumes[i] *= scale;
                }
                used += demand * scale;
            }
        }
        let mut demands = vec![0.; self.bodies.len()];
        for (i, b) in self.bodies.iter().enumerate() {
            demands[i] = (-b.source / 60.).max(0.);
        }
        for (e, v) in self.connections.iter().zip(&volumes) {
            demands[e.from] += v;
        }
        let scales: Vec<_> = self
            .bodies
            .iter()
            .zip(demands)
            .map(|(b, d)| if d > b.volume { b.volume / d } else { 1. })
            .collect();
        for (i, b) in self.bodies.iter_mut().enumerate() {
            let supply = b.source.max(0.) / 60.;
            let drain = (-b.source).max(0.) / 60. * scales[i];
            b.volume += supply - drain;
            self.supplied += supply;
            self.drained += drain;
        }
        // Apply previously dispatched water before bounding new transfers.
        for e in &mut self.connections {
            let slot = self.tick % e.queue.len();
            self.bodies[e.to].volume += std::mem::take(&mut e.queue[slot]);
        }
        for (e, amount) in self.connections.iter().zip(&mut volumes) {
            *amount *= scales[e.from];
        }
        self.limit_transfers(&mut volumes);
        for (e, amount) in self.connections.iter_mut().zip(volumes) {
            self.bodies[e.from].volume -= amount;
            let n = e.queue.len();
            let slot = (self.tick + e.delay) % n;
            e.queue[slot] += amount * (1. - e.fraction);
            e.queue[(slot + 1) % n] += amount * e.fraction;
            let arrival = &mut e.queue[self.tick % n];
            self.bodies[e.to].volume += *arrival;
            *arrival = 0.;
        }
        self.tick += 1;
    }

    // Each immediate link must still run downhill after all its donor's
    // withdrawals and all its receiver's inflows. Bound both sets together.
    // Ignoring counterflows is conservative and keeps link order immaterial.
    fn limit_transfers(&self, volumes: &mut [f64]) {
        if !self.connections.iter().any(|e| e.delay == 0) {
            return;
        }
        let mut fall = vec![0.; self.bodies.len()];
        let mut rise = vec![0.; self.bodies.len()];
        for (e, &v) in self.connections.iter().zip(volumes.iter()) {
            fall[e.from] += v / self.bodies[e.from].area;
            if e.delay == 0 {
                rise[e.to] += v * (1. - e.fraction) / self.bodies[e.to].area;
            }
        }
        let mut send = vec![1.0_f64; self.bodies.len()];
        let mut receive = send.clone();
        for (e, &v) in self.connections.iter().zip(volumes.iter()) {
            if e.delay != 0 || v == 0. {
                continue;
            }
            let head = self.bodies[e.from].level() - self.bodies[e.to].level();
            let fraction = head.max(0.) / (fall[e.from] + rise[e.to]);
            send[e.from] = send[e.from].min(fraction);
            receive[e.to] = receive[e.to].min(fraction);
        }
        for (e, v) in self.connections.iter().zip(volumes) {
            let cap = if e.delay == 0 { receive[e.to] } else { 1. };
            *v *= send[e.from].min(cap);
        }
    }
}

/// Ballistic spillway/curtain with a contracting sheet and an entrained
/// plunge pool. Coordinates are distance along the fall and height.
#[derive(Clone, Copy, Debug)]
pub struct Spillway {
    pub lip: f32,
    pub basin: f32,
    pub width: f32,
    pub discharge: f32,
    pub exit_speed: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct FallingSheet {
    pub position: [f32; 2],
    pub velocity: [f32; 2],
    pub thickness: f32,
    pub aeration: f32,
}
impl Spillway {
    pub fn flight(self) -> f32 {
        (2. * (self.lip - self.basin).max(0.) / G).sqrt()
    }
    pub fn sample(self, age: f32) -> FallingSheet {
        let t = age.clamp(0., self.flight());
        let vy = -G * t;
        let speed = self.exit_speed.hypot(vy).max(0.01);
        let thickness = self.discharge.max(0.) / (self.width.max(0.01) * speed);
        FallingSheet {
            position: [self.exit_speed * t, self.lip - 0.5 * G * t * t],
            velocity: [self.exit_speed, vy],
            thickness,
            aeration: (1. - (-t * 2.5).exp()) * (1. + speed * 0.1).min(1.5) / 1.5,
        }
    }
    pub fn plunge_energy(self) -> f32 {
        0.5 * self.discharge.max(0.)
            * 1000.
            * (self.exit_speed.powi(2) + (G * self.flight()).powi(2))
    }
}

/// A trochoidal breaker profile may overhang. Intersect its folded polygon
/// with a vertical ray to recover all liquid intervals beneath the lip.
pub fn breaker_column(profile: &[[f32; 2]], x: f32, bed: f32) -> Vec<[f32; 2]> {
    let mut cuts = Vec::new();
    for edge in profile.windows(2) {
        let [a, b] = [edge[0], edge[1]];
        if (a[0] <= x && x < b[0]) || (b[0] <= x && x < a[0]) {
            cuts.push(a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]));
        }
    }
    cuts.sort_by(f32::total_cmp);
    if cuts.len() % 2 == 1 {
        cuts.insert(0, bed);
    }
    cuts.as_chunks::<2>()
        .0
        .iter()
        .filter_map(|c| (c[1] > c[0].max(bed)).then_some([c[0].max(bed), c[1]]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_lake_at_rest_and_closed_bore_conserve_volume() {
        let bed: Vec<_> = (0..16).map(|i| (i % 4) as f32 * 0.1).collect();
        let mut sea = SwashGrid::new(4, 4, 0.5, bed, 0.6);
        sea.infiltration = 0.;
        let volume = sea.volume();
        sea.advance(0.2);
        assert!(sea
            .state
            .iter()
            .all(|s| s.momentum[0].abs() + s.momentum[1].abs() < 1e-5));
        sea.add_water(0, 0.1, [0.7, 0.]);
        sea.advance(0.2);
        assert!((sea.volume() - volume - 0.1).abs() < 1e-4);
        assert!(sea.state.iter().all(|s| s.depth >= 0.));
    }
    #[test]
    fn changing_equilibrium_preserves_bore_excess_and_drains_velocity() {
        let mut grid = SwashGrid::new(2, 2, 1., vec![0.; 4], 0.4);
        let mut baseline = [0.4; 4];
        grid.add_water(0, 0.1, [2., 0.]);
        let excess = grid.state[0].depth - baseline[0];
        grid.follow_stage(&mut baseline, |_| 0.65);
        assert!((grid.state[0].depth - baseline[0] - excess).abs() < 1e-6);
        assert_eq!(grid.state[1].depth, baseline[1]);
        let velocity = grid.state[0].momentum[0] / grid.state[0].depth;
        grid.follow_stage(&mut baseline, |_| 0.08);
        assert!((grid.state[0].depth - baseline[0] - excess).abs() < 1e-6);
        assert!((grid.state[0].momentum[0] / grid.state[0].depth - velocity).abs() < 1e-6);
        grid.follow_stage(&mut baseline, |_| 0.);
        assert_eq!(grid.state[1].depth, 0.);
    }
    #[test]
    fn simultaneous_spillways_stop_at_equal_levels() {
        let reservoir = |volume| Reservoir {
            area: 1.,
            floor: 0.,
            volume,
            source: 0.,
        };
        for (donors, receivers, high, low, sill) in [
            (1, 1, 1., 0., 0.),
            (1, 1, 1., 0., 0.25),
            (2, 1, 2., 1., 0.),
            (1, 2, 2., 1., 0.),
        ] {
            let mut bodies = vec![reservoir(high); donors];
            bodies.extend(vec![reservoir(low); receivers]);
            let mut links = Vec::new();
            for from in 0..donors {
                for to in donors..bodies.len() {
                    links.push(Connection::new(from, to, sill, 100., 0.));
                }
            }
            let mut network = WaterNetwork::new(bodies, links);
            let total = network.total_volume();
            let level = total / network.bodies.len() as f64;
            network.step();
            assert!((network.total_volume() - total).abs() < 1e-10);
            for body in network.bodies {
                assert!(
                    (body.level() - level).abs() < 1e-10,
                    "{donors} to {receivers}: {body:?}"
                );
            }
        }
    }

    #[test]
    fn delayed_reservoir_conserves_inflight_volume() {
        let a = Reservoir {
            area: 3.,
            floor: 0.,
            volume: 3.,
            source: 0.,
        };
        let b = Reservoir {
            area: 4.,
            floor: 0.,
            volume: 0.,
            source: 0.,
        };
        let mut n = WaterNetwork::new(vec![a, b], vec![Connection::new(0, 1, 0.1, 0.8, 0.35)]);
        n.advance(0.3);
        assert!(n.bodies[0].volume < 3. && n.bodies[1].volume == 0.);
        assert!((n.total_volume() - 3.).abs() < 1e-10);
        n.advance(2.);
        assert!(n.bodies[1].volume > 0. && (n.total_volume() - 3.).abs() < 1e-10);
    }
    #[test]
    fn falling_sheet_and_folded_column() {
        let s = Spillway {
            lip: 2.,
            basin: 0.,
            width: 1.,
            discharge: 0.2,
            exit_speed: 1.,
        };
        assert!(s.sample(s.flight()).position[1].abs() < 1e-5);
        assert!(s.sample(0.3).thickness < s.sample(0.).thickness && s.plunge_energy() > 0.);
        let p = [[-1., 1.], [1., 1.], [-1., 2.], [1., 3.]];
        assert_eq!(breaker_column(&p, 0., 0.), vec![[0., 1.], [1.5, 2.5]]);
    }
}
