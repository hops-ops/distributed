//! How weight finds its way to the ground. Every joint is a stiff spring, for
//! moving apart, sliding, bending and twisting. The pieces settle until all
//! springs together carry all the weight. Then the stress in each joint is
//! known, and mortar that is asked for too much parts.
use super::{Cluster, Joint, Mortar, Plan, V3};

/// Displacement and rotation of a piece, or force and moment on it.
type Six = [f64; 6];

const GRAVITY: f64 = 9.81;
/// Stiffness against sliding, as a part of that against moving apart.
const SHEAR: f64 = 0.4;
/// Where the search for the balance ends, as a part of the whole weight.
const CLOSE: f64 = 1e-3;
const ROUNDS: usize = 600;

/// The balance found last, so that the next one is found from there.
#[derive(Default)]
pub struct Load {
    /// By seat.
    last: Vec<Six>,
}

struct Spring {
    of: [usize; 2],
    /// From the centre of each piece to the joint.
    arm: [[f64; 3]; 2],
    /// Along each axis, then about each axis.
    stiff: Six,
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        a[i] * b[j] - a[j] * b[i]
    })
}

fn dot(a: &[Six], b: &[Six]) -> f64 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| a * b)
        .sum()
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
            x.get(self.of[i]).map_or([0.; 6], |x| {
                let turned = cross([x[3], x[4], x[5]], self.arm[i]);
                std::array::from_fn(|k| if k < 3 { x[k] + turned[k] } else { x[k] })
            })
        };
        let (a, b) = (end(0), end(1));
        std::array::from_fn(|k| self.stiff[k] * (b[k] - a[k]))
    }

    fn add(&self, pull: Six, out: &mut [Six]) {
        for (i, sign) in [(0, -1.), (1, 1.)] {
            if let Some(out) = out.get_mut(self.of[i]) {
                let turn = cross(self.arm[i], [pull[0], pull[1], pull[2]]);
                for k in 0..6 {
                    out[k] += sign
                        * if k < 3 {
                            pull[k]
                        } else {
                            pull[k] + turn[k - 3]
                        };
                }
            }
        }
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
    let hold = Mortar::COHESION as f64 + Mortar::FRICTION as f64 * pressure.max(0.);
    ((bent - pressure) / f64::from(Mortar::TENSION))
        .max((bent + pressure) / f64::from(Mortar::CRUSH))
        .max(slide / hold)
}

impl Load {
    /// How much of what it can bear each joint of a standing cluster carries.
    pub fn strains(&mut self, plan: &Plan, cluster: &Cluster) -> Vec<f64> {
        let centers: Vec<V3> = cluster.pieces.iter().map(|p| p.center(plan)).collect();
        let springs: Vec<_> = cluster
            .joints
            .iter()
            .map(|j| Spring::new(j, &centers))
            .collect();
        let seat = |i: usize| usize::from(cluster.pieces[i].seat);
        self.last.resize(plan.seats.len(), [0.; 6]);
        let mut x: Vec<Six> = (0..centers.len()).map(|i| self.last[seat(i)]).collect();
        let weight: Vec<Six> = cluster
            .pieces
            .iter()
            .map(|p| [0., 0., -GRAVITY * f64::from(p.mass(plan)), 0., 0., 0.])
            .collect();
        let hold = |x: &[Six]| {
            let mut out = vec![[0.; 6]; x.len()];
            for spring in &springs {
                spring.add(spring.pull(x), &mut out);
            }
            out
        };
        // Conjugate gradients, scaled by the stiffness of each piece alone.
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
        let scaled = |r: &[Six]| -> Vec<Six> {
            r.iter()
                .zip(&own)
                .map(|(r, own)| std::array::from_fn(|k| r[k] / own[k].max(1e-12)))
                .collect()
        };
        let held = hold(&x);
        let mut rest: Vec<Six> = weight
            .iter()
            .zip(&held)
            .map(|(w, h)| std::array::from_fn(|k| w[k] - h[k]))
            .collect();
        let mut z = scaled(&rest);
        let mut way = z.clone();
        let mut size = dot(&rest, &z);
        let enough = dot(&weight, &weight) * CLOSE * CLOSE;
        for _ in 0..ROUNDS {
            if dot(&rest, &rest) <= enough {
                break;
            }
            let held = hold(&way);
            let step = size / dot(&way, &held);
            for i in 0..x.len() {
                for k in 0..6 {
                    x[i][k] += step * way[i][k];
                    rest[i][k] -= step * held[i][k];
                }
            }
            z = scaled(&rest);
            let next = dot(&rest, &z);
            for (way, z) in way.iter_mut().zip(&z) {
                for k in 0..6 {
                    way[k] = z[k] + next / size * way[k];
                }
            }
            size = next;
        }
        for (i, x) in x.iter().enumerate() {
            self.last[seat(i)] = *x;
        }
        cluster
            .joints
            .iter()
            .zip(&springs)
            .map(|(joint, spring)| strain(joint, spring, spring.pull(&x)))
            .collect()
    }

    /// Part the joints that carry the most of what is too much. The others
    /// may do once these are gone, or not: ask again until nothing parts.
    pub fn part(&mut self, plan: &Plan, cluster: &mut Cluster) -> bool {
        let strains = self.strains(plan, cluster);
        let worst = strains.iter().copied().fold(1., f64::max);
        let mut any = false;
        for i in (0..strains.len()).rev() {
            if strains[i] > 1. && strains[i] >= 0.7 * worst {
                cluster.part(i);
                any = true;
            }
        }
        any
    }
}
