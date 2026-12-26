//! The old wall of a room: what stands of it, what fell, and how stones
//! tumble. Pieces, joints and weight are `distributed_game_world::masonry`.
//! Rapier moves the loose ones, only while any of them moves.
use super::*;
use distributed_game::FieldType;
use distributed_game_world::masonry::{
    center, turned, wire, Blow, Cluster, Load, Loose, Piece, Plan, V3,
};
use game_sim::{arena::snap, mobpit::ruin::PiecesReport};
use rapier3d::prelude::{
    Array2, ColliderBuilder, ColliderHandle, PhysicsWorld, Pose, RigidBodyBuilder, RigidBodyHandle,
    Rotation, Vector,
};
use std::collections::BTreeMap;

pub(super) const LOOSE_ENTITY_BASE: u32 = 2000;
/// Wire types of a loose stone's place and turn.
pub const LOOSE_POS: FieldType = FieldType::quant_centered(32.0, 16);
pub const LOOSE_TURN: FieldType = FieldType::quant_centered(1.01, 13);

/// A swing of the arm and a laser shot, as work that breaks (J) and as push
/// on what it breaks out (N s).
const SWING: [f32; 2] = [38., 300.];
const LASER: [f32; 2] = [60., 420.];
/// How hard a player leans on a loose stone in the way (N s), and the heaviest
/// that gives (kg).
const SHOVE: f32 = 90.;
const HEAVY: f32 = 150.;

/// Steps of the physics in a tick, and their length (s).
const STEPS: usize = 2;
const DT: f32 = 1. / 60.;
/// The fastest that a blow sends a stone (m/s).
const FASTEST: f32 = 4.5;
/// Part of the energy of an impact that breaks something.
const BREAKS: f32 = 0.05;
/// Space around a loose piece, so that it does not jam in its seat (m).
const SLACK: f32 = 0.005;
/// Ticks after which a stone that finds no rest is stopped.
const RESTLESS: u32 = 30 * 25;
/// What lies still may shift this far (m), and turn by 2 degrees (cosine of
/// half of it), before it counts as moving.
const NUDGE: f32 = 0.02;
const NUDGED: f32 = 0.999_85;
/// The most loose things in a room. The lightest crumble beyond that.
const MOST_LOOSE: usize = 400;

/// Pieces that came out of the wall together.
struct Rubble {
    cluster: Cluster,
    at: V3,
    turn: [f32; 4],
    speed: V3,
    spin: V3,
    /// Ticks since it began to move, 0 where it lies still.
    moving: u32,
}

impl Rubble {
    fn new(plan: &Plan, cluster: Cluster, speed: V3, spin: V3) -> Self {
        Self {
            at: center(plan, &cluster.pieces),
            turn: [0., 0., 0., 1.],
            cluster,
            speed,
            spin,
            moving: 1,
        }
    }

    fn lies(&self) -> Loose {
        Loose {
            at: self.at,
            turn: self.turn,
            pieces: self.cluster.pieces.clone(),
        }
    }

    /// A point of the room, on the pieces as they were built.
    fn built(&self, plan: &Plan, point: V3) -> V3 {
        let [x, y, z, w] = self.turn;
        let off = turned(
            [-x, -y, -z, w],
            std::array::from_fn(|k| point[k] - self.at[k]),
        );
        let center = center(plan, &self.cluster.pieces);
        std::array::from_fn(|k| center[k] + off[k])
    }

    /// Where it is on the wire, so that everybody collides with the same.
    fn rest(&mut self) {
        self.moving = 0;
        self.at = self.at.map(|v| snap(LOOSE_POS, v));
        self.turn = self.turn.map(|v| snap(LOOSE_TURN, v));
        (self.speed, self.spin) = ([0.; 3], [0.; 3]);
    }
}

/// The physics of the loose pieces among those that stand.
struct Tumble {
    world: PhysicsWorld,
    standing: Vec<(Piece, ColliderHandle)>,
    bodies: BTreeMap<u32, RigidBodyHandle>,
}

fn vector(v: V3) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

/// The box of a piece around `origin`, a little smaller than its seat.
fn block(plan: &Plan, piece: &Piece, origin: V3) -> ColliderBuilder {
    let [lo, hi] = piece.bounds(plan);
    let half: V3 = std::array::from_fn(|k| 0.5 * (hi[k] - lo[k]) - SLACK);
    let at: V3 = std::array::from_fn(|k| 0.5 * (hi[k] + lo[k]) - origin[k]);
    let volume = 8. * half.iter().product::<f32>();
    ColliderBuilder::cuboid(half[0], half[1], half[2])
        .translation(vector(at))
        .density(piece.mass(plan) / volume)
        .friction(0.7)
        .restitution(0.05)
}

impl Tumble {
    fn new(floor: &Colliders) -> Self {
        let mut world = PhysicsWorld {
            gravity: Vector::new(0., 0., -9.81),
            ..PhysicsWorld::default()
        };
        world.integration_parameters.dt = DT;
        if let Some(field) = floor.terrain() {
            // Rapier's fields rise along y. Turned upright, their rows run
            // toward -y.
            let (nx, ny) = field.size();
            let heights = Array2::from_fn(ny, nx, |row, x| {
                field.samples()[(ny - 1 - row) * nx + x].max(-9.)
            });
            let [w, d] = [nx, ny].map(|n| (n - 1) as f32 * field.cell());
            let middle = Vector::new(field.min()[0] + 0.5 * w, field.min()[1] + 0.5 * d, 0.);
            let half = std::f32::consts::FRAC_1_SQRT_2;
            let upright = Rotation::from_xyzw(half, 0., 0., half);
            world.insert_collider(
                ColliderBuilder::heightfield(heights, Vector::new(w, 1., d))
                    .position(Pose::from_parts(middle, upright))
                    .friction(0.9),
                None,
            );
        }
        Self {
            world,
            standing: Vec::new(),
            bodies: BTreeMap::new(),
        }
    }

    /// Take out what stands no longer and put in what is new.
    fn stand(&mut self, plan: &Plan, pieces: &[Piece]) {
        let world = &mut self.world;
        self.standing.retain(|(piece, handle)| {
            let stays = pieces.contains(piece);
            if !stays {
                world.remove_collider(*handle);
            }
            stays
        });
        for piece in pieces {
            if !self.standing.iter().any(|(p, _)| p == piece) {
                let handle = world.insert_collider(block(plan, piece, [0.; 3]), None);
                self.standing.push((*piece, handle));
            }
        }
    }

    fn put(&mut self, plan: &Plan, id: u32, rubble: &Rubble) {
        self.remove(id);
        let [x, y, z, w] = rubble.turn;
        let body = self.world.insert_body(
            RigidBodyBuilder::dynamic()
                .pose(Pose::from_parts(
                    vector(rubble.at),
                    Rotation::from_xyzw(x, y, z, w).normalize(),
                ))
                .linvel(vector(rubble.speed))
                .angvel(vector(rubble.spin))
                .linear_damping(0.05)
                .angular_damping(0.5)
                .sleeping(rubble.moving == 0),
        );
        let origin = center(plan, &rubble.cluster.pieces);
        for piece in &rubble.cluster.pieces {
            self.world
                .insert_collider(block(plan, piece, origin), Some(body));
        }
        self.bodies.insert(id, body);
    }

    fn remove(&mut self, id: u32) {
        if let Some(body) = self.bodies.remove(&id) {
            self.world.remove_body_with_colliders(body, true);
        }
    }

    /// Where something pressed hardest on a body.
    fn pressed(&self, id: u32) -> Option<V3> {
        let body = &self.world.bodies[*self.bodies.get(&id)?];
        let (_, pair) = body
            .colliders()
            .iter()
            .flat_map(|&c| self.world.contact_pairs_with(c))
            .map(|pair| (pair.max_impulse().0, pair))
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let (_, contact) = pair.find_deepest_contact()?;
        let on = self.world.colliders.get(pair.collider1)?;
        Some((on.position() * contact.local_p1).into())
    }
}

/// The wall of a room and all that came out of it.
pub(super) struct Ruin {
    plan: Plan,
    standing: Cluster,
    load: Load,
    /// Something was taken out since the weight was last found to hold.
    unsure: bool,
    loose: BTreeMap<u32, Rubble>,
    next: u32,
    tumble: Option<Tumble>,
    /// Told to viewers: [`wire::pack_damage`].
    pub damage: Vec<u8>,
    /// What the stones block has changed.
    changed: bool,
}

/// A ruin at rest or not, for a room that sleeps.
#[derive(Debug, Serialize, Deserialize, Default)]
pub(super) struct SavedRuin {
    standing: String,
    parted: Vec<[u16; 2]>,
    /// The loose pieces, as [`wire::pack_loose`], and the gaps in each.
    loose: Vec<(String, Vec<[u16; 2]>)>,
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
    let pairs = text.as_bytes().as_chunks::<2>().0;
    pairs
        .iter()
        .map(|p| digit(p[0]) << 4 | digit(p[1]))
        .collect()
}

fn joined(plan: &Plan, pieces: Vec<Piece>, parted: Vec<[u16; 2]>) -> Cluster {
    let mut cluster = Cluster {
        parted,
        ..Cluster::default()
    };
    for piece in pieces {
        cluster.lay(plan, piece);
    }
    cluster
}

impl Ruin {
    pub fn new(plan: &Plan) -> Self {
        Self {
            standing: plan.built(),
            plan: plan.clone(),
            load: Load::default(),
            unsure: false,
            loose: BTreeMap::new(),
            next: 0,
            tumble: None,
            damage: Vec::new(),
            changed: false,
        }
    }

    pub fn save(&self) -> SavedRuin {
        SavedRuin {
            standing: hex(&self.damage),
            parted: self.standing.parted.clone(),
            loose: self
                .loose
                .values()
                .map(|r| {
                    let mut data = Vec::new();
                    wire::pack_loose(&self.plan, &r.lies(), &mut data);
                    (hex(&data), r.cluster.parted.clone())
                })
                .collect(),
        }
    }

    pub fn restore(&mut self, saved: SavedRuin) {
        self.damage = unhex(&saved.standing);
        let standing = wire::unpack_damage(&self.plan, &self.damage);
        self.standing = joined(&self.plan, standing, saved.parted);
        for (data, parted) in saved.loose {
            for lies in wire::unpack_loose(&self.plan, &unhex(&data)) {
                let cluster = joined(&self.plan, lies.pieces, parted.clone());
                let mut rubble = Rubble::new(&self.plan, cluster, [0.; 3], [0.; 3]);
                (rubble.at, rubble.turn) = (lies.at, lies.turn);
                self.add(rubble);
            }
        }
        (self.unsure, self.changed) = (true, true);
    }

    /// Whether weight or a stone still moves.
    pub fn restless(&self) -> bool {
        self.unsure || self.loose.values().any(|r| r.moving > 0)
    }

    pub fn views(&self) -> impl Iterator<Item = (u32, LooseView)> + '_ {
        self.loose.iter().map(|(&id, r)| {
            let ([x, y, z], [qx, qy, qz, qw]) = (r.at, r.turn);
            let view = LooseView {
                pieces: wire::pack(&self.plan, &r.cluster.pieces),
                still: r.moving == 0,
                x,
                y,
                z,
                qx,
                qy,
                qz,
                qw,
            };
            (LOOSE_ENTITY_BASE + id, view)
        })
    }

    /// What blocks the way now, if that changed since the last time.
    pub fn news(&mut self) -> Option<PiecesReport> {
        std::mem::take(&mut self.changed).then(|| {
            let mut loose = Vec::new();
            for rubble in self.loose.values().filter(|r| r.moving == 0) {
                wire::pack_loose(&self.plan, &rubble.lies(), &mut loose);
            }
            PiecesReport {
                damage: self.damage.clone(),
                loose,
                ..PiecesReport::default()
            }
        })
    }

    fn add(&mut self, rubble: Rubble) {
        let id = self.next;
        self.next += 1;
        if let Some(tumble) = &mut self.tumble {
            tumble.put(&self.plan, id, &rubble);
        }
        self.loose.insert(id, rubble);
    }

    fn roll(&mut self) -> f32 {
        self.next += 1;
        game_sim::grid::unit(game_sim::grid::hash32(self.next ^ 0x7e57_ab1e))
    }

    /// Whatever hangs on nothing now comes out of the wall.
    fn shed(&mut self, speed: impl Fn(&Plan, &Cluster) -> V3) {
        for cluster in self.standing.shed(true) {
            let speed = speed(&self.plan, &cluster);
            // A chunk of the wall topples. A single stone tumbles.
            let wild = if cluster.pieces.len() > 3 { 0.1 } else { 0.5 };
            let spin = std::array::from_fn(|_| (self.roll() - 0.5) * wild);
            self.add(Rubble::new(&self.plan, cluster, speed, spin));
        }
        self.damage = wire::pack_damage(&self.plan, &self.standing.pieces);
        if let Some(tumble) = &mut self.tumble {
            tumble.stand(&self.plan, &self.standing.pieces);
        }
        (self.unsure, self.changed) = (true, true);
    }

    /// A swing meets the closest stone in front, wherever between the knees
    /// and the head it is, so that a hole grows to the size of a body. A
    /// player who aims hits what they aim at.
    pub fn swing(&mut self, solids: &Colliders, at: V3, face: f32, pitch: Option<f32>) {
        let ray = |up: f32, side: f32, pitch: f32| {
            let (s, c) = (face + side).sin_cos();
            let way = [c * pitch.cos(), s * pitch.cos(), pitch.sin()];
            let ray = Ray::new([at[0], at[1], at[2] + up], way, ATTACK_RANGE).mask(LAYER_PIECE);
            Some((solids.raycast(&ray)?, way))
        };
        let hit = match pitch {
            Some(pitch) => ray(EYE_HEIGHT, 0., pitch),
            None => [1.1, 0.75, 1.45, 0.42]
                .into_iter()
                .flat_map(|up| [0., 0.16, -0.16].map(|side| (up, side)))
                .filter_map(|(up, side)| ray(up, side, 0.))
                .min_by(|a, b| a.0.distance.total_cmp(&b.0.distance)),
        };
        if let Some((hit, way)) = hit {
            self.hit(hit.point, way, SWING);
        }
    }

    /// A laser shot ends at a point of the room.
    pub fn shot(&mut self, from: V3, to: V3) {
        let way: V3 = std::array::from_fn(|k| to[k] - from[k]);
        let far = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        if far > 1e-3 {
            self.hit(to, way.map(|v| v / far), LASER);
        }
    }

    /// A player walks against something. A loose stone gives, if it is not too
    /// heavy, so that rubble does not close a way that was hewn.
    pub fn shove(&mut self, solids: &Colliders, at: V3, face: f32) {
        let (s, c) = face.sin_cos();
        let way = [c, s, 0.];
        for up in [0.45, 0.65, 0.85, 1.05, 1.25, 1.45] {
            for side in [0., 0.25, -0.25] {
                let from = [at[0] - s * side, at[1] + c * side, at[2] + up];
                let ray = Ray::new(from, way, 0.6).mask(LAYER_PIECE);
                let Some(hit) = solids.raycast(&ray) else {
                    continue;
                };
                let light = |r: &Rubble| r.moving == 0 && r.cluster.mass(&self.plan) < HEAVY;
                // What a player runs into is a box around the stone.
                if let Some(id) = self.lying_at(hit.point, 0.15) {
                    if self.loose.get(&id).is_some_and(light) {
                        self.crack(id, hit.point, 0., 0, [c * SHOVE, s * SHOVE, 0.3 * SHOVE]);
                    }
                }
            }
        }
    }

    /// Something hits at a point of the room, coming along `way`.
    fn hit(&mut self, at: V3, way: V3, [work, push]: [f32; 2]) {
        let key = (self.roll() * 1e9) as u32;
        let far = |a: V3, b: V3| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        // With stones behind it a stone springs back out of its seat, straight
        // away from the wall so that it does not jam.
        let behind: V3 = std::array::from_fn(|k| at[k] + 0.42 * way[k]);
        let backed = self.standing.piece_at(&self.plan, behind, 0.02).is_some()
            || self.lying_at(behind, 0.02).is_some();
        let way = if backed && way[1].abs() > 0.3 {
            [-0.1 * way[0], -0.9 * way[1].signum(), 0.]
        } else {
            way
        };
        if let Some(place) = self.standing.piece_at(&self.plan, at, 0.06) {
            self.standing
                .strike(&self.plan, place, Blow { at, work }, key);
            self.shed(|plan, cluster| {
                let near = (1.4 - far(center(plan, &cluster.pieces), at) / 0.6).clamp(0., 1.);
                let fast = (push / cluster.mass(plan)).min(FASTEST);
                way.map(|v| v * fast * near)
            });
        } else if let Some(id) = self.lying_at(at, 0.08) {
            self.crack(id, at, work, key, way.map(|v| v * push));
        }
    }

    /// The loose thing within `far` of a point of the room.
    fn lying_at(&self, at: V3, far: f32) -> Option<u32> {
        let mut loose = self.loose.iter();
        let hit = loose.find(|(_, r)| {
            let on = r.built(&self.plan, at);
            r.cluster.piece_at(&self.plan, on, far).is_some()
        });
        hit.map(|(&id, _)| id)
    }

    /// Break a loose thing at a point of the room, and push its parts.
    fn crack(&mut self, id: u32, point: V3, work: f32, key: u32, push: V3) {
        let Some(mut rubble) = self.loose.remove(&id) else {
            return;
        };
        let (plan, on) = (&self.plan, rubble.built(&self.plan, point));
        let origin = center(plan, &rubble.cluster.pieces);
        if let Some(place) = rubble.cluster.piece_at(plan, on, 0.5) {
            let blow = Blow { at: on, work };
            rubble.cluster.strike(plan, place, blow, key);
        }
        let mut parts = rubble.cluster.shed(false);
        parts.push(rubble.cluster);
        parts.retain(|c| !c.pieces.is_empty());
        let mass: f32 = parts.iter().map(|c| c.mass(plan)).sum();
        let moved: Vec<_> = parts
            .into_iter()
            .map(|cluster| {
                let c = center(plan, &cluster.pieces);
                let arm = turned(rubble.turn, std::array::from_fn(|k| c[k] - origin[k]));
                let [a, b] = [rubble.spin, arm];
                let swing = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                Rubble {
                    at: std::array::from_fn(|k| rubble.at[k] + arm[k]),
                    turn: rubble.turn,
                    speed: std::array::from_fn(|k| {
                        let pushed = (push[k] / mass).clamp(-FASTEST, FASTEST);
                        rubble.speed[k] + swing[k] + pushed
                    }),
                    spin: rubble.spin,
                    cluster,
                    moving: 1,
                }
            })
            .collect();
        if let Some(tumble) = &mut self.tumble {
            tumble.remove(id);
        }
        for part in moved {
            self.add(part);
        }
        self.changed = true;
    }

    /// One tick: weight finds its way, and loose stones move.
    pub fn advance(&mut self, floor: &Colliders) {
        if self.unsure {
            self.unsure = self.load.part(&self.plan, &mut self.standing);
            if self.unsure {
                self.shed(|_, _| [0.; 3]);
            }
        }
        if self.loose.values().all(|r| r.moving == 0) {
            self.tumble = None;
            return;
        }
        if self.tumble.is_none() {
            let mut tumble = Tumble::new(floor);
            tumble.stand(&self.plan, &self.standing.pieces);
            for (&id, rubble) in &self.loose {
                tumble.put(&self.plan, id, rubble);
            }
            self.tumble = Some(tumble);
        }
        for _ in 0..STEPS {
            self.step();
        }
        if self.loose.len() > MOST_LOOSE {
            self.crumble();
        }
    }

    fn step(&mut self) {
        let Some(tumble) = &mut self.tumble else {
            return;
        };
        tumble.world.step();
        let mut broken = Vec::new();
        for (&id, rubble) in &mut self.loose {
            let body = &tumble.world.bodies[tumble.bodies[&id]];
            if body.is_sleeping() {
                if rubble.moving > 0 {
                    rubble.rest();
                    self.changed = true;
                }
                continue;
            }
            let at: V3 = body.translation().into();
            let turn = body.rotation().to_array();
            let same: f32 = turn.iter().zip(rubble.turn).map(|(a, b)| a * b).sum();
            if rubble.moving == 0 {
                let far = (0..3).map(|k| (at[k] - rubble.at[k]).powi(2)).sum::<f32>();
                if far < NUDGE * NUDGE && same.abs() > NUDGED {
                    continue;
                }
                // Something pushed it: what it blocked is free again.
                self.changed = true;
            }
            rubble.moving += 1;
            let speed: V3 = body.linvel().into();
            // What it lost at once, apart from what gravity gave it.
            let mut lost = 0.;
            for k in 0..3 {
                let fall = if k == 2 { -9.81 * DT } else { 0. };
                lost += (speed[k] - rubble.speed[k] - fall).powi(2);
            }
            let work = BREAKS * 0.5 * body.mass() * lost;
            rubble.at = at;
            rubble.speed = speed;
            rubble.spin = body.angvel().into();
            // The turn whose numbers are close to the last ones.
            rubble.turn = turn.map(|v| if same < 0. { -v } else { v });
            if work > 2. {
                broken.push((id, work));
            } else if rubble.at[2] < -8. {
                broken.push((id, f32::INFINITY));
            }
        }
        for (id, work) in broken {
            if work.is_infinite() {
                // It fell out of the world.
                self.loose.remove(&id);
                if let Some(tumble) = &mut self.tumble {
                    tumble.remove(id);
                }
                continue;
            }
            let point = self.tumble.as_ref().and_then(|t| t.pressed(id));
            let whole = self.loose[&id].cluster.clone();
            let key = (self.roll() * 1e9) as u32;
            if let Some(point) = point {
                // Broken only if something of it came apart.
                let on = self.loose[&id].built(&self.plan, point);
                let mut test = whole.clone();
                if let Some(place) = test.piece_at(&self.plan, on, 0.5) {
                    test.strike(&self.plan, place, Blow { at: on, work }, key);
                    if test.pieces != whole.pieces || !test.shed(false).is_empty() {
                        self.crack(id, point, work, key, [0.; 3]);
                    } else if let Some(rubble) = self.loose.get_mut(&id) {
                        rubble.cluster = test;
                    }
                }
            }
        }
        let late: Vec<u32> = self
            .loose
            .iter()
            .filter(|(_, r)| r.moving > RESTLESS * STEPS as u32)
            .map(|(&id, _)| id)
            .collect();
        for id in late {
            let rubble = self.loose.get_mut(&id).expect("it is loose");
            rubble.rest();
            self.changed = true;
            if let Some(tumble) = &mut self.tumble {
                tumble.put(&self.plan, id, &self.loose[&id]);
            }
        }
    }

    /// Too much lies around: the lightest things that lie still are gravel.
    fn crumble(&mut self) {
        let mut still: Vec<(f32, u32)> = self
            .loose
            .iter()
            .filter(|(_, r)| r.moving == 0)
            .map(|(&id, r)| (r.cluster.mass(&self.plan), id))
            .collect();
        still.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id) in still.iter().take(self.loose.len() - MOST_LOOSE) {
            self.loose.remove(id);
            if let Some(tumble) = &mut self.tumble {
                tumble.remove(*id);
            }
            self.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Heightfield;
    use distributed_game_world::masonry::wall::wall;
    use std::time::Instant;

    fn floor() -> Colliders {
        // A slope along y tells whether the physics has it the right way.
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, y| 0.05 * y);
        Colliders::new().with_terrain(ground, 1)
    }

    fn ruin() -> Ruin {
        Ruin::new(&wall(4, [-60, -4], [120, 41], -0.2))
    }

    /// Until nothing moves, in ticks.
    fn settle(ruin: &mut Ruin) -> usize {
        let floor = floor();
        for tick in 0..3000 {
            ruin.advance(&floor);
            if !ruin.restless() {
                return tick;
            }
        }
        panic!(
            "{} things find no rest",
            ruin.loose.values().filter(|r| r.moving > 0).count()
        );
    }

    #[test]
    fn an_untouched_wall_does_nothing() {
        let mut ruin = ruin();
        assert!(!ruin.restless() && ruin.news().is_none());
        ruin.advance(&floor());
        assert!(ruin.tumble.is_none() && ruin.damage.is_empty() && ruin.views().count() == 0);
    }

    #[test]
    fn stones_come_out_and_lie_on_the_ground() {
        let mut ruin = ruin();
        let mut swings = 0;
        while ruin.loose.len() < 5 {
            swings += 1;
            assert!(swings < 40);
            ruin.hit([2., -0.28, 1.], [0., 1., 0.], SWING);
        }
        let ticks = settle(&mut ruin);
        println!(
            "{swings} swings for {}, still after {ticks} ticks",
            ruin.loose.len()
        );
        assert!(ruin.standing.pieces.len() > 200, "the wall still stands");
        for rubble in ruin.loose.values() {
            let [_, y, z] = rubble.at;
            let height = z - 0.05 * y;
            assert!((0.02..1.6).contains(&height), "{:?}", rubble.at);
        }
        assert!(ruin.loose.values().any(|r| r.at[2] - 0.05 * r.at[1] < 0.35));
        let news = ruin.news().expect("news");
        let lying = wire::unpack_loose(&ruin.plan, &news.loose);
        assert_eq!(lying.len(), ruin.loose.len());
        assert!(ruin.news().is_none());
    }

    /// Swing at a wall for some seconds without moving.
    fn hew(ruin: &mut Ruin, swings: usize) {
        let floor = floor();
        let mut solids = Colliders::new();
        for _ in 0..swings {
            ruin.changed = true;
            if let Some(news) = ruin.news() {
                solids = Colliders::new();
                for (solid, base) in game_sim::mobpit::ruin::solids(
                    &ruin.plan,
                    &wire::unpack_damage(&ruin.plan, &news.damage),
                    &wire::unpack_loose(&ruin.plan, &news.loose),
                ) {
                    solids.push_with_base(solid, base);
                }
            }
            ruin.swing(&solids, [2., -1.1, 0.], std::f32::consts::FRAC_PI_2, None);
            for _ in 0..12 {
                ruin.advance(&floor);
            }
        }
    }

    #[test]
    fn what_lies_still_stays_so_while_others_move() {
        let mut ruin = ruin();
        hew(&mut ruin, 8);
        settle(&mut ruin);
        let lying = ruin.loose.len();
        // Far away from them.
        while ruin.loose.len() == lying {
            ruin.hit([3.8, -0.28, 1.8], [0., 1., 0.], LASER);
        }
        for _ in 0..20 {
            ruin.advance(&floor());
            let still = ruin.loose.values().filter(|r| r.moving == 0).count();
            assert!(still >= lying - 1, "{still} of {lying}");
        }
    }

    #[test]
    fn a_wall_cut_at_its_foot_comes_down_and_breaks() {
        let mut ruin = ruin();
        let start = ruin.standing.pieces.len();
        let mut swings = 0;
        // Along the foot, in and out again.
        while ruin.standing.pieces.len() > start / 2 {
            let x = -0.5 + 4.4 * ((swings * 7 % 23) as f32 / 23.);
            let z = 0.1 + 0.5 * ((swings * 5 % 11) as f32 / 11.);
            for y in [-0.28, -0.02, 0.12] {
                ruin.hit([x, y, z], [0., 1., 0.], SWING);
            }
            ruin.advance(&floor());
            swings += 1;
            assert!(swings < 600, "{} left", ruin.standing.pieces.len());
        }
        let clock = Instant::now();
        let mut worst = 0_f64;
        let mut ticks = 0;
        let floor = floor();
        while ruin.restless() && ticks < 3000 {
            let start = Instant::now();
            ruin.advance(&floor);
            worst = worst.max(start.elapsed().as_secs_f64() * 1e3);
            ticks += 1;
        }
        println!(
            "{swings} rounds, {} loose, {} stand, {ticks} ticks, mean {:.2} ms, worst {worst:.2} ms, {} bytes",
            ruin.loose.len(),
            ruin.standing.pieces.len(),
            clock.elapsed().as_secs_f64() * 1e3 / f64::from(ticks),
            serde_json::to_vec(&ruin.save()).unwrap().len(),
        );
        assert!(!ruin.restless());
        assert!(
            ruin.loose.values().all(|r| r.cluster.pieces.len() < 60),
            "it broke up"
        );
    }

    #[test]
    fn a_ruin_comes_back_as_it_was() {
        let mut ruin = ruin();
        for i in 0..24 {
            ruin.hit([1. + 0.05 * i as f32, -0.28, 0.9], [0., 1., 0.], LASER);
        }
        settle(&mut ruin);
        let text = serde_json::to_string(&ruin.save()).unwrap();
        let mut again = self::ruin();
        again.restore(serde_json::from_str(&text).unwrap());
        assert_eq!(again.damage, ruin.damage);
        let lies = |r: &Ruin| r.loose.values().map(Rubble::lies).collect::<Vec<_>>();
        assert_eq!(lies(&again), lies(&ruin));
        settle(&mut again);
        assert_eq!(again.damage, ruin.damage, "nothing more fell");
        let moved = lies(&again)
            .iter()
            .zip(lies(&ruin))
            .map(|(a, b)| (0..3).map(|k| (a.at[k] - b.at[k]).abs()).fold(0., f32::max))
            .fold(0., f32::max);
        assert!(moved < 0.05, "{moved}");
    }
}
