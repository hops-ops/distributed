//! Coppercross vehicle lofts in metres. +X is forward, +Y is up, +Z is the
//! driver's right. Each ride is one mesh. UV carries the material class and
//! rigid part for both colour and depth passes, so the GPU can turn the
//! wheels without rebuilding or uploading the body.
#[cfg(not(target_arch = "wasm32"))]
use crate::Vector3;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
use game_sim::mobpit::street::{Drive, Kind, Panels};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
pub(crate) mod boarding;
mod cabin;
mod coachwork;
mod cycles;
mod fascia;
pub(crate) mod ground;
pub(crate) mod headlights;
pub(crate) mod hinges;
#[cfg(target_arch = "wasm32")]
pub(crate) use game_sim::mobpit::street::crowd as neighbours;
pub(crate) mod presentation;
pub(crate) mod springs;
pub(crate) mod tyres;

type P = [f32; 3];

#[derive(Clone, Copy)]
struct Enamel(u32, u8);
const TYRE: Enamel = Enamel(0x14161a, 0);
const BLACK: Enamel = Enamel(0x232832, 0);
const RUBBER: Enamel = Enamel(0x30333c, 0);
const TRIM: Enamel = Enamel(0x454c55, 2);
const SILVER: Enamel = Enamel(0xc0c6c9, 2);
const CHROME: Enamel = Enamel(0xece2ce, 2);
const GLASS: Enamel = Enamel(0x182c3b, 3);
const HEAD: Enamel = Enamel(0xffefd1, 4);
const TAIL: Enamel = Enamel(0xca1b18, 5);
const AMBER: Enamel = Enamel(0xfca023, 6);
const MARKER: Enamel = Enamel(0xf69821, 10);
const HIDE: Enamel = Enamel(0x693732, 0);
const IVORY: Enamel = Enamel(0xefe6d5, 1);
const PAINTS: [u32; 10] = [
    0xb04230, 0x376c8d, 0xe7a427, 0xe3e0cc, 0x346d68, 0x35415b, 0x602839, 0x5b8276, 0xe6a65b,
    0x9ea4a8,
];

#[derive(Default)]
pub(crate) struct Layer {
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Layer {
    /// Faces that meet at less than about 55 degrees are one bent sheet. The others
    /// meet at an edge. Mirrored halves are wound the other way around, so only the
    /// line of a normal counts, not where it points.
    pub fn normals(&self) -> Vec<f32> {
        let at = self.positions.as_chunks::<3>().0;
        let mut own = vec![Vector3::ZERO; at.len()];
        for &[i, j, k] in self.indices.as_chunks::<3>().0 {
            let [p, q, r] = [i, j, k].map(|i| v(at[i as usize]));
            for i in [i, j, k] {
                own[i as usize] += (q - p).cross(r - p);
            }
        }
        let place = |p: &P| p.map(|c| (c * 5000.).round() as i32);
        let mut meet = std::collections::HashMap::<_, Vec<_>>::new();
        for (p, &n) in at.iter().zip(&own) {
            meet.entry(place(p)).or_default().push(n);
        }
        at.iter()
            .zip(own)
            .flat_map(|(p, n)| {
                let n = n.normalize_or(Vector3::Y);
                let bent = meet[&place(p)]
                    .iter()
                    .map(|&m| (m, n.dot(m.normalize_or_zero())))
                    .filter(|(_, along)| along.abs() > 0.57)
                    .map(|(m, along)| m * along.signum())
                    .sum::<Vector3>();
                a(bent.normalize_or(n))
            })
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Model {
    pub body: Layer,
    pub windows: Option<Layer>,
    part: u8,
    near: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Style {
    pub kind: Kind,
    pub colour: usize,
    pub detail: bool,
    pub riding: bool,
}

impl Style {
    pub fn new(d: Drive, detail: bool, riding: bool) -> Self {
        let kind = d.kind().expect("valid vehicle id");
        let variant = game_sim::grid::hash32(d.id() as u32 ^ 0xca7);
        let colour = match d.id() {
            121 => 0,
            122 => 4,
            123 => 2,
            124 => 7,
            125 => 1,
            // The district's last plate in each block keeps its checked
            // doors and amber paint even when somebody else takes it.
            n if n.is_multiple_of(10) => 2,
            _ => (variant as usize) % PAINTS.len(),
        };
        Self {
            kind,
            colour,
            detail,
            // The seats and glazing stay in the car when its driver leaves.
            // Only the skates change geometry while being worn.
            riding: riding && kind == Kind::Skates,
        }
    }
    pub fn build(self) -> Model {
        let mut m = Model {
            near: self.detail,
            // Only nearby cabins need a second draw. Distant traffic
            // uses the inexpensive interior projection in the shader.
            windows: (self.kind.enclosed() && self.detail).then(Layer::default),
            ..Default::default()
        };
        let paint = Enamel(PAINTS[self.colour], 1);
        match self.kind {
            Kind::Car => m.car(paint, self.colour),
            Kind::Truck => m.truck(paint),
            Kind::Bicycle | Kind::Moped | Kind::Motorcycle => m.cycle(self.kind, paint),
            Kind::Skateboard => m.board(paint),
            Kind::Skates => m.skates(paint, self.riding),
        }
        if self.detail && self.kind.enclosed() {
            m.cabin(self.kind);
        }
        m
    }
}

fn v([x, y, z]: P) -> Vector3 {
    Vector3::new(x.into(), y.into(), z.into())
}
fn a(point: Vector3) -> P {
    point.as_vec3().to_array()
}

impl Model {
    fn face(&mut self, points: &[P], skin: Enamel) {
        let layer = if skin.1 == GLASS.1 {
            self.windows.as_mut().unwrap_or(&mut self.body)
        } else {
            &mut self.body
        };
        let base = (layer.positions.len() / 3) as u32;
        let tint = [16, 8, 0].map(|shift| ((skin.0 >> shift) & 255u32) as f32 / 255.);
        for &point in points {
            layer.positions.extend(point);
            layer.colors.extend(tint);
            layer.uv.extend([self.part as f32, skin.1 as f32]);
        }
        for j in 2..points.len() as u32 {
            layer.indices.extend([base, base + j - 1, base + j]);
        }
    }

    fn join(&mut self, start: &[P], end: &[P], skin: Enamel) {
        debug_assert_eq!(start.len(), end.len());
        for i in 0..start.len() {
            let j = (i + 1) % start.len();
            self.face(&[start[i], start[j], end[j], end[i]], skin);
        }
    }

    fn closed(&mut self, mut start: Vec<P>, end: &[P], skin: Enamel) {
        self.join(&start, end, skin);
        start.reverse();
        self.face(&start, skin);
        self.face(end, skin);
    }

    fn block(&mut self, [x, y, z]: P, [l, h, w]: P, skin: Enamel) {
        let rect = |k: f32| {
            [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
                .map(|[i, j]| [x + i * l * 0.5, y + j * h * 0.5, z + k * w * 0.5])
        };
        self.closed(rect(-1.).to_vec(), &rect(1.), skin);
    }

    fn beam(&mut self, from: P, to: P, r: f32, skin: Enamel) {
        self.tube(from, to, r, if self.near { 7 } else { 4 }, skin);
    }

    fn tube(&mut self, from: P, to: P, r: f32, n: usize, skin: Enamel) {
        let normal = (v(to) - v(from)).normalize_or_zero();
        if normal.length_squared() < 0.5 {
            return;
        }
        let x = normal
            .cross(if normal.y.abs() > 0.95 {
                Vector3::X
            } else {
                Vector3::Y
            })
            .normalize();
        let y = normal.cross(x);
        let circle = |p: P| {
            (0..n)
                .map(|i| {
                    let (s, c) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
                    a(v(p) + (x * c + y * s) * f64::from(r))
                })
                .collect::<Vec<_>>()
        };
        self.closed(circle(from), &circle(to), skin);
    }

    /// Horizontal rings. Corners of the roof, tank and lamp housings are
    /// rounded in plan as well as tapered between successive stations.
    fn loft(&mut self, sections: &[[f32; 5]], skin: Enamel) {
        self.loft_at(0., sections, skin);
    }

    fn loft_at(&mut self, centre: f32, sections: &[[f32; 5]], skin: Enamel) {
        let n = if self.near { 4 } else { 1 };
        let section = |[x, y, length, width, r]: [f32; 5]| {
            let r = r.min(width).min(length);
            let mut ring = Vec::with_capacity(4 * (n + 1));
            for i in 0..4 {
                let (sx, sz) = [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)][i];
                for j in 0..=n {
                    let (s, c) = (FRAC_PI_2 * (i as f32 + j as f32 / n as f32)).sin_cos();
                    ring.push([
                        x + sx * (length - r) + c * r,
                        y,
                        centre + sz * (width - r) + s * r,
                    ]);
                }
            }
            ring.reverse();
            ring
        };
        let mut prev = section(sections[0]);
        let mut bottom = prev.clone();
        bottom.reverse();
        self.face(&bottom, skin);
        for &row in &sections[1..] {
            let end = section(row);
            self.join(&prev, &end, skin);
            prev = end;
        }
        self.face(&prev, skin);
    }

    fn wheel(&mut self, at: P, radius: f32, width: f32, spokes: usize, open: bool) {
        let [x, y, z] = at;
        let n = if self.near { 24 } else { 12 };
        let rim = if open { 0.88 } else { 0.62 };
        let section = |r: f32, w: f32| {
            (0..n)
                .map(|i| {
                    let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
                    [x + c * radius * r, y + s * radius * r, z + width * w]
                })
                .collect::<Vec<_>>()
        };
        let mut prev = section(rim, -0.43);
        for (r, w, skin) in [
            (0.92, -0.48, TYRE),
            (1., -0.31, RUBBER),
            (1., 0.31, TYRE),
            (0.92, 0.48, RUBBER),
            (rim, 0.43, TYRE),
            (rim - 0.067, 0.434, SILVER),
            (rim - 0.067, -0.434, TRIM),
            (rim, -0.43, SILVER),
        ] {
            let end = section(r, w);
            // Dedicated rubber material. Tread blocks, raised sidewall
            // lettering and a balance mark rotate with the wheel.
            let tread = if r >= rim && skin.1 == 0 {
                Enamel(skin.0, 12)
            } else {
                skin
            };
            let first = self.body.positions.len();
            self.join(&prev, &end, tread);
            if tread.1 == 12 {
                // Use an unwrapped unit direction instead of a scalar
                // angle. Interpolation then has no seam at one revolution.
                for (rgb, p) in self.body.colors[first..]
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(self.body.positions[first..].as_chunks::<3>().0)
                {
                    *rgb = [
                        0.5 + 0.5 * (p[0] - x) / radius,
                        0.5 + 0.5 * (p[1] - y) / radius,
                        0.5 + (p[2] - z) / width,
                    ];
                }
            }
            prev = end;
        }
        let (hub, deep) = if open { (0.079, 0.53) } else { (0.19, 0.44) };
        self.tube(
            [x, y, z - width * deep],
            [x, y, z + width * deep],
            radius * hub,
            n / 2,
            SILVER,
        );
        if !open {
            self.tube(
                [x, y, z - width * 0.28],
                [x, y, z + width * 0.28],
                radius * (rim - 0.04),
                n,
                BLACK,
            );
        }
        let count = if self.near { spokes } else { spokes.min(6) };
        for k in 0..count {
            let t = TAU * k as f32 / count as f32;
            let point = |angle: f32, r: f32, side: f32| {
                [
                    x + radius * r * angle.cos(),
                    y + radius * r * angle.sin(),
                    z + side * width,
                ]
            };
            if open {
                self.tube(
                    point(t, 0., 0.),
                    point(t + 0.13, rim, 0.),
                    if self.near { 0.0039 } else { 0.006 },
                    3,
                    SILVER,
                );
            } else {
                for side in [-0.408, 0.408] {
                    self.face(
                        &[
                            point(t - 0.22, 0.18, side),
                            point(t - 0.08, rim, side),
                            point(t + 0.15, rim, side),
                            point(t + 0.25, 0.18, side),
                        ],
                        SILVER,
                    );
                    if self.near {
                        self.face(
                            &[
                                point(t + 0.21, 0.18, side),
                                point(t + 0.23, rim, side),
                                point(t + 0.314, rim, side),
                            ],
                            TRIM,
                        );
                    }
                }
            }
        }
    }
}

pub(crate) fn radius(kind: Kind) -> f32 {
    match kind {
        Kind::Car => 0.333,
        Kind::Truck => 0.397,
        Kind::Bicycle => 0.347,
        Kind::Moped => 0.268,
        Kind::Motorcycle => 0.316,
        Kind::Skateboard => 0.034,
        Kind::Skates => 0.039,
    }
}

/// Hand and hip targets in vehicle space (forward, height, half spread).
pub(crate) fn handles(kind: Kind) -> P {
    match kind {
        Kind::Bicycle => [0.345, 1.051, 0.259],
        Kind::Motorcycle => [0.434, 1.014, 0.291],
        Kind::Moped => [0.371, 1.064, 0.279],
        _ => [0.; 3],
    }
}
/// Light remaining behind the two lenses. Both the lens material and
/// the pool cast onto walls and paving use the same damage.
pub(crate) fn lamps(damage: Panels) -> [f32; 2] {
    [1, 7].map(|side| {
        let grade = damage.grade(0).max(damage.grade(side));
        let k = (f32::from(grade) - 7.).clamp(0., 5.) * 0.2;
        1. - k * k * (3. - 2. * k)
    })
}

/// Where the headlamps are (forward, height, to the right), half of how wide one is, and
/// how much light it sends ahead, as `Lamp::power` counts it.
pub(crate) fn headlamps(kind: Kind) -> (Vec<P>, f32, f32) {
    let shape = kind.chassis();
    let front = shape.half + 0.02;
    let pair = |height: f32, apart: f32| vec![[front, height, -apart], [front, height, apart]];
    let [_, bar, _] = handles(kind);
    let single = || vec![[shape.axles * 0.5, bar - 0.108, 0.]];
    match kind {
        Kind::Car => (pair(0.623, 0.54), 0.15, 300.),
        Kind::Truck => (pair(0.721, 0.711), 0.16, 340.),
        Kind::Motorcycle => (single(), 0.10, 240.),
        Kind::Moped => (single(), 0.10, 130.),
        Kind::Bicycle => (single(), 0.04, 24.),
        Kind::Skateboard | Kind::Skates => (Vec::new(), 0., 0.),
    }
}
pub(crate) fn seat(kind: Kind) -> P {
    match kind {
        Kind::Bicycle => [-0.157, 0.871, 0.],
        Kind::Motorcycle | Kind::Moped => [-0.173, 0.789, 0.],
        _ => [0.; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_instrument_cluster_stays_behind_the_windscreen() {
        for (kind, foot, top) in [
            (Kind::Car, [0.985, 0.889], [0.274, 1.39]),
            (Kind::Truck, [2.808, 1.284], [2.554, 2.072]),
        ] {
            let mut cab = Model::default();
            cab.cabin(kind);
            for &[x, y, _] in cab.body.positions.as_chunks::<3>().0 {
                if y > foot[1] {
                    let h = (y - foot[1]) / (top[1] - foot[1]);
                    let glass = foot[0] + (top[0] - foot[0]) * h;
                    assert!(x < glass, "{kind:?} dashboard at {x}, {y} beyond {glass}");
                }
            }
        }
    }

    #[test]
    fn a_beam_starts_at_the_glass_of_each_headlamp() {
        for id in 121..=127 {
            let style = Style::new(Drive(id), true, false);
            let (lamps, half, _) = headlamps(style.kind);
            let body = style.build().body;
            let glass = |i: &usize| body.uv[2 * i + 1] == f32::from(HEAD.1);
            let glass: Vec<P> = (0..body.uv.len() / 2)
                .filter(glass)
                .map(|i| [0, 1, 2].map(|k| body.positions[3 * i + k]))
                .collect();
            assert_eq!(lamps.is_empty(), glass.is_empty(), "{style:?}");
            for [x, y, z] in lamps {
                let near = |p: &&P| (p[1] - y).hypot(p[2] - z) < 0.3;
                let own: Vec<_> = glass.iter().filter(near).collect();
                let edge = |k: usize, pick: fn(f32, f32) -> f32| {
                    own.iter().map(|p| p[k]).reduce(pick).expect("glass")
                };
                let middle = |k: usize| 0.5 * (edge(k, f32::min) + edge(k, f32::max));
                let off = (middle(1) - y).hypot(middle(2) - z);
                let ahead = x - edge(0, f32::max);
                assert!(off < half, "{style:?}: {off} beside its glass");
                assert!((-0.05..0.12).contains(&ahead), "{style:?}: {ahead} ahead");
            }
        }
    }

    #[test]
    fn a_bent_sheet_is_round_and_a_box_has_edges() {
        let normals = |build: fn(&mut Model)| {
            let mut m = Model::default();
            build(&mut m);
            let normals = m.body.normals();
            let at = m.body.positions.as_chunks::<3>().0;
            let all = at.iter().zip(normals.as_chunks::<3>().0);
            all.map(|(&p, &n)| (p, n)).collect::<Vec<_>>()
        };
        // The second face is wound the other way around, as a mirrored one is.
        for (_, n) in normals(|m| {
            m.face(
                &[[0., 0., 0.], [1., 0.5, 0.], [1., 0.5, 1.], [0., 0., 1.]],
                CHROME,
            );
            m.face(
                &[[0., 0., 0.], [-1., 0.5, 0.], [-1., 0.5, 1.], [0., 0., 1.]],
                CHROME,
            );
        })
        .into_iter()
        .filter(|(p, _)| p[0] == 0.)
        {
            assert!(n[1].abs() > 0.999, "{n:?}");
        }
        for (p, n) in normals(|m| m.block([0.; 3], [2.; 3], CHROME)) {
            let long = n.map(f32::abs).into_iter().fold(0., f32::max);
            assert!(long > 0.999, "{n:?} at {p:?}");
        }
    }

    #[test]
    fn leaving_a_car_keeps_its_cabin_and_glass_on_the_same_meshes() {
        for id in [121, 122, 130] {
            let parked = Style::new(Drive(id), true, false);
            assert_eq!(parked, Style::new(Drive(id), true, true));
            assert!(parked.build().windows.is_some());
            assert!(Style::new(Drive(id), false, false)
                .build()
                .windows
                .is_none());
        }
    }

    #[test]
    fn every_vehicle_fits_its_chassis_and_reaches_the_road() {
        let mut visited = std::collections::HashSet::new();
        for id in 1..=250 {
            if !(121..=127).contains(&id)
                && !matches!(Drive(id).kind(), Some(Kind::Car | Kind::Truck))
            {
                continue;
            }
            for detail in [true, false] {
                for riding in [false, true] {
                    let style = Style::new(Drive(id), detail, riding);
                    if !visited.insert(style) {
                        continue;
                    }
                    let size = style.kind.chassis();
                    let model = style.build();
                    let glazed = style.kind.enclosed() && detail;
                    assert_eq!(model.windows.is_some(), glazed);
                    let triangles = (model.body.indices.len()
                        + model.windows.as_ref().map_or(0, |w| w.indices.len()))
                        / 3;
                    assert!(
                        triangles < if detail { 9300 } else { 3900 },
                        "{style:?} {triangles}"
                    );
                    let mut ground = f32::MAX;
                    for (glass, m) in std::iter::once((false, &model.body))
                        .chain(model.windows.as_ref().map(|w| (true, w)))
                    {
                        assert!(!m.indices.is_empty());
                        if glazed {
                            assert!(m
                                .uv
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .all(|&[_, material]| (material == f32::from(GLASS.1)) == glass));
                        }
                        assert_eq!(m.uv.len() * 3, m.positions.len() * 2);
                        assert_eq!(m.colors.len(), m.positions.len());
                        assert!(m
                            .indices
                            .iter()
                            .all(|&i| i as usize * 3 < m.positions.len()));
                        for &[x, y, z] in m.positions.as_chunks::<3>().0 {
                            assert!(
                                x.abs() <= size.half + 0.11 && z.abs() <= size.width + 0.165,
                                "{style:?} at {x} {y} {z}"
                            );
                            assert!(
                                (-0.002..size.height + 0.34).contains(&y),
                                "{style:?} height {y}"
                            );
                            ground = ground.min(y);
                        }
                    }
                    assert!(ground.abs() < 0.01, "{style:?} {ground}");
                }
            }
        }
    }
}

/// The pedal angle and lean are sampled once. The rider IK and the GPU's
/// two geometry passes then share the exact same values.
#[derive(Default, Clone, Copy)]
pub(crate) struct Road {
    pub hand: bool,
    pub throttle: f32,
    pub loose: bool,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Ride {
    pub turn: f32,
    pub pitch: f32,
    /// Fore-aft flex of a belted occupant under acceleration and impact.
    pub brace: f32,
    brace_rate: f32,
    sampled: bool,
    pub lean: f32,
    pub roll: f32,
    rear: f32,
    pub burnout: f32,
    wheels: tyres::Wheels,
    pub crank: f32,
    pub effort: f32,
    pub speed: f32,
}

impl Ride {
    #[cfg(test)]
    fn tick(&mut self, drive: Drive, vx: f32, vy: f32, dt: f32) {
        self.advance(
            drive,
            vx,
            vy,
            dt,
            Road {
                hand: drive.skid(),
                throttle: f32::from(drive.power()),
                loose: false,
            },
        );
    }

    pub fn spins(self) -> [f32; 4] {
        self.wheels.spin
    }

    pub fn advance(&mut self, drive: Drive, vx: f32, vy: f32, dt: f32, road: Road) {
        let kind = drive.kind().unwrap();
        let s = kind.chassis();
        let [dx, dy] = drive.axis();
        let speed = vx * dx + vy * dy;
        let amount = 1. - (-dt * 11.).exp();
        let change = if self.sampled && dt < 0.21 {
            speed - self.speed
        } else {
            0.
        };
        let acceleration = change / dt.max(0.005);
        self.speed = speed;
        self.sampled = true;
        if kind.enclosed() {
            // Impulse proportional to the change in velocity. Damp the
            // recovery independently of render frequency and chassis roll.
            self.brace_rate = (self.brace_rate - change * 1.48).clamp(-2.4, 5.6);
            let decay = (-8. * dt).exp();
            let (sin, cos) = (11. * dt).sin_cos();
            let x = self.brace;
            let v = self.brace_rate;
            self.brace = (decay * (x * cos + (v + 8. * x) * sin / 11.)).clamp(-0.079, 0.193);
            self.brace_rate = decay * (v * cos - (8. * v + 185. * x) * sin / 11.);
        }
        let limit = s.lock.min((s.axles * 8. / (speed * speed).max(0.1)).atan());
        self.turn += (limit * drive.steer() - self.turn) * amount;
        let lateral = self.turn.tan() * speed * speed / s.axles;
        let roll = match kind {
            Kind::Car | Kind::Truck => -lateral * 0.0046,
            Kind::Skateboard => (lateral / 9.81).atan().clamp(-0.24, 0.24),
            Kind::Skates => (lateral / 9.81).atan().clamp(-0.31, 0.31),
            _ => (lateral / 9.81).atan() * 0.8,
        };
        self.lean += (roll - self.lean) * amount;
        self.pitch += ((acceleration * 0.004).clamp(-0.036, 0.029) - self.pitch) * amount;
        let motor = matches!(
            kind,
            Kind::Car | Kind::Truck | Kind::Motorcycle | Kind::Moped
        );
        let slip = if road.loose && motor && drive.power() && !road.hand {
            let launch = (1. - speed.abs() / (s.speed * 0.55)).clamp(0., 1.);
            let effort = ((road.throttle.abs() - 0.53) / 0.47).clamp(0., 1.);
            (launch * effort * if drive.skid() { 1. } else { 0.41 }).copysign(road.throttle)
        } else {
            0.
        };
        self.burnout += (slip - self.burnout) * (1. - (-dt * 12.5).exp());
        let step = dt / radius(kind);
        let lock = drive.braking() && drive.skid();
        let front = if lock && !road.hand { 0. } else { speed * step };
        let rear = if lock || road.hand {
            0.
        } else {
            (speed + self.burnout * 10.7) * step
        };
        if kind.enclosed() {
            self.wheels.advance(kind, self.turn, front, rear);
        } else {
            self.roll = (self.roll + front) % TAU;
            self.rear = (self.rear + rear) % TAU;
            self.wheels.spin = [self.roll, self.roll, self.rear, self.rear];
        }
        let active = if drive.power() && speed.abs() > 0.15 {
            1.
        } else {
            0.
        };
        self.effort += (active - self.effort) * amount;
        let cadence = match kind {
            Kind::Bicycle => speed * 1.4,
            Kind::Skateboard => 3.93,
            Kind::Skates => 5.52,
            _ => 0.,
        };
        self.crank = (self.crank + cadence * dt * self.effort) % TAU;
    }

    /// The trucks follow the road, the deck rocks on its bushings, and
    /// the rider moves their centre of mass farther into the same turn.
    pub fn deck_roll(&self) -> f32 {
        self.lean * 0.55
    }

    /// Movement of each boot relative to the neutral spacing. side=+1 is right.
    pub fn stride(&self, side: f32) -> P {
        let weight = self.effort;
        let kick = side * self.crank.sin();
        let lift = (side * self.crank.cos()).max(0.);
        [
            -kick * 0.306 * weight,
            0.111 * lift * lift * weight,
            side * (0.072 + 0.201 * kick.max(0.) * weight),
        ]
    }

    pub fn uniform(&self, drive: Drive, occupied: bool, driver_eye: bool) -> crate::pose::Uniforms {
        let kind = drive.kind().unwrap();
        let mut u = [[0.; 4]; 6];
        u[0] = [
            kind.chassis().axles * 0.5,
            radius(kind),
            self.roll,
            self.turn,
        ];
        u[1] = [
            self.crank,
            self.pitch,
            self.lean,
            drive.braking() as u8 as f32,
        ];
        u[2] = [
            tyres::half_track(kind),
            occupied as u8 as f32,
            driver_eye as u8 as f32,
            0.,
        ];
        if matches!(kind, Kind::Skateboard | Kind::Skates) {
            u[1][1] = 0.;
            u[1][2] = if kind == Kind::Skateboard {
                self.deck_roll()
            } else {
                0.
            };
        }
        if kind.enclosed() {
            // The single-track wheel and crank slots carry the left and
            // right steering angles. The spare stride row holds four spins.
            [u[0][2], u[1][0]] = self.wheels.angles;
            u[5] = self.wheels.spin;
            // Shared geometry, different plates. The sign operates the
            // white reversing lamps without adding another uniform row.
            u[2][3] = f32::from(drive.id()) * if self.speed < -0.12 { -1. } else { 1. };
        }
        if !kind.enclosed() {
            u[3][3] = self.rear;
        }
        if occupied && kind.enclosed() {
            u[3][..3].copy_from_slice(&cabin::wheel_centre(kind));
            u[3][3] = -self.turn * 7.4;
            u[4][..3].copy_from_slice(&cabin::speedometer(kind));
            u[4][3] = (self.speed.abs() / 16.).min(1.) * 4.356 - 2.178;
        }
        if occupied && kind == Kind::Skates {
            u[4][..3].copy_from_slice(&self.stride(1.));
            u[5][..3].copy_from_slice(&self.stride(-1.));
        }
        u
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn a_struck_lens_stops_casting_a_beam_on_its_side() {
        assert_eq!(lamps(Panels(0)), [1.; 2]);
        assert_eq!(lamps(Panels(12 << 4)), [0., 1.]);
        assert_eq!(lamps(Panels(13 << 28)), [1., 0.]);
        assert_eq!(lamps(Panels(14)), [0.; 2]);
    }

    #[test]
    fn a_sudden_stop_loads_the_belt_then_the_occupant_settles_back() {
        for hz in [30, 60, 120] {
            let mut ride = Ride::default();
            let drive = Drive::new(121, 0., 0.);
            let dt = 1. / hz as f32;
            ride.tick(drive, 12., 0., dt);
            assert_eq!(ride.brace, 0.);
            let mut peak = 0_f32;
            for _ in 0..hz {
                ride.tick(drive, 0., 0., dt);
                peak = peak.max(ride.brace);
            }
            assert!((0.16..0.20).contains(&peak));
            assert!(ride.brace.abs() < 0.001);
        }
    }

    #[test]
    fn front_tyres_share_a_turn_centre_and_only_the_locked_axle_stops_spinning() {
        for id in [121, 122] {
            for turn in [-1., 1.] {
                let drive = Drive::new(id, 0., turn);
                let kind = drive.kind().unwrap();
                let mut pose = Ride::default();
                pose.tick(drive, 4., 0., 0.05);
                let u = pose.uniform(drive, true, false);
                let [left, right] = [u[0][2], u[1][0]];
                let [fl, fr, rl, rr] = u[5];
                let base = kind.chassis().axles;
                let track = tyres::half_track(kind);
                // Both axes meet the rear axle at the same point. The outside
                // wheels roll farther, the inside front wheel steers farther.
                let centre = base / pose.turn.tan();
                assert!((base / left.tan() + track - centre).abs() < 0.0001);
                assert!((base / right.tan() - track - centre).abs() < 0.0001);
                assert!((left.abs() - right.abs()) * turn > 0.);
                assert!((rr - rl) * turn > 0. && (fr - fl) * turn > 0.);
                assert!(fl > rl && fr > rr && rl.min(rr) > 0.);
                let slide = Drive(drive.0 | 1 << 31);
                pose.tick(slide, 3., 0., 0.05);
                let [a, b, c, d] = pose.uniform(slide, true, false)[5];
                assert!(a > fl && b > fr);
                assert_eq!([c, d], [rl, rr]);
                pose.tick(drive, -1., 0., 0.05);
                let [e, f, g, h] = pose.uniform(drive, true, false)[5];
                assert!(e < a && f < b && g < c && h < d);
            }
        }
    }

    #[test]
    fn dirt_launch_spins_the_driven_axle_and_service_brakes_lock_both() {
        for id in [121, 122, 123, 125] {
            let mut pose = Ride::default();
            let drive = Drive(id | (1 << 31) | (1 << 30));
            pose.advance(
                drive,
                1.4,
                0.,
                0.05,
                Road {
                    throttle: 1.,
                    loose: true,
                    hand: false,
                },
            );
            let wheels = pose.spins();
            assert!(wheels[2] > wheels[0] * 1.5 && pose.burnout > 0.2);
            pose.advance(
                Drive(id | (1 << 31) | (1 << 29)),
                6.,
                0.,
                0.05,
                Road::default(),
            );
            assert_eq!(pose.spins(), wheels);
        }
    }

    #[test]
    fn carving_leans_the_rider_but_keeps_wheels_on_the_ground() {
        for id in [126, 127] {
            for sign in [-1., 1.] {
                let drive = Drive::new(id, 0., sign);
                let mut pose = Ride::default();
                for _ in 0..30 {
                    pose.tick(drive, 4., 0., 1. / 60.);
                }
                assert!(pose.lean * sign > 0.20);
                let apron = pose.uniform(drive, true, false);
                assert_eq!(apron[1][1], 0.);
                if id == 126 {
                    assert!(apron[1][2] * sign > 0.1 && apron[1][2].abs() < pose.lean.abs());
                } else {
                    assert_eq!(apron[1][2], 0.);
                    assert_eq!(apron[4][1], 0.);
                    assert_eq!(apron[5][1], 0.);
                }
            }
        }
    }

    #[test]
    fn rolling_wheels_and_the_riders_knees_use_the_same_clock() {
        let mut pose = Ride::default();
        let drive = Drive(Drive::new(124, 0., 0.68).0 | (1 << 30));
        for _ in 0..90 {
            pose.tick(drive, 5., 0., 1. / 60.);
        }
        let uniforms = pose.uniform(drive, true, false);
        assert_eq!(uniforms[1][0], pose.crank);
        assert!(pose.lean > 0.25 && pose.turn > 0.);
        assert!(pose.roll > 0.);
        assert!(pose.stride(-1.)[2] < 0.);
        for _ in 0..90 {
            pose.tick(Drive(124), 0., 0., 1. / 60.);
        }
        assert!(pose.lean.abs() < 0.001);
        assert!(pose.effort < 0.001);
    }
}
