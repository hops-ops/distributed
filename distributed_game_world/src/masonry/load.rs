//! How weight finds its way to the ground. Every joint is a stiff spring, for
//! moving apart, sliding, bending and twisting. The pieces settle until all
//! springs together carry all the weight. Then the stress in each joint is
//! known, and what is asked for too much parts.
use super::{Cluster, Joint, Piece, Plan, CELL, GROUND, MORTAR, V3};

/// Displacement and rotation of a piece, or force and moment on it.
type Six = [f64; 6];

const GRAVITY: f32 = 9.81;
/// Stiffness against sliding, as a part of that against moving apart.
const SHEAR: f64 = 0.4;
/// Where the search for the balance ends, as a part of the whole weight.
const CLOSE: f64 = 1e-3;
/// From this strain on a joint of something loose parts, whatever the others
/// carry.
const FAR: f64 = 4.;
/// How many joints the search for the balance looks at in one go. It takes
/// about as long for a cottage as for a wall.
const GO: usize = 260_000;

/// The balance found last, so that the next one is found from there. A search
/// that takes long is spread over several calls.
pub struct Load {
    /// Where to and how much a kilogram pulls (N).
    pull: V3,
    /// By seat.
    last: Vec<Six>,
    search: Option<Search>,
}

impl Default for Load {
    fn default() -> Self {
        Self {
            pull: [0., 0., -GRAVITY],
            last: Vec::new(),
            search: None,
        }
    }
}

/// Conjugate gradients, scaled by the stiffness of each piece alone.
struct Search {
    springs: Vec<Spring>,
    weight: Vec<Six>,
    own: Vec<Six>,
    x: Vec<Six>,
    rest: Vec<Six>,
    way: Vec<Six>,
    /// Forces for the current direction, then the scaled residual.
    scratch: Vec<Six>,
    size: f64,
}

#[derive(PartialEq)]
struct Spring {
    of: [usize; 2],
    /// From the centre of each piece to the joint.
    arm: [[f64; 3]; 2],
    /// Along each axis, then about each axis.
    stiff: Six,
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn dot(a: &[Six], b: &[Six]) -> f64 {
    let mut sum = 0.;
    for (a, b) in a.iter().zip(b) {
        for k in 0..6 {
            sum += a[k] * b[k];
        }
    }
    sum
}

impl Spring {
    fn new(joint: &Joint, centers: &[V3]) -> Self {
        let of = joint.of.map(usize::from);
        let arm = of.map(|p| {
            centers.get(p).map_or([0.; 3], |c| {
                std::array::from_fn(|k| f64::from(joint.center[k] - c[k]))
            })
        });
        let long = (arm[0][joint.axis] - arm[1][joint.axis]).abs().max(0.02);
        let stiff = std::array::from_fn(|i| {
            let part = if (i % 3 == joint.axis) == (i < 3) {
                1.
            } else {
                SHEAR
            };
            let size = if i < 3 {
                joint.area
            } else {
                joint.moment[i - 3]
            };
            part * f64::from(size) / long
        });
        Self { of, arm, stiff }
    }

    /// Force and moment that the second piece feels less than the first, at
    /// the joint.
    fn pull(&self, x: &[Six]) -> Six {
        let end = |i: usize| {
            let Some(&[x, y, z, rx, ry, rz]) = x.get(self.of[i]) else {
                return [0.; 6];
            };
            let [dx, dy, dz] = cross([rx, ry, rz], self.arm[i]);
            [x + dx, y + dy, z + dz, rx, ry, rz]
        };
        let (a, b) = (end(0), end(1));
        // Keep the fixed six components explicit in the inner solver loop.
        let s = &self.stiff;
        [
            s[0] * (b[0] - a[0]),
            s[1] * (b[1] - a[1]),
            s[2] * (b[2] - a[2]),
            s[3] * (b[3] - a[3]),
            s[4] * (b[4] - a[4]),
            s[5] * (b[5] - a[5]),
        ]
    }

    fn add(&self, [x, y, z, rx, ry, rz]: Six, out: &mut [Six]) {
        let mut apply = |i: usize, sign: f64| {
            if let Some(out) = out.get_mut(self.of[i]) {
                let [dx, dy, dz] = cross(self.arm[i], [x, y, z]);
                out[0] += sign * x;
                out[1] += sign * y;
                out[2] += sign * z;
                out[3] += sign * (rx + dx);
                out[4] += sign * (ry + dy);
                out[5] += sign * (rz + dz);
            }
        };
        apply(0, -1.);
        apply(1, 1.);
    }
}

/// How much of what it can bear a joint is asked for. It parts above 1.
fn strain(joint: &Joint, spring: &Spring, pull: Six) -> f64 {
    let n = joint.axis;
    let area = f64::from(joint.area);
    let along = |k: usize| f64::from(joint.reach[k]);
    let away = if spring.arm[0][n] >= 0. { 1. } else { -1. };
    let pressure = -away * pull[n] / area;
    let (u, v) = ((n + 1) % 3, (n + 2) % 3);
    let moment = joint.moment.map(f64::from);
    let bent = pull[3 + u].abs() * along(v) / moment[u] + pull[3 + v].abs() * along(u) / moment[v];
    let slide =
        pull[u].hypot(pull[v]) / area + pull[3 + n].abs() * along(u).hypot(along(v)) / moment[n];
    let bond = joint.bond;
    let hold = f64::from(bond.cohesion) + f64::from(bond.friction) * pressure.max(0.);
    ((bent - pressure) / f64::from(bond.tension))
        .max((bent + pressure) / f64::from(bond.crush))
        .max(slide / hold)
}

impl Search {
    fn new(springs: Vec<Spring>, weight: Vec<Six>, x: Vec<Six>) -> Self {
        let mut own = vec![[0.; 6]; x.len()];
        for spring in &springs {
            for (&p, arm) in spring.of.iter().zip(spring.arm) {
                if let Some(own) = own.get_mut(p) {
                    let s = spring.stiff;
                    for k in 0..3 {
                        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                        own[k] += s[k];
                        own[3 + k] += s[3 + k] + s[j] * arm[i] * arm[i] + s[i] * arm[j] * arm[j];
                    }
                }
            }
        }
        for row in &mut own {
            for k in row {
                *k = k.max(1e-12);
            }
        }
        let mut scratch = vec![[0.; 6]; x.len()];
        Self::hold(&springs, &x, &mut scratch);
        let mut rest = weight.clone();
        let mut way = Vec::with_capacity(x.len());
        for ((r, h), stiffness) in rest.iter_mut().zip(&scratch).zip(&own) {
            for k in 0..6 {
                r[k] -= h[k];
            }
            way.push(std::array::from_fn(|k| r[k] / stiffness[k]));
        }
        let size = dot(&rest, &way);
        Self {
            springs,
            weight,
            own,
            x,
            rest,
            way,
            scratch,
            size,
        }
    }

    /// Accumulate the force and moment of each spring into an empty buffer.
    fn hold(springs: &[Spring], x: &[Six], out: &mut [Six]) {
        for spring in springs {
            spring.add(spring.pull(x), out);
        }
    }

    /// Search on for a while, and tell whether the balance is found.
    fn go(&mut self) -> bool {
        let enough = dot(&self.weight, &self.weight) * CLOSE * CLOSE;
        let mut left = dot(&self.rest, &self.rest);
        for _ in 0..GO / self.springs.len().max(400) {
            if left <= enough {
                return true;
            }
            self.scratch.fill([0.; 6]);
            Self::hold(&self.springs, &self.way, &mut self.scratch);
            let step = self.size / dot(&self.way, &self.scratch);
            // Each spring force is consumed once. Replace it with the scaled
            // residual for the direction update, summing in piece/axis order.
            let mut next = 0.;
            left = 0.;
            for (i, h) in self.scratch.iter_mut().enumerate() {
                let (x, r) = (&mut self.x[i], &mut self.rest[i]);
                let (way, own) = (&self.way[i], &self.own[i]);
                for k in 0..6 {
                    x[k] += step * way[k];
                    r[k] -= step * h[k];
                    h[k] = r[k] / own[k];
                    next += r[k] * h[k];
                    left += r[k] * r[k];
                }
            }
            let scale = next / self.size;
            for (way, z) in self.way.iter_mut().zip(&self.scratch) {
                for k in 0..6 {
                    way[k] = z[k] + scale * way[k];
                }
            }
            self.size = next;
        }
        false
    }
}

impl Load {
    /// How much of what it can bear each joint of a standing cluster carries.
    /// Nothing as long as the balance is not found: then ask again.
    pub fn strains(&mut self, plan: &Plan, cluster: &Cluster) -> Option<Vec<f64>> {
        let centers: Vec<V3> = cluster.pieces.iter().map(|p| p.center(plan)).collect();
        let joints = cluster.joints.iter();
        let springs: Vec<_> = joints.map(|j| Spring::new(j, &centers)).collect();
        let [x, y, z] = self.pull.map(f64::from);
        let weigh = |p: &Piece| [x, y, z, 0., 0., 0.].map(|v| v * f64::from(p.mass(plan)));
        let weight: Vec<Six> = cluster.pieces.iter().map(weigh).collect();
        self.last.resize(plan.seats.len(), [0.; 6]);
        let seats = || cluster.pieces.iter().map(|p| usize::from(p.seat));
        // As long as nothing changed, the search goes on.
        let same = |s: &Search| s.springs == springs && s.weight == weight;
        let mut search = match self.search.take() {
            Some(search) if same(&search) => search,
            _ => Search::new(springs, weight, seats().map(|s| self.last[s]).collect()),
        };
        let found = search.go();
        for (seat, x) in seats().zip(&search.x) {
            self.last[seat] = *x;
        }
        let strains = found.then(|| {
            let joints = cluster.joints.iter().zip(&search.springs);
            joints
                .map(|(joint, spring)| strain(joint, spring, spring.pull(&search.x)))
                .collect()
        });
        self.search = Some(search);
        strains
    }

    /// Part the joints that carry the most of what is too much, and tell how
    /// many. The others may do once these are gone, or not: ask again until it
    /// is none. Nothing is known as long as the balance is not found.
    pub fn part(&mut self, plan: &Plan, cluster: &mut Cluster) -> Option<usize> {
        Some(cluster.yields(&self.strains(plan, cluster)?, f64::MAX))
    }
}

impl Cluster {
    fn yields(&mut self, strains: &[f64], far: f64) -> usize {
        let worst = strains.iter().copied().fold(1., f64::max);
        let before = self.joints.len();
        for i in (0..before).rev() {
            if strains[i] > 1. && strains[i] >= far.min(0.7 * worst) {
                self.part(i);
            }
        }
        before - self.joints.len()
    }

    /// Part what a loose cluster cannot bear where it lies on some points, each
    /// of one of its pieces, and tell whether anything did. All is as it was
    /// built, and so is `pull`, the force on each kilogram (N).
    pub fn lie(&mut self, plan: &Plan, on: &[(u16, V3)], pull: V3) -> bool {
        let own = self.joints.len();
        let axis = (0..3).max_by(|&a, &b| pull[a].abs().total_cmp(&pull[b].abs()));
        let area = 4. * CELL * CELL;
        self.joints.extend(on.iter().map(|&(piece, center)| Joint {
            of: [piece, GROUND],
            bond: &MORTAR,
            axis: axis.unwrap_or(2),
            center,
            area,
            moment: [area * area / 6.; 3],
            reach: [CELL; 3],
            left: 0.,
        }));
        let mut load = Load {
            pull,
            ..Load::default()
        };
        let strains = (0..2).find_map(|_| load.strains(plan, self));
        self.joints.truncate(own);
        strains.is_some_and(|mut strains| {
            strains.truncate(own);
            self.yields(&strains, FAR) > 0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_center_joint_balances_forces_and_moments_on_both_pieces() {
        let support = |piece| Spring {
            of: [piece, usize::from(GROUND)],
            arm: [[0.; 3]; 2],
            stiff: [1.; 6],
        };
        let joint = Spring {
            of: [0, 1],
            arm: [[1., 2., -1.], [-2., 1., 1.]],
            stiff: [2., 3., 4., 5., 6., 7.],
        };
        let x = [[1., 2., 3., 2., -1., 1.], [-2., 1., 5., -1., 3., 2.]];
        // The ends move by (0, 5, 8) and (-1, -2, 10). Each support adds
        // its piece's displacement directly to the restoring force.
        let springs = vec![support(0), support(1), joint];
        let weight = vec![
            [3., 23., -5., 22., -19., 11.],
            [-4., -20., 13., 13., 41., 53.],
        ];
        let mut held = [[0.; 6]; 2];
        Search::hold(&springs, &x, &mut held);
        assert_eq!(held.as_slice(), weight);

        let mut search = Search::new(springs, weight, vec![[0.; 6]; 2]);
        assert!(search.go());
        let mut balanced = [[0.; 6]; 2];
        Search::hold(&search.springs, &search.x, &mut balanced);
        for (row, expected) in balanced.iter_mut().zip(&search.weight) {
            for k in 0..6 {
                row[k] -= expected[k];
            }
        }
        assert!(dot(&balanced, &balanced) <= CLOSE * CLOSE * dot(&search.weight, &search.weight));
    }
}
