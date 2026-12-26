//! Signed-world membership, stable source selection and detached smoke.
//! Ground rendering draws all eligible roots without consulting this budget.
#[cfg(target_arch = "wasm32")]
use super::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use crate::Vector3;
use std::collections::{HashMap, HashSet};

type Root = [i64; 2];
type Group = u32;
type Tile = (Group, i64, i64);

const FACES: [[i64; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];
const SEPARATION: i64 = 6;
const EMISSION_INTERVAL: f32 = 0.58;
const BIRTHS: usize = 5;
const AIRBORNE: usize = 48;
const AUDIO_FEEDS: usize = 6;
const LIGHT_FEEDS: usize = 12;

#[derive(Clone, Copy)]
pub(super) struct Site {
    pub key: Root,
    pub at: Vector3,
    pub gas: f32,
    pub smoke: f32,
    pub wind: [f32; 2],
}

struct Member {
    height: f64,
    group: Group,
    seen: u64,
}

#[derive(Default)]
struct Topology {
    sites: HashMap<Root, Member>,
    groups: HashMap<Group, Vec<Root>>,
    dirty: HashSet<Group>,
    seeds: Vec<Root>,
    next: Group,
    frame: u64,
}

fn neighbors([x, y]: Root) -> impl Iterator<Item = Root> {
    FACES.into_iter().map(move |[a, b]| [x + a, y + b])
}

impl Topology {
    fn update(&mut self, sites: &[Site]) -> usize {
        self.frame += 1;
        for s in sites {
            let member = self.sites.entry(s.key).or_insert_with(|| {
                self.seeds.push(s.key);
                Member {
                    height: s.at.y,
                    group: 0,
                    seen: 0,
                }
            });
            if (member.height - s.at.y).abs() > 0.001 {
                self.seeds.push(s.key);
                self.dirty.insert(member.group);
                member.height = s.at.y;
            }
            member.seen = self.frame;
        }
        self.sites.retain(|_, m| {
            if m.seen == self.frame {
                true
            } else {
                self.dirty.insert(m.group);
                false
            }
        });
        if self.dirty.is_empty() && self.seeds.is_empty() {
            return 0;
        }
        for &key in &self.seeds {
            self.dirty.extend(
                neighbors(key)
                    .filter_map(|n| self.sites.get(&n))
                    .map(|m| m.group),
            );
        }
        let mut previous = HashMap::new();
        for group in self.dirty.drain() {
            if let Some(previous_group) = self.groups.remove(&group) {
                for key in previous_group {
                    if let Some(member) = self.sites.get_mut(&key) {
                        member.group = 0;
                        previous.insert(key, group);
                        self.seeds.push(key);
                    }
                }
            }
        }
        self.seeds.sort_unstable();
        // Visit only touched components. A newly added edge can join two
        // groups, and a removed bridge can split the old membership.
        let mut pending = Vec::new();
        let mut visited = HashSet::new();
        let mut bids = Vec::new();
        for key in self.seeds.drain(..) {
            if !visited.insert(key) {
                continue;
            }
            let mut component = vec![key];
            let mut overlap = HashMap::new();
            let mut i = 0;
            while i < component.len() {
                let root = component[i];
                if let Some(&old) = previous.get(&root) {
                    *overlap.entry(old).or_insert(0) += 1;
                }
                for neighbor in neighbors(root) {
                    let Some(peer) = self.sites.get(&neighbor) else {
                        continue;
                    };
                    if peer.group == 0
                        && (peer.height - self.sites[&root].height).abs() <= 1.2
                        && visited.insert(neighbor)
                    {
                        component.push(neighbor);
                    }
                }
                i += 1;
            }
            for (group, count) in overlap {
                bids.push((count, group, pending.len()));
            }
            pending.push(component);
        }
        // Match overlaps globally. The largest surviving piece keeps its
        // old handle on a split or merge, independent of room arrival order.
        bids.sort_unstable_by_key(|&(count, group, i)| (std::cmp::Reverse(count), group, i));
        let mut assigned = vec![0; pending.len()];
        let mut used = HashSet::new();
        for (_, group, i) in bids {
            if assigned[i] == 0 && used.insert(group) {
                assigned[i] = group;
            }
        }
        for (mut group, component) in assigned.into_iter().zip(pending) {
            if group == 0 {
                self.next += 1;
                group = self.next;
            }
            for key in &component {
                self.sites.get_mut(key).expect("active fuel member").group = group;
            }
            self.groups.insert(group, component);
        }
        visited.len()
    }
}

#[derive(Clone, Copy)]
struct Peak {
    at: Site,
    incumbent: Option<Site>,
    power: f32,
    soot: f32,
}

#[derive(Default)]
struct Sound {
    at: Vector3,
    power: f64,
    wind: f64,
    closest: Option<f64>,
}

impl Sound {
    fn add(&mut self, s: Site, listener: Vector3) {
        let range = s.at.distance(listener);
        let weight = (1. - (range / 27.).powi(2)).max(0.).powi(2) * f64::from(s.gas);
        if weight <= 0. {
            return;
        }
        self.at += s.at * weight;
        self.wind += weight * f64::from(s.wind[0].hypot(s.wind[1]));
        self.power += weight;
        self.closest = Some(self.closest.map_or(range, |d| d.min(range)));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bed {
    pub id: u32,
    pub at: Vector3,
    pub distance: f64,
    pub strength: f64,
    pub wind: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Puff {
    pub id: u32,
    pub at: Vector3,
    pub wind: [f32; 2],
    pub age: f32,
    pub steam: bool,
    lifetime: f32,
    soot: f32,
    launch: f32,
}

impl Puff {
    pub fn maturity(self) -> f32 {
        (self.age / self.lifetime).clamp(0., 1.)
    }

    pub fn density(self) -> f32 {
        let t = self.maturity();
        let opening = (self.age / if self.steam { 0.14 } else { 0.35 }).min(1.);
        self.soot * opening * (1. - t * t).powi(2) * (-0.95 * t).exp()
    }

    pub fn scale(self) -> Vector3 {
        let t = f64::from(self.maturity());
        if self.steam {
            let spread = 0.48 + 1.24 * t;
            return Vector3::new(spread, spread * (0.66 + 0.44 * t), spread);
        }
        let growth = 0.73 + 1.57 * t + 0.32 * f64::from(self.soot);
        Vector3::new(growth * 1.22, growth * (0.89 + t * 0.21), growth * 1.22)
    }
}

/// Bound the number of ray-marched volumes while letting detached smoke
/// leave gracefully. Retiring puffs keep moving with their own wind until
/// their slot is free. Source-bound flames can disappear immediately.
#[derive(Default)]
pub(super) struct VolumeSelection<const N: usize> {
    visible: Vec<(u64, f32)>,
    next: Vec<(u64, f32)>,
}

impl<const N: usize> VolumeSelection<N> {
    pub fn weight(&self, id: u64) -> Option<f32> {
        self.visible
            .iter()
            .find_map(|&(key, w)| (key == id).then_some(w))
    }

    /// Candidates are in descending priority. Each entry contains the
    /// stable source ID and whether it is detached smoke.
    pub fn select(&mut self, ranked: impl Iterator<Item = (u64, bool)> + Clone, dt: f32) -> usize {
        self.next.clear();
        let fade = (dt / 0.14).clamp(0., 1.);
        // Keep winning sources and continuing puffs. Reserve the other
        // slots for any displaced puffs finishing their last few frames.
        for (id, smoke) in ranked.clone().take(N) {
            if !smoke {
                self.next.push((id, 1.));
            } else if let Some(w) = self.weight(id) {
                self.next.push((id, (w + fade).min(1.)));
            }
        }
        if self.next.len() < N {
            for (id, smoke) in ranked.clone().skip(N) {
                if smoke {
                    if let Some(w) = self.weight(id).filter(|&w| w > fade) {
                        self.next.push((id, w - fade));
                        if self.next.len() == N {
                            break;
                        }
                    }
                }
            }
        }
        for (id, smoke) in ranked.take(N) {
            if self.next.len() == N {
                break;
            }
            if smoke && self.weight(id).is_none() {
                self.next.push((id, fade));
            }
        }
        std::mem::swap(&mut self.visible, &mut self.next);
        self.next
            .iter()
            .filter(|&&(id, _)| self.weight(id).is_none())
            .count()
    }
}

#[derive(Default)]
pub(super) struct Incidents {
    topology: Topology,
    peaks: HashMap<Tile, Peak>,
    anchors: HashMap<Tile, Root>,
    sounds: HashMap<Group, Sound>,
    ranks: Vec<(Tile, Site, f32, f64)>,
    until_birth: f32,
    serial: u32,
    pub puffs: Vec<Puff>,
    pub audio: Vec<Bed>,
    pub lights: Vec<Bed>,
    pub touched: usize,
}

fn strength(s: Site) -> f32 {
    s.gas + 0.64 * s.smoke
}

fn unit(input: u32) -> f32 {
    game_sim::grid::unit(game_sim::grid::hash32(input))
}

impl Incidents {
    /// Water on hot vegetation produces a short, pale condensation cloud.
    /// Use the same advected pool as smoke, never a new flame or sound.
    pub fn condense(&mut self, at: Vector3, power: f32, wind: [f32; 2]) {
        if self.puffs.len() >= AIRBORNE
            || self
                .puffs
                .iter()
                .any(|p| p.steam && p.at.distance(at) < 1.3)
        {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        self.puffs.push(Puff {
            id: self.serial,
            at: at + Vector3::new(0., 0.22, 0.),
            wind,
            age: 0.,
            steam: true,
            lifetime: 0.98 + 0.71 * unit(self.serial),
            soot: 0.36 + 0.79 * power.min(1.),
            launch: 0.56 + 0.56 * power.min(1.),
        });
    }

    pub fn update(
        &mut self,
        sites: &[Site],
        listener: Vector3,
        dt: f32,
        wind_at: impl Fn(Vector3) -> [f32; 2],
    ) {
        self.touched = self.topology.update(sites);
        self.peaks.clear();
        self.sounds.clear();
        self.audio.clear();
        self.lights.clear();
        for &s in sites {
            let group = self.topology.sites[&s.key].group;
            let [x, y] = s.key.map(|v| v.div_euclid(SEPARATION));
            let tile = (group, x, y);
            let p = self.peaks.entry(tile).or_insert(Peak {
                at: s,
                incumbent: None,
                power: 0.,
                soot: 0.,
            });
            if self.anchors.get(&tile) == Some(&s.key) {
                p.incumbent = Some(s);
            }
            if strength(s)
                .total_cmp(&strength(p.at))
                .then(p.at.key.cmp(&s.key))
                .is_gt()
            {
                p.at = s;
            }
            p.power += s.gas;
            p.soot += s.smoke;
            self.sounds.entry(group).or_default().add(s, listener);
        }
        self.anchors.clear();
        self.ranks.clear();
        for (&tile, peak) in &mut self.peaks {
            if let Some(incumbent) = peak
                .incumbent
                .filter(|s| 1.32 * strength(*s) >= strength(peak.at))
            {
                peak.at = incumbent;
            }
            self.anchors.insert(tile, peak.at.key);
            let s = peak.at;
            let distance = s.at.distance(listener);
            if peak.power > 0.05 && distance < 23. {
                let id = game_sim::grid::mix(tile.0, 71, tile.1 as i32, tile.2 as i32);
                self.lights.push(Bed {
                    id,
                    at: s.at + Vector3::new(0., 0.38 + f64::from(s.gas * 0.6), 0.),
                    distance,
                    strength: f64::from((0.43 * peak.power.sqrt()).min(1.85)),
                    wind: (s.wind[0].hypot(s.wind[1]) / 14.).min(1.),
                });
            }
            if peak.soot > 0.035 && distance < 47. {
                self.ranks.push((tile, s, peak.soot, distance));
            }
        }
        for (&group, sound) in &self.sounds {
            let Some(distance) = sound.closest.filter(|&distance| distance < 24.) else {
                continue;
            };
            self.audio.push(Bed {
                id: game_sim::grid::hash32(group ^ 0x15_66_4f_6a),
                at: sound.at / sound.power,
                distance,
                strength: (sound.power.powf(0.57) * 0.47).min(2.1),
                wind: (sound.wind / sound.power / 14.).min(1.) as f32,
            });
        }

        for (beds, capacity) in [
            (&mut self.audio, AUDIO_FEEDS),
            (&mut self.lights, LIGHT_FEEDS),
        ] {
            let priority = |b: &Bed| b.strength / (1. + b.distance * 0.12);
            beds.sort_unstable_by(|a, b| priority(b).total_cmp(&priority(a)).then(a.id.cmp(&b.id)));
            beds.truncate(capacity);
        }

        for puff in &mut self.puffs {
            puff.age += dt;
            let wind = wind_at(puff.at);
            let steer = 1. - (-dt / 1.25).exp();
            for (velocity, target) in puff.wind.iter_mut().zip(wind) {
                *velocity += (target - *velocity) * steer;
            }
            let lift = 0.35 + (0.46 + puff.launch * 0.74) * (-0.30 * puff.age).exp();
            let drag = 0.46 + 0.18 * puff.maturity();
            puff.at += Vector3::new(
                f64::from(puff.wind[0] * drag),
                f64::from(lift),
                f64::from(puff.wind[1] * drag),
            ) * f64::from(dt);
        }
        self.puffs
            .retain(|p| p.age < p.lifetime && p.at.distance(listener) < 70.);
        self.until_birth = (self.until_birth - dt).max(0.);
        if self.until_birth > 0. || self.ranks.is_empty() {
            return;
        }
        self.until_birth = EMISSION_INTERVAL;
        let priority =
            |soot: f32, distance: f64| f64::from(soot.sqrt().min(2.2)) / (1. + distance * 0.11);
        self.ranks.sort_unstable_by(|a, b| {
            priority(b.2, b.3)
                .total_cmp(&priority(a.2, a.3))
                .then(a.0.cmp(&b.0))
        });
        for &(_, s, soot, _) in self
            .ranks
            .iter()
            .take(BIRTHS.min(AIRBORNE - self.puffs.len()))
        {
            self.serial = self.serial.wrapping_add(1);
            let seed = unit(self.serial ^ 0x15_79_ef_19);
            self.puffs.push(Puff {
                id: self.serial,
                at: s.at + Vector3::new(0., 0.66 + f64::from(s.gas * 0.44), 0.),
                wind: s.wind,
                age: 0.04,
                steam: false,
                lifetime: 3.6 + 1.85 * seed,
                soot: (0.18 + 0.40 * soot.sqrt()).min(1.15),
                launch: s.gas,
            });
        }
    }

    pub fn counts(&self) -> [usize; 3] {
        [
            self.topology.groups.len(),
            self.peaks.len(),
            self.puffs.len(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(key: Root, gas: f32) -> Site {
        Site {
            key,
            at: Vector3::new(key[0] as f64 + 0.5, 0.2, -key[1] as f64 - 0.5),
            gas,
            smoke: 0.2,
            wind: [4., 0.],
        }
    }

    #[test]
    fn a_wet_fork_splits_only_its_connected_group_and_merge_keeps_the_larger_handle() {
        let a = (-5..=2).map(|x| root([x, 0], 0.6)).collect::<Vec<_>>();
        let unrelated = root([30, 0], 0.6);
        let samples = [a.clone(), vec![unrelated]].concat();
        let mut incident = Incidents::default();
        let east = |_| [4., 0.];
        incident.update(&samples, Vector3::ZERO, 1. / 60., east);
        let group = |i: &Incidents, key| i.topology.sites[&key].group;
        let established = group(&incident, [-5, 0]);
        let untouched = group(&incident, unrelated.key);
        assert_eq!(group(&incident, [2, 0]), established);
        assert!(incident.counts()[1] >= 2);

        let split: Vec<_> = samples
            .iter()
            .copied()
            .filter(|s| s.key != [0, 0])
            .collect();
        incident.update(&split, Vector3::ZERO, 1. / 60., east);
        let separated = group(&incident, [2, 0]);
        assert_ne!(separated, established);
        assert_eq!(group(&incident, [-5, 0]), established);
        assert_eq!(group(&incident, unrelated.key), untouched);
        assert_eq!(incident.touched, a.len() - 1);
        incident.update(&split, Vector3::ZERO, 1. / 60., east);
        assert_eq!(incident.touched, 0);

        incident.update(&samples, Vector3::ZERO, 1. / 60., east);
        assert_eq!(group(&incident, [2, 0]), established);
        assert_eq!(group(&incident, unrelated.key), untouched);
        assert_eq!(incident.audio.len(), 1);
    }

    #[test]
    fn a_diagonal_or_a_cliff_does_not_connect_a_front() {
        let mut high = root([0, 0], 0.8);
        high.at.y = 2.2;
        let mut incident = Incidents::default();
        incident.update(
            &[
                root([-1, -1], 0.8),
                root([-1, 0], 0.8),
                root([0, 1], 0.8),
                high,
            ],
            Vector3::ZERO,
            0.03,
            |_| [0.; 2],
        );
        assert_eq!(incident.counts()[0], 3);
        assert_eq!(incident.audio.len(), 3);
    }

    #[test]
    fn peak_hysteresis_ignores_small_swaps_in_power() {
        let mut incident = Incidents::default();
        let roots = [root([1, 1], 0.78), root([2, 1], 0.70)];
        let listener = Vector3::ZERO;
        incident.update(&roots, listener, 0.03, |_| [0.; 2]);
        assert_eq!(incident.lights.len(), 1);
        let initial = incident.lights[0];
        let replace = |a, b| [root([1, 1], a), root([2, 1], b)];
        incident.update(&replace(0.75, 0.84), listener, 0.03, |_| [0.; 2]);
        assert_eq!(initial.id, incident.lights[0].id);
        assert_eq!(initial.at.x, incident.lights[0].at.x);
        incident.update(&replace(0.18, 0.87), listener, 0.03, |_| [0.; 2]);
        assert_eq!(initial.id, incident.lights[0].id);
        assert_ne!(initial.at.x, incident.lights[0].at.x);
    }

    #[test]
    fn smoke_keeps_moving_across_a_turn_after_the_ground_source_is_gone() {
        let mut incident = Incidents::default();
        let s = root([-41, -20], 0.8);
        let observer = s.at + Vector3::new(8., 1., 0.);
        incident.update(&[s], observer, 0.05, |_| [4., 0.]);
        let start = incident.puffs[0];
        let turn = |_| [0., 4.];
        incident.update(&[], observer + Vector3::new(-12., 0., 0.), 0.05, turn);
        assert!(incident.audio.is_empty());
        assert!(incident.lights.is_empty());
        assert!(incident.puffs[0].wind[0] > 3.);
        for i in 0..60 {
            incident.update(&[], observer, 0.05, turn);
            assert_eq!(incident.counts(), [0, 0, 1], "frame {i}");
        }
        let mature = incident.puffs[0];
        assert_eq!(mature.id, start.id);
        assert!(mature.at.distance(start.at) > 2.);
        assert!(mature.at.x > start.at.x);
        assert!(mature.at.z > start.at.z);
        assert!(mature.at.y > start.at.y);
        assert!(mature.wind[1] > mature.wind[0]);
        for _ in 0..60 {
            incident.update(&[], observer, 0.05, turn);
        }
        assert!(incident.puffs.is_empty());
    }

    #[test]
    fn condensation_moves_with_wind_but_adds_no_fire_sources() {
        let mut scene = Incidents::default();
        let at = Vector3::new(-402.5, 0.3, 70.);
        for _ in 0..3 {
            scene.condense(at, 0.8, [3., 1.]);
        }
        scene.update(&[], at, 0.16, |_| [3., 1.]);
        assert_eq!(scene.counts(), [0, 0, 1]);
        let mist = scene.puffs[0];
        assert!(mist.steam && mist.at.x > at.x && mist.at.y > at.y);
        assert!(mist.density() > 0.4 && scene.audio.is_empty() && scene.lights.is_empty());
        for _ in 0..18 {
            scene.update(&[], at, 0.1, |_| [3., 1.]);
        }
        assert!(scene.puffs.is_empty());
    }

    #[test]
    fn displaced_smoke_fades_before_its_slot_changes_identity() {
        let mut pool = VolumeSelection::<2>::default();
        let cold = (7, true);
        let hot = (3, false);
        let new = (9, true);
        let rank = [hot, new, cold];
        pool.select([hot, cold].into_iter(), 0.15);
        assert_eq!(pool.weight(7), Some(1.));
        for i in 1..4 {
            assert_eq!(pool.select(rank.into_iter(), 0.035), 0);
            assert_eq!(pool.weight(7), Some(1. - i as f32 * 0.25));
            assert_eq!(pool.weight(9), None);
        }
        assert_eq!(pool.select(rank.into_iter(), 0.035), 1);
        assert_eq!(pool.weight(9), Some(0.25));
        assert_eq!(pool.weight(7), None);
        // An extinguished ground source never waits for the smoke fade.
        assert_eq!(pool.select([new].into_iter(), 0.035), 1);
        assert!(pool.weight(3).is_none());
        assert_eq!(pool.weight(9), Some(0.5));
    }

    #[test]
    fn continuous_births_keep_the_airborne_pool_bounded() {
        let mut incident = Incidents::default();
        let sources = (-19i64..20)
            .flat_map(|x| (-19i64..20).map(move |y| root([x, y], 0.8)))
            .collect::<Vec<_>>();
        for _ in 0..190 {
            incident.update(&sources, Vector3::ZERO, 0.08, |_| [4., 0.]);
            assert!(incident.puffs.len() <= AIRBORNE);
        }
        assert!(incident.puffs.len() >= 20);
        assert_eq!(incident.counts()[0], 1);
        assert!(incident.audio[0].distance < 2.);
        assert!(incident.audio[0].strength > 1.);
        assert!(incident.audio[0].wind > 0.);
        assert!(!incident.lights.is_empty());
        assert!(incident.lights[0].distance < 23.);
        assert!(incident.lights[0].strength > 0.);
        assert!(incident.puffs[0].density() > 0.);
        assert!(incident.puffs[0].scale().x > 0.);
    }
}
