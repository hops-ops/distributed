//! The old wall or cottage of a room: what stands of it, what fell, and how
//! its pieces tumble. Pieces, joints and weight are `distributed_game_world::masonry`.
//! Rapier moves the loose ones, only while any of them moves.
use super::*;
use distributed_game::FieldType;
use distributed_game_world::masonry::{
    center, moved, turned, wire, Blow, Cluster, Frame, Load, Loose, Piece, Plan, V3,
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
/// From how many pieces on something loose may break under its own weight, and
/// the hardest stop that counts (g).
const MANY: usize = 4;
const HARD: f32 = 6.;
/// Steps after which a stone that finds no rest is stopped, and one that only
/// trembles where it is.
const RESTLESS: u32 = 60 * 25;
const TREMBLES: u32 = 60 * 3;
/// How far it trembles at most (m), and by 2 degrees (cosine of half of it).
const NUDGE: f32 = 0.02;
const NUDGED: f32 = 0.999_85;
/// What lies still gives way to a hit that would send it off this fast (m/s).
const KNOCK: f32 = 0.5;
/// The most loose things in a room. The lightest crumble beyond that.
const MOST_LOOSE: usize = 400;

/// Pieces that came out of the wall together.
struct Rubble {
    cluster: Cluster,
    at: V3,
    turn: [f32; 4],
    speed: V3,
    spin: V3,
    /// Steps since it began to move, 0 where it lies still.
    moving: u32,
    /// Where it was when it last got somewhere, and at which of those steps.
    spot: (V3, [f32; 4], u32),
    /// The hardest stop since its weight was last looked at (m/s).
    jolt: f32,
    /// The box around it.
    bounds: [V3; 2],
}

impl Rubble {
    fn new(plan: &Plan, cluster: Cluster, speed: V3, spin: V3) -> Self {
        let (at, turn) = (center(plan, &cluster.pieces), [0., 0., 0., 1.]);
        Self {
            at,
            turn,
            cluster,
            speed,
            spin,
            moving: 1,
            spot: (at, turn, 0),
            jolt: 0.,
            bounds: [[0.; 3]; 2],
        }
    }

    fn lies(&self) -> Loose {
        Loose {
            at: self.at,
            turn: self.turn,
            pieces: self.cluster.pieces.clone(),
        }
    }

    /// What took it from where it was built.
    fn moved(&self, plan: &Plan) -> Frame {
        moved(plan, &self.cluster.pieces, self.at, self.turn)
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
    standing: Vec<(Piece, Vec<ColliderHandle>)>,
    bodies: BTreeMap<u32, RigidBodyHandle>,
}

fn vector(v: V3) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

/// The boxes of a piece around `origin`, a little smaller than its seat.
fn blocks(plan: &Plan, piece: &Piece, origin: V3) -> Vec<ColliderBuilder> {
    let frame = plan.frame(piece);
    let [x, y, z, w] = frame.turn;
    let turn = Rotation::from_xyzw(x, y, z, w).normalize();
    let boxes = piece.blocks(plan);
    let half = |[lo, hi]: [V3; 2]| -> V3 { std::array::from_fn(|k| 0.5 * (hi[k] - lo[k]) - SLACK) };
    let volume = |b: &[V3; 2]| 8. * half(*b).iter().product::<f32>();
    let density = piece.mass(plan) / boxes.iter().map(volume).sum::<f32>();
    boxes
        .iter()
        .map(|&[lo, hi]| {
            let at = frame.place(std::array::from_fn(|k| 0.5 * (hi[k] + lo[k])));
            let at = vector(std::array::from_fn(|k| at[k] - origin[k]));
            let half = half([lo, hi]);
            ColliderBuilder::cuboid(half[0], half[1], half[2])
                .position(Pose::from_parts(at, turn))
                .density(density)
                .friction(0.7)
                .restitution(0.05)
        })
        .collect()
}

const NOTHING: [V3; 2] = [[f32::MAX; 3], [f32::MIN; 3]];

/// The box around two others.
fn around([a, b]: [V3; 2], [c, d]: [V3; 2]) -> [V3; 2] {
    [
        std::array::from_fn(|k| a[k].min(c[k])),
        std::array::from_fn(|k| b[k].max(d[k])),
    ]
}

fn grown([lo, hi]: [V3; 2], by: f32) -> [V3; 2] {
    [lo.map(|v| v - by), hi.map(|v| v + by)]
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
        self.standing.retain(|(piece, handles)| {
            let stays = pieces.contains(piece);
            if !stays {
                for &handle in handles {
                    world.remove_collider(handle);
                }
            }
            stays
        });
        for piece in pieces {
            if !self.standing.iter().any(|(p, _)| p == piece) {
                let blocks = blocks(plan, piece, [0.; 3]).into_iter();
                let handles = blocks.map(|b| world.insert_collider(b, None)).collect();
                self.standing.push((*piece, handles));
            }
        }
    }

    /// What lies still is firm ground for all that moves.
    fn put(&mut self, plan: &Plan, id: u32, rubble: &Rubble) {
        self.remove(id);
        let [x, y, z, w] = rubble.turn;
        let body = if rubble.moving > 0 {
            RigidBodyBuilder::dynamic()
        } else {
            RigidBodyBuilder::fixed()
        };
        let body = self.world.insert_body(
            body.pose(Pose::from_parts(
                vector(rubble.at),
                Rotation::from_xyzw(x, y, z, w).normalize(),
            ))
            .linvel(vector(rubble.speed))
            .angvel(vector(rubble.spin))
            .linear_damping(0.05)
            .angular_damping(0.5),
        );
        let origin = center(plan, &rubble.cluster.pieces);
        for (i, piece) in rubble.cluster.pieces.iter().enumerate() {
            for block in blocks(plan, piece, origin) {
                let block = block.user_data(i as u128);
                self.world.insert_collider(block, Some(body));
            }
        }
        self.bodies.insert(id, body);
    }

    fn remove(&mut self, id: u32) {
        if let Some(body) = self.bodies.remove(&id) {
            self.world.remove_body_with_colliders(body, true);
        }
    }

    /// Where a body lies on something, and with which of its pieces.
    fn lies_on(&self, id: u32) -> Vec<(u16, V3)> {
        let mut on = Vec::new();
        for &own in self.world.bodies[self.bodies[&id]].colliders() {
            for pair in self.world.contact_pairs_with(own) {
                let collider = &self.world.colliders[own];
                let first = pair.collider1 == own;
                let points = pair.manifolds().iter().flat_map(|m| &m.points);
                on.extend(points.filter(|p| p.data.impulse > 0.).map(|p| {
                    let at = if first { p.local_p1 } else { p.local_p2 };
                    let at = collider.position() * at;
                    (collider.user_data as u16, at.into())
                }));
            }
        }
        on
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

/// The wall or cottage of a room and all that came out of it.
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
    /// The loose pieces, as [`wire::pack_loose`], the gaps in each, and
    /// whether it moves.
    loose: Vec<(String, Vec<[u16; 2]>, bool)>,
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
                    (hex(&data), r.cluster.parted.clone(), r.moving > 0)
                })
                .collect(),
        }
    }

    pub fn restore(&mut self, saved: SavedRuin) {
        self.damage = unhex(&saved.standing);
        let standing = wire::unpack_damage(&self.plan, &self.damage);
        self.standing = joined(&self.plan, standing, saved.parted);
        for (data, parted, moves) in saved.loose {
            for lies in wire::unpack_loose(&self.plan, &unhex(&data)) {
                let cluster = joined(&self.plan, lies.pieces, parted.clone());
                let mut rubble = Rubble::new(&self.plan, cluster, [0.; 3], [0.; 3]);
                (rubble.at, rubble.turn) = (lies.at, lies.turn);
                rubble.moving = moves.into();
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

    fn add(&mut self, mut rubble: Rubble) {
        let boxes = rubble.lies().boxes(&self.plan);
        rubble.bounds = boxes.into_iter().fold(NOTHING, around);
        let id = self.next;
        self.next += 1;
        if let Some(tumble) = &mut self.tumble {
            tumble.put(&self.plan, id, &rubble);
        }
        self.loose.insert(id, rubble);
    }

    /// Something happens in a box: what lies still there and `gives` moves again.
    fn stir(&mut self, [lo, hi]: [V3; 2], gives: impl Fn(&Plan, &Rubble) -> bool) {
        for (&id, rubble) in &mut self.loose {
            let [from, to] = rubble.bounds;
            let near = (0..3).all(|k| from[k] < hi[k] && lo[k] < to[k]);
            if rubble.moving == 0 && near && gives(&self.plan, rubble) {
                rubble.moving = 1;
                rubble.spot = (rubble.at, rubble.turn, 0);
                if let Some(tumble) = &mut self.tumble {
                    tumble.put(&self.plan, id, rubble);
                }
                self.changed = true;
            }
        }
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
        self.stir(grown([at; 2], 0.4), |_, _| true);
        let far = |a: V3, b: V3| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        if let Some(place) = self.standing.piece_at(&self.plan, at, 0.06) {
            // With stones behind it a stone springs back out of its seat,
            // straight away from the face that was hit so that it does not jam.
            let behind: V3 = std::array::from_fn(|k| at[k] + 0.42 * way[k]);
            let backed = self.standing.piece_at(&self.plan, behind, 0.02).is_some()
                || self.lying_at(behind, 0.02).is_some();
            let way = match self.face(place, at, way) {
                Some(k) if backed => {
                    let mut back = way.map(|v| -0.1 * v);
                    back[k] = -0.9 * way[k].signum();
                    back[2] = 0.;
                    back
                }
                _ => way,
            };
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

    /// Which of x and y the closest side of a standing piece faces that
    /// something can hit on this way.
    fn face(&self, place: usize, at: V3, way: V3) -> Option<usize> {
        let boxes = self.standing.pieces[place].boxes(&self.plan, &Frame::level([0.; 3]));
        let far = |k: usize| {
            let side = |[lo, hi]: &[V3; 2]| (at[k] - if way[k] > 0. { lo[k] } else { hi[k] }).abs();
            boxes.iter().map(side).fold(f32::MAX, f32::min)
        };
        (0..2)
            .filter(|&k| way[k].abs() > 0.3)
            .min_by(|&a, &b| far(a).total_cmp(&far(b)))
    }

    /// The loose thing within `far` of a point of the room.
    fn lying_at(&self, at: V3, far: f32) -> Option<u32> {
        let mut loose = self.loose.iter();
        let hit = loose.find(|(_, r)| {
            let on = r.moved(&self.plan).find(at);
            r.cluster.piece_at(&self.plan, on, far).is_some()
        });
        hit.map(|(&id, _)| id)
    }

    /// Break a loose thing at a point of the room, and push its parts.
    fn crack(&mut self, id: u32, point: V3, work: f32, key: u32, push: V3) {
        let Some(mut rubble) = self.loose.remove(&id) else {
            return;
        };
        let (plan, on) = (&self.plan, rubble.moved(&self.plan).find(point));
        let origin = center(plan, &rubble.cluster.pieces);
        if let Some(place) = rubble.cluster.piece_at(plan, on, 0.5) {
            let blow = Blow { at: on, work };
            rubble.cluster.strike(plan, place, blow, key);
        }
        self.scatter(id, rubble, origin, push);
    }

    /// Let go of what hangs together no longer. All of it lay around `origin`.
    fn scatter(&mut self, id: u32, mut rubble: Rubble, origin: V3, push: V3) {
        let plan = &self.plan;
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
                    spot: (rubble.at, rubble.turn, 0),
                    jolt: 0.,
                    bounds: rubble.bounds,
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
            match self.load.part(&self.plan, &mut self.standing) {
                Some(0) => self.unsure = false,
                Some(_) => self.shed(|_, _| [0.; 3]),
                None => {}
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
        self.sag();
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
        let mut stirs = Vec::new();
        for (&id, rubble) in self.loose.iter_mut().filter(|(_, r)| r.moving > 0) {
            let body = &tumble.world.bodies[tumble.bodies[&id]];
            let at: V3 = body.translation().into();
            let turn = body.rotation().to_array();
            let same = |other: [f32; 4]| turn.iter().zip(other).map(|(a, b)| a * b).sum::<f32>();
            let left = |from: V3, turned| {
                let far = (0..3).map(|k| (at[k] - from[k]).powi(2)).sum::<f32>();
                far > NUDGE * NUDGE || same(turned).abs() < NUDGED
            };
            rubble.moving += 1;
            let speed: V3 = body.linvel().into();
            let fast = speed.iter().map(|v| v * v).sum::<f32>().sqrt();
            let boxes = body.colliders().iter().map(|&c| {
                let aabb = tumble.world.colliders[c].compute_aabb();
                [aabb.mins.into(), aabb.maxs.into()]
            });
            rubble.bounds = boxes.fold(NOTHING, around);
            let leaves = left(rubble.spot.0, rubble.spot.1);
            if leaves {
                rubble.spot = (at, turn, rubble.moving);
            }
            if leaves || fast > 2. * KNOCK {
                // It carries nothing any more, or hits what is in its way.
                let reach = grown(rubble.bounds, 0.03 + 2. * fast * DT);
                stirs.push((reach, leaves.then_some(at[2]), fast * body.mass() / KNOCK));
            }
            // What it lost at once, apart from what gravity gave it.
            let mut lost = 0.;
            for k in 0..3 {
                let fall = if k == 2 { -9.81 * DT } else { 0. };
                lost += (speed[k] - rubble.speed[k] - fall).powi(2);
            }
            let work = BREAKS * 0.5 * body.mass() * lost;
            rubble.jolt = rubble.jolt.max(lost.sqrt());
            rubble.at = at;
            rubble.speed = speed;
            rubble.spin = body.angvel().into();
            // The turn whose numbers are close to the last ones.
            let sign = same(rubble.turn).signum();
            rubble.turn = turn.map(|v| sign * v);
            if work > 2. {
                broken.push((id, work));
            } else if rubble.at[2] < -8. {
                broken.push((id, f32::INFINITY));
            }
        }
        for (reach, above, heavy) in stirs {
            self.stir(reach, |plan, r| {
                above.is_some_and(|z| r.at[2] > z) || r.cluster.mass(plan) < heavy
            });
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
                let on = self.loose[&id].moved(&self.plan).find(point);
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
            .filter(|(&id, r)| {
                let sleeps = |t: &Tumble| t.world.bodies[t.bodies[&id]].is_sleeping();
                r.moving > RESTLESS
                    || r.moving > r.spot.2 + TREMBLES
                    || r.moving > 0 && self.tumble.as_ref().is_some_and(sleeps)
            })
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

    /// What came down in one part has to carry itself where it lies now, and
    /// more than its weight if it fell hard. The one that was stopped hardest
    /// has its turn.
    fn sag(&mut self) {
        let moves = |r: &Rubble| r.moving > 0 && r.cluster.pieces.len() >= MANY;
        let due = self.loose.iter_mut().filter(|(_, r)| moves(r));
        let due = due.max_by(|a, b| a.1.jolt.total_cmp(&b.1.jolt));
        let (Some((&id, rubble)), Some(tumble)) = (due, &self.tumble) else {
            return;
        };
        let hard = (std::mem::take(&mut rubble.jolt) / DT / 9.81).clamp(1., HARD);
        let moved = rubble.moved(&self.plan);
        let on = tumble.lies_on(id).into_iter();
        let on: Vec<_> = on.map(|(piece, at)| (piece, moved.find(at))).collect();
        let upright = Frame {
            at: [0.; 3],
            turn: rubble.turn,
        };
        let pull = upright.find([0., 0., -9.81 * hard]);
        if !on.is_empty() && rubble.cluster.lie(&self.plan, &on, pull) {
            let rubble = self.loose.remove(&id).expect("it is loose");
            let origin = center(&self.plan, &rubble.cluster.pieces);
            self.scatter(id, rubble, origin, [0.; 3]);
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
            let gone = self.loose.remove(id).expect("it lies there");
            if let Some(tumble) = &mut self.tumble {
                tumble.remove(*id);
            }
            self.stir(grown(gone.bounds, 0.03), |_, r| r.at[2] > gone.at[2]);
            self.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Heightfield;
    use distributed_game_world::masonry::{cottage::cottage, wall::wall};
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
        assert_eq!(lies(&again), lies(&ruin), "and nothing stirred");
    }

    #[test]
    fn a_cottage_comes_down_when_its_walls_do() {
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, _| 0.1);
        let floor = Colliders::new().with_terrain(ground, 1);
        for out in [
            // All but the back wall, and the foot of every wall.
            (|[_, y, z]| y < 3.9 && z > 0.2 && z < 2.55) as fn(V3) -> bool,
            |[_, _, z]| z > 0.2 && z < 1.4,
        ] {
            let mut ruin = Ruin::new(&cottage(3, Frame::level([-3., -2., 0.])));
            let plan = ruin.plan.clone();
            let stays = |p: &Piece| !out(plan.frames[0].find(p.center(&plan)));
            let pieces = ruin.standing.pieces.iter().copied().filter(stays);
            ruin.standing = joined(&plan, pieces.collect(), Vec::new());
            ruin.shed(|_, _| [0.; 3]);
            let mut times = Vec::new();
            while ruin.restless() {
                let start = Instant::now();
                ruin.advance(&floor);
                times.push(start.elapsed().as_secs_f64() * 1e3);
                assert!(times.len() < 900, "it comes to rest");
            }
            let most = ruin.loose.values().map(|r| r.cluster.pieces.len()).max();
            // How far the roof fell.
            let (mut sum, mut count) = (0., 0.);
            for rubble in ruin.loose.values() {
                let n = rubble.cluster.pieces.len() as f32;
                let was = center(&plan, &rubble.cluster.pieces)[2];
                if was > 2.7 {
                    sum += n * (was - rubble.at[2]);
                    count += n;
                }
            }
            println!(
                "{} loose, the largest {most:?}, {} stand, the roof fell {:.2} m, {} ticks, mean {:.2} ms, worst {:.2} ms",
                ruin.loose.len(),
                ruin.standing.pieces.len(),
                sum / count,
                times.len(),
                times.iter().sum::<f64>() / times.len() as f64,
                times.iter().copied().fold(0., f64::max),
            );
            assert!(sum / count > 0.8);
        }
    }

    #[test]
    fn a_pile_under_a_roof_comes_to_rest() {
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, _| 0.1);
        let floor = Colliders::new().with_terrain(ground, 1);
        let mut ruin = Ruin::new(&cottage(3, Frame::level([-3., -2., 0.])));
        // Someone shoots the front wall to pieces.
        for shot in 0..90 {
            let [x, z] = [0.618, 0.7549].map(|v| (shot as f32 * v).fract());
            let at = |y| [-2.8 + 6. * x, y, 0.4 + 1.6 * z];
            let hit = (0..60).map(|i| at(-2.4 + 0.05 * i as f32)).find(|&p| {
                ruin.standing.piece_at(&ruin.plan, p, 0.06).is_some()
                    || ruin.lying_at(p, 0.02).is_some()
            });
            if let Some(at) = hit {
                ruin.hit(at, [0., 1., 0.], LASER);
            }
            for _ in 0..12 {
                ruin.advance(&floor);
            }
        }
        let mut times = Vec::new();
        while ruin.restless() {
            let start = Instant::now();
            ruin.advance(&floor);
            times.push(start.elapsed().as_secs_f64() * 1e3);
            if times.len() % 150 == 0 {
                let moving = ruin.loose.values().filter(|r| r.moving > 0).count();
                println!(
                    "{} ticks, {moving} of {} move",
                    times.len(),
                    ruin.loose.len()
                );
            }
            assert!(times.len() < 1500, "it never rests");
        }
        println!(
            "{} loose, still after {} ticks, mean {:.2} ms",
            ruin.loose.len(),
            times.len(),
            times.iter().sum::<f64>() / times.len().max(1) as f64
        );
    }
}
