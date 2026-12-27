//! The building of a room: what stands of it, what fell, and how
//! its pieces tumble. Pieces, joints and weight are `distributed_game_world::masonry`.
//! Rapier moves the loose ones, only while any of them moves.
use super::*;
use distributed_game::FieldType;
use distributed_game_world::masonry::{
    center, cross, turned, wire, Blow, Breaks, Cluster, Firm, Frame, Load, Loose, Material, Piece,
    Plan, V3,
};
use game_sim::{
    arena::snap,
    mobpit::{
        ruin::{Landing, PiecesReport},
        LAYER_SOFT,
    },
};
use rapier3d::parry::{query, shape::Capsule};
use rapier3d::prelude::{
    Array2, ColliderBuilder, ColliderHandle, PhysicsWorld, Pose, RigidBody, RigidBodyBuilder,
    RigidBodyHandle, RigidBodyType, Rotation, Vector,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Above players, who count up from 1000, and what they ride and hold.
pub(super) const LOOSE_ENTITY_BASE: u32 = 0x40000;
/// Wire types of a loose stone's place and turn.
pub const LOOSE_POS: FieldType = FieldType::quant_centered(32.0, 16);
pub const LOOSE_TURN: FieldType = FieldType::quant_centered(1.01, 13);

/// A plain blow and a laser shot, as work that breaks (J) and as push
/// on what it breaks out (N s).
const SWING: [f32; 2] = [38., 300.];
const LASER: [f32; 2] = [60., 420.];
/// The same for a charge, one metre away: its work is on a square metre.
const CHARGE: [f32; 2] = [90., 500.];
/// How far a charge throws what lies loose (m).
const THROWS: f32 = 3.;
/// How hard a player leans on a loose stone in the way (N s), the heaviest
/// that gives (kg), and the fastest that a light one goes, which hurts nobody
/// (m/s).
const SHOVE: f32 = 90.;
const HEAVY: f32 = 250.;
const ROLLS: f32 = 0.9 * HARMLESS;

/// Work with which they lean on a torn sheet or a cracked pane (J).
const LEAN: f32 = 6.;

/// Steps of the physics in a tick, and their length (s).
const STEPS: usize = 2;
const DT: f32 = 1. / 60.;
/// How many goes the search for the balance has in a tick while fewer things than
/// that move.
const GOES: usize = 3;
const FEW: usize = 100;
/// How many shapes a room at rest makes in a tick, for what may fall later.
const SHAPES: usize = 60;
/// The fastest that a blow sends a stone (m/s).
const FASTEST: f32 = 4.5;
/// How fast what gives way moves sideways while it turns (m).
const BULGES: f32 = 2.;
/// How fast plaster comes off its wall (m/s).
const SWELLS: f32 = 0.6;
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
/// How far it trembles at most (m), and by 2 degrees: what the cosine of half of
/// that lacks.
const NUDGE: f32 = 0.02;
const TILT: f32 = 0.000_15;
/// How fast it stops to turn, for each unit of its spin (1/s): in the air, and
/// where it rolls through grass and rubble.
const FLYING: f32 = 0.5;
const ROLLING: f32 = 3.;
/// What lies still gives way to a hit that would send it off this fast (m/s).
const KNOCK: f32 = 0.5;
/// A body that something falls on: its mass (kg), the slowest that hurts it
/// (m/s), the push that costs it a hit point (N s), and how much of its speed
/// what hit it keeps on the way back.
const BODY: f32 = 80.;
const HARMLESS: f32 = 2.;
const HURTS: f32 = 5.;
const SPRINGS: f32 = 0.2;
/// The most things that move at once in a room, and that lie there. The lightest
/// crumble beyond that.
const MOST_MOVING: usize = 150;
const MOST_LYING: usize = 250;

/// Who can be hit by what falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    Player(PlayerId),
    Mob(usize),
}

/// Somebody in the way of what falls, upright.
pub(super) struct Body {
    pub who: Who,
    pub feet: V3,
    pub radius: f32,
    pub height: f32,
}

impl Body {
    fn bounds(&self) -> [V3; 2] {
        let ([x, y, z], r) = (self.feet, self.radius);
        [[x - r, y - r, z], [x + r, y + r, z + self.height]]
    }
}

/// Something came down on somebody.
#[derive(Debug)]
pub(super) struct Fall {
    pub on: Who,
    /// From which side. Nothing where it came from above, so that whoever
    /// faces up to it with a raised guard has it in front of them.
    pub from: [f32; 2],
    pub damage: i32,
    /// Who brought it down.
    pub by: Killer,
}

/// Pieces that came out of the wall together.
struct Rubble {
    cluster: Cluster,
    /// Its centre of mass, as it was built and where that is now.
    center: V3,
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
    /// Who brought it down, and whom it has hit since. It hits nobody twice.
    by: Killer,
    hit: Vec<Who>,
}

impl Rubble {
    fn new(plan: &Plan, cluster: Cluster, speed: V3, spin: V3) -> Self {
        let (at, turn) = (center(plan, &cluster.pieces), [0., 0., 0., 1.]);
        Self {
            center: at,
            at,
            turn,
            cluster,
            speed,
            spin,
            moving: 1,
            spot: (at, turn, 0),
            jolt: 0.,
            bounds: [[0.; 3]; 2],
            by: Killer::Nobody,
            hit: Vec::new(),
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
    fn moved(&self) -> Frame {
        let off = turned(self.turn, self.center);
        Frame {
            at: std::array::from_fn(|k| self.at[k] - off[k]),
            turn: self.turn,
        }
    }

    /// Where it is on the wire, so that everybody collides with the same.
    fn rest(&mut self) {
        self.moving = 0;
        self.at = self.at.map(|v| snap(LOOSE_POS, v));
        self.turn = self.turn.map(|v| snap(LOOSE_TURN, v));
        (self.speed, self.spin) = ([0.; 3], [0.; 3]);
        self.hit.clear();
    }
}

/// The physics of the loose pieces among those that stand.
struct Tumble {
    world: PhysicsWorld,
    ground: Option<ColliderHandle>,
    /// What firm things are to the physics, where they were built. Finding that
    /// out takes far longer than using it again.
    shapes: BTreeMap<Firm, Vec<ColliderBuilder>>,
    standing: Shapes,
    /// Whether all that stands is there.
    ready: bool,
    /// Each lies in the frame that its pieces were built in.
    bodies: BTreeMap<u32, (RigidBodyHandle, Shapes)>,
}

type Shapes = BTreeMap<Firm, Vec<ColliderHandle>>;

fn vector(v: V3) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

/// Half of the size of a box with [`SLACK`] around it. A pane or a shingle is
/// thinner than that, and something is left of it all the same.
fn half([lo, hi]: &[V3; 2]) -> V3 {
    std::array::from_fn(|k| {
        let half = 0.5 * (hi[k] - lo[k]);
        (half - SLACK).max(0.2 * half)
    })
}

fn volume(ends: &[V3; 2]) -> f32 {
    8. * half(ends).iter().product::<f32>()
}

/// A box on a frame, a little smaller than it is.
fn block(frame: &Frame, ends: [V3; 2]) -> ColliderBuilder {
    let [lo, hi] = ends;
    let at = frame.place(std::array::from_fn(|k| 0.5 * (hi[k] + lo[k])));
    let [a, b, c] = half(&ends);
    let [x, y, z, w] = frame.turn;
    let turn = Rotation::from_xyzw(x, y, z, w).normalize();
    ColliderBuilder::cuboid(a, b, c)
        .position(Pose::from_parts(vector(at), turn))
        .friction(0.7)
        .restitution(0.05)
}

/// What something firm is to the physics.
fn shapes(plan: &Plan, firm: &Firm) -> Vec<ColliderBuilder> {
    let piece = match firm {
        Firm::Piece(piece) => piece,
        Firm::Block {
            frame,
            material,
            ends,
        } => {
            let ends = ends.map(|p| p.map(|v| f32::from(v) * 1e-3));
            let whole: f32 = (0..3).map(|k| ends[1][k] - ends[0][k]).product();
            let density = material.traits().density * whole / volume(&ends);
            let block = block(&plan.frames[usize::from(*frame)], ends);
            return vec![block.density(density)];
        }
    };
    let frame = plan.frame(piece);
    if let Some(corners) = piece.hull(plan) {
        let middle = vector(piece.center(plan));
        let place = |&p: &V3| vector(frame.place(p)) - middle;
        let corners: Vec<_> = corners.iter().map(place).collect();
        if let Some(hull) = ColliderBuilder::convex_hull(&corners) {
            let hull = hull.translation(middle).mass(piece.mass(plan));
            return vec![hull.friction(0.7).restitution(0.05)];
        }
    }
    let boxes = piece.blocks(plan);
    let density = piece.mass(plan) / boxes.iter().map(volume).sum::<f32>();
    let block = |b: [V3; 2]| block(frame, b).density(density);
    boxes.into_iter().map(block).collect()
}

/// How much air slows something, for each unit of its speed (1/s). A tuft of
/// wool sinks at 1 m/s, and what is not so light hardly notices.
fn drag(plan: &Plan, cluster: &Cluster) -> f32 {
    let areas = cluster.pieces.iter().map(|p| {
        let mut size = p.seat(plan).size.map(|v| f32::from(v) * 1e-3);
        size.sort_by(f32::total_cmp);
        let left = p.cells.count() as f32 / p.seat(plan).volume() as f32;
        size[1] * size[2] * left
    });
    0.05 + 55. * (areas.sum::<f32>() / cluster.mass(plan)).powi(2)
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
        let mut new = Self {
            world,
            ground: None,
            shapes: BTreeMap::new(),
            standing: BTreeMap::new(),
            ready: false,
            bodies: BTreeMap::new(),
        };
        new.lay(floor);
        new
    }

    /// Put the ground of the room in, instead of what was there.
    fn lay(&mut self, floor: &Colliders) {
        if let Some(old) = self.ground.take() {
            self.world.remove_collider(old);
        }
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
            let ground = ColliderBuilder::heightfield(heights, Vector::new(w, 1., d))
                .position(Pose::from_parts(middle, upright))
                .friction(0.9);
            self.ground = Some(self.world.insert_collider(ground, None));
        }
    }

    /// Take out of `had` what is not among some pieces and put in what is new, but
    /// not more than `most` of it at once. Tell whether that was all.
    fn fit<'a>(
        &mut self,
        plan: &Plan,
        pieces: impl IntoIterator<Item = &'a Piece>,
        body: Option<RigidBodyHandle>,
        had: &mut Shapes,
        most: usize,
    ) -> bool {
        let now: BTreeSet<_> = Firm::of(plan, pieces).into_iter().collect();
        had.retain(|firm, handles| {
            let stays = now.contains(firm);
            if !stays {
                for &handle in &*handles {
                    self.world.remove_collider(handle);
                }
            }
            stays
        });
        let new: Vec<_> = now.into_iter().filter(|f| !had.contains_key(f)).collect();
        for &firm in new.iter().take(most) {
            let made = self.shapes.entry(firm);
            let made = made.or_insert_with(|| shapes(plan, &firm));
            let put = |b: &ColliderBuilder| self.world.insert_collider(b.clone(), body);
            had.insert(firm, made.iter().map(put).collect());
        }
        new.len() <= most
    }

    /// Put in what stands. Wool holds nothing up.
    fn stand(&mut self, plan: &Plan, pieces: &[Piece], most: usize) {
        let holds = |p: &&Piece| p.seat(plan).material != Material::Glasswool;
        let mut standing = std::mem::take(&mut self.standing);
        let firm = pieces.iter().filter(holds);
        self.ready = self.fit(plan, firm, None, &mut standing, most);
        self.standing = standing;
        // Nothing has the others any more.
        let used = |b: &ColliderBuilder| Arc::strong_count(&b.shape.0) > 1;
        self.shapes.retain(|_, made| made.iter().any(used));
    }

    /// What lies still is firm ground for all that moves.
    fn put(&mut self, plan: &Plan, id: u32, rubble: &Rubble) {
        let kind = if rubble.moving > 0 {
            RigidBodyType::Dynamic
        } else {
            RigidBodyType::Fixed
        };
        let Frame { at, turn } = rubble.moved();
        let [x, y, z, w] = turn;
        let turn = Rotation::from_xyzw(x, y, z, w).normalize();
        // One that is there keeps what it lies on.
        let (handle, mut had) = self.bodies.remove(&id).unwrap_or_else(|| {
            let body = RigidBodyBuilder::new(kind);
            (self.world.insert_body(body), Shapes::new())
        });
        self.fit(
            plan,
            &rubble.cluster.pieces,
            Some(handle),
            &mut had,
            usize::MAX,
        );
        let body = &mut self.world.bodies[handle];
        body.set_body_type(kind, true);
        body.set_position(Pose::from_parts(vector(at), turn), true);
        body.set_linvel(vector(rubble.speed), true);
        body.set_angvel(vector(rubble.spin), true);
        body.set_linear_damping(drag(plan, &rubble.cluster));
        body.set_angular_damping(FLYING);
        self.bodies.insert(id, (handle, had));
    }

    fn remove(&mut self, id: u32) {
        if let Some((body, _)) = self.bodies.remove(&id) {
            self.world.remove_body_with_colliders(body, true);
        }
    }

    fn body(&self, id: u32) -> &RigidBody {
        &self.world.bodies[self.bodies[&id].0]
    }

    /// Where a body lies on something.
    fn lies_on(&self, id: u32) -> Vec<V3> {
        let mut on = Vec::new();
        for &own in self.body(id).colliders() {
            for pair in self.world.contact_pairs_with(own) {
                let collider = &self.world.colliders[own];
                let first = pair.collider1 == own;
                let points = pair.manifolds().iter().flat_map(|m| &m.points);
                on.extend(points.filter(|p| p.data.impulse > 0.).map(|p| {
                    let at = if first { p.local_p1 } else { p.local_p2 };
                    V3::from(collider.position() * at)
                }));
            }
        }
        on
    }

    /// A body meets somebody and glances off. From which side it came, and how
    /// hard it pushed (N s).
    fn meet(&mut self, id: u32, who: &Body) -> Option<([f32; 2], f32)> {
        let body = self.body(id);
        let ([x, y, z], r) = (who.feet, who.radius);
        let top = z + (who.height - r).max(r);
        let person = Capsule::new(Vector::new(x, y, z + r), Vector::new(x, y, top), r);
        let touch = |&own: &ColliderHandle| {
            let block = &self.world.colliders[own];
            let [at, still] = [block.position(), &Pose::IDENTITY];
            query::contact(still, &person, at, block.shape(), 0.).ok()?
        };
        let touches = body.colliders().iter().filter_map(touch);
        // It weighs less where it can turn away.
        let (n, at, speed, mass) = touches
            .map(|c| {
                let (n, at) = (c.normal1, c.point2);
                let mass = body.mass_properties();
                let arm = (at - body.center_of_mass()).cross(n);
                let gives = body.mass().recip()
                    + arm.dot(mass.effective_world_inv_inertia * arm)
                    + BODY.recip();
                (n, at, -body.velocity_at_point(at).dot(n), gives.recip())
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))?;
        if speed < HARMLESS {
            return None;
        }
        let push = mass * speed;
        let back = n * (push * (1. + SPRINGS));
        self.world.bodies[self.bodies[&id].0].apply_impulse_at_point(back, at, true);
        let from = if n.z.abs() > 0.7 { [0.; 2] } else { [n.x, n.y] };
        Some((from, push))
    }

    /// Where something pressed hardest on a body.
    fn pressed(&self, id: u32) -> Option<V3> {
        let body = &self.world.bodies[self.bodies.get(&id)?.0];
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

/// The building of a room and all that came out of it.
pub(super) struct Ruin {
    plan: Plan,
    standing: Cluster,
    load: Load,
    /// Whether its joints know what they carry.
    settled: bool,
    loose: BTreeMap<u32, Rubble>,
    next: u32,
    /// Steps that things have moved for since the last one came off what stands.
    calm: u32,
    tumble: Option<Tumble>,
    /// Told to viewers: [`wire::pack_damage`].
    pub damage: Vec<u8>,
    /// What the stones block has changed.
    changed: bool,
    /// Who struck it last. What comes down of it is their doing.
    by: Killer,
}

/// A ruin at rest or not, for a room that sleeps.
#[derive(Debug, Serialize, Deserialize, Default)]
pub(super) struct SavedRuin {
    standing: String,
    parted: BTreeSet<[u16; 2]>,
    /// Where it may still give way.
    shaken: Vec<V3>,
    /// The loose pieces, as [`wire::pack_loose`], the gaps in each, and
    /// whether it moves.
    loose: Vec<(String, BTreeSet<[u16; 2]>, bool)>,
    /// Only for the pieces marked moving, in the same order. A room can
    /// sleep just as the ground under a pile gives way. Keep the old loose
    /// records readable and leave settled snapshots the same size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    motion: Vec<SavedMotion>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SavedMotion {
    speed: V3,
    spin: V3,
    steps: u32,
    spot: (V3, [f32; 4], u32),
    jolt: f32,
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

/// Which of x and y the closest side of some boxes faces that something can
/// hit on this way.
fn face(boxes: &[[V3; 2]], at: V3, way: V3) -> Option<usize> {
    let far = |k: usize| {
        let side = |[lo, hi]: &[V3; 2]| (at[k] - if way[k] > 0. { lo[k] } else { hi[k] }).abs();
        boxes.iter().map(side).fold(f32::MAX, f32::min)
    };
    (0..2)
        .filter(|&k| way[k].abs() > 0.3)
        .min_by(|&a, &b| far(a).total_cmp(&far(b)))
}

impl Ruin {
    pub fn new(plan: &Plan) -> Self {
        Self {
            standing: plan.built(),
            plan: plan.clone(),
            load: Load::default(),
            settled: false,
            loose: BTreeMap::new(),
            next: 0,
            calm: 0,
            tumble: None,
            damage: Vec::new(),
            changed: false,
            by: Killer::Nobody,
        }
    }

    pub fn save(&self) -> SavedRuin {
        SavedRuin {
            standing: hex(&self.damage),
            parted: self.standing.gaps(),
            shaken: self.standing.shaken.clone(),
            motion: self
                .loose
                .values()
                .filter(|r| r.moving > 0)
                .map(|r| SavedMotion {
                    speed: r.speed,
                    spin: r.spin,
                    steps: r.moving,
                    spot: r.spot,
                    jolt: r.jolt,
                })
                .collect(),
            loose: self
                .loose
                .values()
                .map(|r| {
                    let mut data = Vec::new();
                    wire::pack_loose(&self.plan, &r.lies(), &mut data);
                    (hex(&data), r.cluster.gaps(), r.moving > 0)
                })
                .collect(),
        }
    }

    pub fn restore(&mut self, saved: SavedRuin) {
        let mut motion = saved.motion.into_iter();
        self.damage = unhex(&saved.standing);
        let standing = wire::unpack_damage(&self.plan, &self.damage);
        self.standing = Cluster::of(&self.plan, standing, saved.parted);
        self.standing.shaken = saved.shaken;
        for (data, parted, moves) in saved.loose {
            let flight = if moves { motion.next() } else { None };
            for lies in wire::unpack_loose(&self.plan, &unhex(&data)) {
                let cluster = Cluster::of(&self.plan, lies.pieces, parted.clone());
                let mut rubble = Rubble::new(&self.plan, cluster, [0.; 3], [0.; 3]);
                (rubble.at, rubble.turn) = (lies.at, lies.turn);
                if let Some(m) = &flight {
                    rubble.speed = m.speed;
                    rubble.spin = m.spin;
                    rubble.moving = m.steps;
                    rubble.spot = m.spot;
                    rubble.jolt = m.jolt;
                } else {
                    // Legacy snapshots know only the pose. Measure further
                    // movement from there.
                    rubble.moving = moves.into();
                    rubble.spot = (lies.at, lies.turn, 0);
                }
                self.add(rubble);
            }
        }
        self.changed = true;
    }

    /// Whether weight or a stone still moves.
    pub fn restless(&self) -> bool {
        !self.standing.shaken.is_empty() || self.loose.values().any(|r| r.moving > 0)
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
        std::mem::take(&mut self.changed).then(|| self.report())
    }

    pub fn report(&self) -> PiecesReport {
        let mut loose = Vec::new();
        for rubble in self.loose.values().filter(|r| r.moving == 0) {
            wire::pack_loose(&self.plan, &rubble.lies(), &mut loose);
        }
        PiecesReport {
            damage: self.damage.clone(),
            loose,
            ..PiecesReport::default()
        }
    }

    fn add(&mut self, rubble: Rubble) {
        self.next += 1;
        self.place(self.next - 1, rubble);
    }

    fn place(&mut self, id: u32, mut rubble: Rubble) {
        let boxes = rubble.lies().boxes(&self.plan);
        rubble.bounds = boxes.into_iter().fold(NOTHING, around);
        if let Some(tumble) = &mut self.tumble {
            tumble.put(&self.plan, id, &rubble);
        }
        self.loose.insert(id, rubble);
    }

    /// Something happens in a box: what lies still there and `gives` moves again.
    fn stir(&mut self, [lo, hi]: [V3; 2], gives: impl Fn(&Plan, &mut Rubble) -> bool) {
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

    /// The way that plaster comes off what stands behind it, if it is some.
    fn off_the_wall(&self, cluster: &Cluster) -> V3 {
        let piece = &cluster.pieces[0];
        let seat = piece.seat(&self.plan);
        if seat.breaks() != Breaks::Flakes {
            return [0.; 3];
        }
        let thin = (0..3).min_by_key(|&k| seat.size[k]);
        let across = std::array::from_fn(|k| f32::from(Some(k) == thin));
        let way = turned(self.plan.frame(piece).turn, across);
        let at = piece.center(&self.plan);
        let backed = |way: &V3| {
            let behind = std::array::from_fn(|k| at[k] - 0.03 * way[k]);
            self.standing.piece_at(&self.plan, behind, 0.02).is_some()
        };
        let ways = [way, way.map(|v| -v)];
        ways.into_iter().find(backed).unwrap_or_default()
    }

    /// Whatever hangs on nothing now comes out of the wall.
    fn shed(&mut self, speed: impl Fn(&Plan, &Cluster) -> V3) {
        let fell = self.standing.shed(true).into_iter();
        for cluster in fell.flat_map(|c| c.flake(&self.plan)).collect::<Vec<_>>() {
            self.calm = 0;
            let mut speed = speed(&self.plan, &cluster);
            // A chunk of the wall topples. A single stone tumbles, and not
            // straight down: the wall bulges before it gives way.
            let wild = if cluster.pieces.len() > 3 { 0.1 } else { 0.5 };
            let spin = std::array::from_fn(|_| (self.roll() - 0.5) * wild);
            for v in &mut speed[..2] {
                *v += (self.roll() - 0.5) * wild * BULGES;
            }
            // Plaster comes off its wall whatever hit it, or it would stand on edge
            // in its hole.
            let off = self.off_the_wall(&cluster);
            let lacks = (SWELLS - (0..3).map(|k| speed[k] * off[k]).sum::<f32>()).max(0.);
            speed = std::array::from_fn(|k| speed[k] + lacks * off[k]);
            self.add(Rubble {
                by: self.by.clone(),
                ..Rubble::new(&self.plan, cluster, speed, spin)
            });
        }
        let damage = wire::pack_damage(&self.plan, &self.standing.pieces);
        if damage != self.damage {
            (self.damage, self.changed) = (damage, true);
            if let Some(tumble) = &mut self.tumble {
                tumble.stand(&self.plan, &self.standing.pieces, usize::MAX);
            }
        }
    }

    /// A strike lands on something solid. `force` is its damage to a body next
    /// to that of a plain blow.
    pub fn blow(&mut self, by: Killer, Landing { hit, way }: Landing, force: f32) {
        self.by = by;
        self.hit(hit.point, way, SWING.map(|v| v * force));
    }

    #[cfg(test)]
    fn swing(&mut self, by: Killer, solids: &Colliders, strike: Strike, force: f32) {
        if let Some(landing) = game_sim::mobpit::ruin::lands(solids, strike) {
            self.blow(by, landing, force);
        }
    }

    /// A bumper transfers its momentum to a stone or timber.
    pub fn ram(&mut self, by: Killer, at: V3, way: [f32; 2], strength: f32) {
        self.by = by;
        self.hit(at, [way[0], way[1], 0.12], SWING.map(|v| v * strength));
    }

    /// Loose stones in an area that was dug lose support even if they had gone to
    /// sleep.
    pub(super) fn undermine(&mut self, before: &Colliders, after: &Colliders, by: Killer) {
        if let Some(tumble) = &mut self.tumble {
            tumble.lay(after);
        }
        if self.loose.is_empty() {
            return;
        }
        let (Some(old), Some(new)) = (before.terrain(), after.terrain()) else {
            return;
        };
        let (width, _) = old.size();
        let cell = old.cell();
        // One lowered vertex changes the triangles in the four incident
        // quads. Wake only the stones over them, leaving nearby piles and
        // their kill attribution alone.
        let mut bounds = NOTHING;
        let mut dropped = Vec::new();
        for (i, (&a, &b)) in old.samples().iter().zip(new.samples()).enumerate() {
            if b >= a {
                continue;
            }
            let x = old.min()[0] + (i % width) as f32 * cell;
            let y = old.min()[1] + (i / width) as f32 * cell;
            let patch = grown([[x, y, b], [x, y, a]], cell);
            bounds = around(bounds, patch);
            dropped.push(patch);
        }
        self.stir(bounds, |_, stone| {
            let [lo, hi] = stone.bounds;
            if !dropped
                .iter()
                .any(|[a, b]| (0..3).all(|k| lo[k] < b[k] && a[k] < hi[k]))
            {
                return false;
            }
            stone.by = by.clone();
            true
        });
    }

    /// A laser shot ends at a point of the room.
    pub fn shot(&mut self, by: Killer, from: V3, to: V3) {
        let way: V3 = std::array::from_fn(|k| to[k] - from[k]);
        let far = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        if far > 1e-3 {
            self.by = by;
            self.hit(to, way.map(|v| v / far), LASER);
        }
    }

    /// A charge goes off at a point of the room.
    pub(super) fn blast(&mut self, by: Killer, at: V3) {
        self.by = by;
        let key = (self.roll() * 1e9) as u32;
        let [work, push] = CHARGE;
        // Away from it, and up.
        let thrown = |p: V3| -> V3 {
            let off = [p[0] - at[0], p[1] - at[1], (p[2] - at[2]).max(0.) + 0.3];
            let far = off.iter().map(|v| v * v).sum::<f32>().sqrt().max(0.3);
            off.map(|v| push * v / far.powi(3))
        };
        let [lo, hi] = grown([at; 2], THROWS);
        let near = |r: &Rubble| (0..3).all(|k| (lo[k]..hi[k]).contains(&r.at[k]));
        let lying = self.loose.iter().filter(|(_, r)| near(r));
        for id in lying.map(|(&id, _)| id).collect::<Vec<_>>() {
            let mut rubble = self.loose.remove(&id).expect("it is loose");
            let blow = Blow {
                at: rubble.moved().find(at),
                work,
            };
            rubble.by = self.by.clone();
            rubble.cluster.blast(&self.plan, blow, key);
            let push = thrown(rubble.at);
            self.scatter(id, rubble, push);
        }
        self.standing.blast(&self.plan, Blow { at, work }, key);
        self.shed(|plan, cluster| {
            let mass = cluster.mass(plan);
            thrown(center(plan, &cluster.pieces)).map(|v| (v / mass).clamp(-FASTEST, FASTEST))
        });
    }

    /// A player walks against something. A loose stone gives, if it is not too
    /// heavy, so that rubble does not close a way that was hewn.
    pub fn shove(&mut self, solids: &Colliders, at: V3, face: f32) {
        let (s, c) = face.sin_cos();
        let way = [c, s, 0.];
        for up in [0.45, 0.65, 0.85, 1.05, 1.25, 1.45] {
            for side in [0., 0.25, -0.25] {
                let from = [at[0] - s * side, at[1] + c * side, at[2] + up];
                let ray = Ray::new(from, way, 0.6).mask(LAYER_PIECE | LAYER_SOFT);
                let Some(hit) = solids.raycast(&ray) else {
                    continue;
                };
                // What is thin gives way where it is broken.
                let place = self.standing.piece_at(&self.plan, hit.point, 0.06);
                if let Some(piece) = place.map(|i| self.standing.pieces[i]) {
                    let breaks = piece.seat(&self.plan).breaks();
                    let thin =
                        matches!(breaks, Breaks::Crumbles | Breaks::Flakes | Breaks::Shatters);
                    if thin && piece != self.plan.whole(piece.seat) {
                        self.hit(hit.point, way, [LEAN, 0.]);
                    }
                    continue;
                }
                // What a player runs into is a box around the stone.
                if let Some(id) = self.lying_at(hit.point, 0.15) {
                    let (stone, plan) = (&self.loose[&id], &self.plan);
                    let mass = stone.cluster.mass(plan);
                    // Not again while it goes.
                    let speed = stone.speed.iter().map(|v| v * v).sum::<f32>().sqrt();
                    if speed < 0.1 && mass < HEAVY {
                        let push = SHOVE.min(ROLLS * mass);
                        self.crack(id, hit.point, 0., 0, [c * push, s * push, 0.3 * push]);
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
        // What stops a blow is a box around what is left of a stone. Where
        // that is hollow the stone is further away.
        let (mut standing, mut lying) = (None, None);
        for far in [0.06, 0.3] {
            standing = self.standing.piece_at(&self.plan, at, far);
            lying = self.lying_at(at, far);
            if standing.is_some() || lying.is_some() {
                break;
            }
        }
        if standing.is_none() && lying.is_none() {
            // Further still where a long one is hollow. Then it is whose box
            // that is, or nobody could ever break it.
            let holds =
                |[lo, hi]: [V3; 2]| (0..3).all(|k| (lo[k] - 0.01..hi[k] + 0.01).contains(&at[k]));
            let still = Frame::level([0.; 3]);
            let mut pieces = self.standing.pieces.iter();
            standing = pieces.position(|p| p.boxes(&self.plan, &still).into_iter().any(holds));
            let mut loose = self.loose.iter();
            let boxed = |r: &Rubble| r.lies().boxes(&self.plan).into_iter().any(holds);
            lying = loose.find(|(_, r)| boxed(r)).map(|(&id, _)| id);
        }
        // With stones behind it a stone springs back out of its place, straight
        // away from the face that was hit so that it does not jam.
        let behind: V3 = std::array::from_fn(|k| at[k] + 0.42 * way[k]);
        let backed = self.standing.piece_at(&self.plan, behind, 0.02).is_some()
            || self.lying_at(behind, 0.02).is_some();
        let boxes = match (standing, lying) {
            (Some(place), _) => {
                self.standing.pieces[place].boxes(&self.plan, &Frame::level([0.; 3]))
            }
            (_, Some(id)) => self.loose[&id].lies().boxes(&self.plan),
            _ => return,
        };
        let way = match face(&boxes, at, way) {
            Some(k) if backed => {
                let mut back = way.map(|v| -0.1 * v);
                back[k] = -0.7 * way[k].signum();
                back[2] = 0.;
                back
            }
            _ => way,
        };
        // It comes back at whoever struck it, and does not hurt them.
        let fastest = if backed { ROLLS } else { FASTEST };
        if let Some(place) = standing {
            self.standing
                .strike(&self.plan, place, Blow { at, work }, key);
            self.shed(|plan, cluster| {
                let near = (1.4 - far(center(plan, &cluster.pieces), at) / 0.6).clamp(0., 1.);
                let fast = (push / cluster.mass(plan)).min(fastest);
                way.map(|v| v * fast * near)
            });
        } else if let Some(id) = lying {
            self.loose.entry(id).and_modify(|r| r.by = self.by.clone());
            let push = push.min(fastest * self.loose[&id].cluster.mass(&self.plan));
            self.crack(id, at, work, key, way.map(|v| v * push));
        }
    }

    /// The loose thing within `far` of a point of the room.
    fn lying_at(&self, at: V3, far: f32) -> Option<u32> {
        let mut loose = self.loose.iter();
        let hit = loose.find(|(_, r)| {
            let on = r.moved().find(at);
            r.cluster.piece_at(&self.plan, on, far).is_some()
        });
        hit.map(|(&id, _)| id)
    }

    /// Break a loose thing at a point of the room, and push its parts.
    fn crack(&mut self, id: u32, point: V3, work: f32, key: u32, push: V3) {
        let Some(mut rubble) = self.loose.remove(&id) else {
            return;
        };
        let (plan, on) = (&self.plan, rubble.moved().find(point));
        if let Some(place) = rubble.cluster.piece_at(plan, on, 0.5) {
            let blow = Blow { at: on, work };
            rubble.cluster.strike(plan, place, blow, key);
        }
        self.scatter(id, rubble, push);
    }

    /// Let go of what hangs together no longer. The heaviest part goes on as what
    /// it was.
    fn scatter(&mut self, id: u32, rubble: Rubble, push: V3) {
        let Rubble { mut cluster, .. } = rubble;
        let mut parts = cluster.shed(false);
        parts.push(cluster);
        parts.retain(|c| !c.pieces.is_empty());
        if let (true, Some(tumble)) = (parts.is_empty(), &mut self.tumble) {
            // All of it is gravel.
            tumble.remove(id);
        }
        parts.sort_by(|a, b| b.mass(&self.plan).total_cmp(&a.mass(&self.plan)));
        let mass: f32 = parts.iter().map(|c| c.mass(&self.plan)).sum();
        let pushed = push.map(|v| (v / mass).clamp(-FASTEST, FASTEST));
        for (i, cluster) in parts.into_iter().enumerate() {
            let c = center(&self.plan, &cluster.pieces);
            let arm = std::array::from_fn(|k| c[k] - rubble.center[k]);
            let arm = turned(rubble.turn, arm);
            let swing = cross(rubble.spin, arm);
            let on = |v: V3| std::array::from_fn(|k| v[k] + arm[k]);
            let (spot, turn, since) = rubble.spot;
            let part = Rubble {
                center: c,
                at: on(rubble.at),
                speed: std::array::from_fn(|k| rubble.speed[k] + swing[k] + pushed[k]),
                moving: if i == 0 { rubble.moving.max(1) } else { 1 },
                spot: (on(spot), turn, if i == 0 { since } else { 0 }),
                jolt: 0.,
                by: rubble.by.clone(),
                hit: rubble.hit.clone(),
                cluster,
                ..rubble
            };
            if i == 0 {
                self.place(id, part);
            } else {
                self.add(part);
            }
        }
        self.changed = true;
    }

    /// One tick: weight finds its way, and loose stones move. Those that come
    /// down on somebody are what it returns.
    pub fn advance(&mut self, floor: &Colliders, bodies: &[Body]) -> Vec<Fall> {
        let moving = self.loose.values().filter(|r| r.moving > 0).count();
        for _ in 0..if moving < FEW { GOES } else { 1 } {
            // Before all of it is in balance once, the search near a hit would put
            // too much on what is there.
            if !self.settled {
                self.settled = self.load.settle(&self.plan, &mut self.standing);
            } else if !self.standing.shaken.is_empty() {
                let broken = self.load.part(&self.plan, &mut self.standing);
                if broken.is_some_and(|n| n > 0) {
                    self.shed(|_, _| [0.; 3]);
                    break;
                }
            }
        }
        let still = self.loose.values().all(|r| r.moving == 0);
        self.calm = if still { 0 } else { self.calm + STEPS as u32 };
        if still && !self.settled {
            return Vec::new();
        }
        let new = self.tumble.is_none();
        let tumble = self.tumble.get_or_insert_with(|| Tumble::new(floor));
        if !tumble.ready {
            // Little by little, so that nobody waits when something falls.
            let most = if still { SHAPES } else { usize::MAX };
            tumble.stand(&self.plan, &self.standing.pieces, most);
        }
        if new {
            for (&id, rubble) in &self.loose {
                tumble.put(&self.plan, id, rubble);
            }
        }
        if still {
            return Vec::new();
        }
        let mut falls = Vec::new();
        for _ in 0..STEPS {
            self.step(bodies, &mut falls);
        }
        self.sag();
        self.crumble();
        falls
    }

    fn step(&mut self, bodies: &[Body], falls: &mut Vec<Fall>) {
        let Some(tumble) = &mut self.tumble else {
            return;
        };
        tumble.world.step();
        let mut broken = Vec::new();
        let mut stirs = Vec::new();
        for (&id, rubble) in self.loose.iter_mut().filter(|(_, r)| r.moving > 0) {
            let body = tumble.body(id);
            let turn = body.rotation().to_array();
            let built = Frame {
                at: body.translation().into(),
                turn,
            };
            let at = built.place(rubble.center);
            let same = |other: [f32; 4]| turn.iter().zip(other).map(|(a, b)| a * b).sum::<f32>();
            // The longer it has been at it, or all of them wake each other, the more
            // it takes to get anywhere. A pebble that is jammed may turn on its spot
            // for good.
            let much = 1. + (rubble.moving.max(self.calm) / TREMBLES).min(9) as f32;
            let left = |from: V3, turned| {
                let far = (0..3).map(|k| (at[k] - from[k]).powi(2)).sum::<f32>();
                far > (much * NUDGE).powi(2) || much < 2. && same(turned).abs() < 1. - TILT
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
            for body in bodies {
                let ([a, b], [c, d]) = (rubble.bounds, body.bounds());
                let apart = (0..3).any(|k| d[k] < a[k] || b[k] < c[k]);
                if apart || rubble.hit.contains(&body.who) {
                    continue;
                }
                let Some((from, push)) = tumble.meet(id, body) else {
                    continue;
                };
                rubble.hit.push(body.who);
                let moves = tumble.body(id);
                (rubble.speed, rubble.spin) = (moves.linvel().into(), moves.angvel().into());
                let damage = (push / HURTS) as i32;
                if damage > 0 {
                    falls.push(Fall {
                        on: body.who,
                        from,
                        damage,
                        by: rubble.by.clone(),
                    });
                }
            }
            if work > 2. {
                broken.push((id, work));
            } else if rubble.at[2] < -8. {
                broken.push((id, f32::INFINITY));
            }
        }
        // Nothing small tumbles through the air for so long: it rolls.
        let rolls = |r: &Rubble| r.moving > TREMBLES && r.cluster.pieces.len() < MANY;
        for (id, _) in self.loose.iter().filter(|(_, r)| rolls(r)) {
            tumble.world.bodies[tumble.bodies[id].0].set_angular_damping(ROLLING);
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
                let on = self.loose[&id].moved().find(point);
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
                let sleeps = |t: &Tumble| t.body(id).is_sleeping();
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
        let moved = rubble.moved();
        let on = tumble.lies_on(id).into_iter().filter_map(|at| {
            let at = moved.find(at);
            let piece = rubble.cluster.piece_at(&self.plan, at, 0.05)?;
            Some((piece as u16, at))
        });
        let on: Vec<_> = on.collect();
        let upright = Frame {
            at: [0.; 3],
            turn: rubble.turn,
        };
        let pull = upright.find([0., 0., -9.81 * hard]);
        if !on.is_empty() && rubble.cluster.lie(&self.plan, &on, pull) {
            let rubble = self.loose.remove(&id).expect("it is loose");
            self.scatter(id, rubble, [0.; 3]);
        }
    }

    /// Too much moves or lies around: the lightest things are gravel, but not those
    /// that something lies on.
    fn crumble(&mut self) {
        for (moves, most) in [(true, MOST_MOVING), (false, MOST_LYING)] {
            let all = self.loose.iter().filter(|(_, r)| (r.moving > 0) == moves);
            let mut all: Vec<_> = all
                .map(|(&id, r)| (r.cluster.mass(&self.plan), id))
                .collect();
            let more = all.len().saturating_sub(most);
            if more == 0 {
                continue;
            }
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let bears = |id: &u32| {
                let ([lo, hi], z) = (grown(self.loose[id].bounds, 0.03), self.loose[id].at[2]);
                self.loose.values().any(|r| {
                    let [from, to] = r.bounds;
                    let [x, y, up] = [0, 1, 2].map(|k| hi[k].min(to[k]) - lo[k].max(from[k]));
                    // What is higher up a slope leans on its side.
                    r.at[2] > z && up > 0. && up < x.min(y)
                })
            };
            // A whole roof that comes down on all the others is no gravel.
            let roof = |id: &u32| moves && self.loose[id].cluster.pieces.len() >= MANY;
            let free = all.into_iter().map(|(_, id)| id);
            let free = free.filter(|id| !roof(id) && !bears(id));
            for id in free.take(more).collect::<Vec<_>>() {
                self.loose.remove(&id);
                if let Some(tumble) = &mut self.tumble {
                    tumble.remove(id);
                }
                self.changed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Heightfield;
    use distributed_game::{
        ClientId, GameInput, HostConfig, ManualClock, Role, TicketClaims, ZoneHost,
    };
    use distributed_game_world::masonry::{
        cottage::{cottage, LATTICES},
        wall::wall,
        Building, Cells, Seat,
    };
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    fn floor() -> Colliders {
        // A slope along y tells whether the physics has it the right way.
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, y| 0.05 * y);
        Colliders::new().with_terrain(ground, 1)
    }

    fn ruin() -> Ruin {
        Ruin::new(&wall(4, [120, 41], Frame::level([-4.2, -0.28, -0.2])))
    }

    /// Until nothing moves, in ticks.
    fn settle(ruin: &mut Ruin) -> usize {
        let floor = floor();
        for tick in 0..3000 {
            ruin.advance(&floor, &[]);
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
        let joints = ruin.standing.joints.len();
        ruin.advance(&floor(), &[]);
        assert!(!ruin.restless() && ruin.damage.is_empty() && ruin.views().count() == 0);
        // It has only learnt what its joints carry.
        assert!(ruin.settled && ruin.standing.joints.len() == joints);
    }

    #[test]
    fn a_charge_opens_a_wall_and_throws_it_apart() {
        let mut ruin = ruin();
        let whole = |ruin: &Ruin, far: std::ops::Range<f32>| {
            let there = |p: &&Piece| far.contains(&(p.center(&ruin.plan)[0] - 1.5).abs());
            let all = ruin.standing.pieces.iter().filter(there);
            all.filter(|p| **p == ruin.plan.whole(p.seat)).count()
        };
        let (near, far) = (whole(&ruin, 0. ..0.5), whole(&ruin, 2.5..9.));
        ruin.blast(Killer::Nobody, [1.5, -0.6, 0.1]);
        // Nobody stood on the side that it went off on.
        assert!(ruin.loose.len() > 10 && ruin.loose.values().all(|r| r.speed[1] > -1.));
        assert!(ruin.loose.values().any(|r| r.speed[1] > 2.));
        settle(&mut ruin);
        assert!(whole(&ruin, 0. ..0.5) < near / 2, "{near}");
        assert!(whole(&ruin, 2.5..9.) > far * 9 / 10, "{far}");
        // Another one throws what lies there.
        let before: Vec<_> = ruin.loose.values().map(|r| r.at).collect();
        ruin.blast(Killer::Nobody, [1.5, 0.2, 0.1]);
        assert!(ruin.loose.values().filter(|r| r.moving > 0).count() > 5);
        settle(&mut ruin);
        assert!(
            ruin.loose
                .values()
                .filter(|r| !before.contains(&r.at))
                .count()
                > 5
        );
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

    /// What a swing or a player meets of it now.
    fn solids(ruin: &mut Ruin) -> Colliders {
        ruin.changed = true;
        let news = ruin.news().expect("it has just changed");
        let mut solids = Colliders::new();
        for (solid, base) in game_sim::mobpit::ruin::solids(
            &ruin.plan,
            &wire::unpack_damage(&ruin.plan, &news.damage),
            &wire::unpack_loose(&ruin.plan, &news.loose),
        ) {
            solids.push_with_base(solid, base);
        }
        solids
    }

    /// Swing at a wall for some seconds without moving.
    fn hew(ruin: &mut Ruin, swings: usize) {
        let floor = floor();
        for _ in 0..swings {
            let solids = solids(ruin);
            let strike = Strike {
                at: [2., -1.1, 0.],
                face: std::f32::consts::FRAC_PI_2,
                pitch: None,
                cut: 2,
                sword: true,
            };
            ruin.swing(Killer::Nobody, &solids, strike, 1.);
            for _ in 0..12 {
                ruin.advance(&floor, &[]);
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
            ruin.advance(&floor(), &[]);
            let still = ruin.loose.values().filter(|r| r.moving == 0).count();
            assert!(still >= lying - 1, "{still} of {lying}");
        }
    }

    #[test]
    fn a_blow_reaches_a_stone_where_it_is_hollow() {
        let plan = cottage(3, Frame::level([0.; 3]));
        // A sill of which the front is gone, but for one end.
        let sill = |s: &Seat| s.at[1] == -70 && s.size[1] == 420;
        let seat = plan.seats.iter().position(sill).expect("a sill");
        let mut piece = plan.whole(seat as u16);
        for i in piece.cells.iter() {
            let [x, y, _] = plan.seats[seat].voxel(i);
            if x > 0 && y < 5 {
                piece.cells.take(i);
            }
        }
        // Nothing holds it, so that it comes out. Then it lies there.
        for [lo, hi] in piece.boxes(&plan, &Frame::level([0.; 3])) {
            let front = [0.5 * (lo[0] + hi[0]), lo[1], 0.5 * (lo[2] + hi[2])];
            let mut ruin = Ruin::new(&plan);
            ruin.standing = Cluster::of(&plan, vec![piece], BTreeSet::new());
            for _ in 0..2 {
                ruin.hit(front, [0., 1., 0.], SWING);
                assert!(ruin.standing.pieces.is_empty());
                for rubble in ruin.loose.values_mut() {
                    assert!(rubble.speed[1] != 0.);
                    rubble.rest();
                }
            }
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
            ruin.advance(&floor(), &[]);
            swings += 1;
            assert!(swings < 600, "{} left", ruin.standing.pieces.len());
        }
        let clock = Instant::now();
        let mut worst = 0_f64;
        let mut ticks = 0;
        let floor = floor();
        while ruin.restless() && ticks < 3000 {
            let start = Instant::now();
            ruin.advance(&floor, &[]);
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

    /// Its other half came off, and that parted the two seats.
    #[test]
    fn half_a_stone_still_holds_after_a_snapshot() {
        let mut ruin = ruin();
        let above = |p: &Piece| p.center(&ruin.plan)[2] > 1.;
        let joints = &ruin.standing.joints;
        let of = joints.iter().find_map(|j| {
            let [a, b] = j.of.map(|p| ruin.standing.pieces.get(usize::from(p)));
            a.zip(b).filter(|(a, _)| above(a))
        });
        let [a, b] = of.map(|(a, b)| [a, b].map(|p| p.seat)).expect("two stones");
        let held = joints.len();
        ruin.standing.parted.insert([a.min(b), a.max(b)]);
        let mut again = self::ruin();
        again.restore(ruin.save());
        assert_eq!(again.standing.joints.len(), held);
    }

    #[test]
    fn a_cottage_comes_down_when_its_walls_do() {
        let floor = flat();
        let plan = cottage(3, Frame::level([-3., -2., 0.]));
        // People stand below the beams from the front wall to the back one.
        let beams = (0..plan.seats.len()).filter(|&i| {
            let seat = &plan.seats[i];
            seat.frame == 0 && seat.size[1] > 3500
        });
        let below = |i| plan.whole(i as u16).center(&plan)[0];
        let bodies: Vec<_> = beams
            .flat_map(|i| [-1., 0.1, 1.2].map(|y| [below(i), y]))
            .enumerate()
            .map(|(i, [x, y])| person(i, x, y))
            .collect();
        for (out, rows, hurts) in [
            // All but the back wall, and the foot of every wall. On the back
            // wall the beams stay up, and who stands close to it may be lucky.
            (
                (|[_, y, z]| y < 3.9 && z > 0.2 && z < 2.55) as fn(V3) -> bool,
                2,
                5,
            ),
            (|[_, _, z]| z > 0.2 && z < 1.4, 3, 25),
        ] {
            let mut ruin = Ruin::new(&plan);
            let stays = |p: &Piece| !out(plan.frames[0].find(p.center(&plan)));
            let whole = std::mem::take(&mut ruin.standing.pieces);
            let (stay, gone): (Vec<_>, Vec<_>) = whole.into_iter().partition(stays);
            ruin.standing = Cluster::of(&plan, stay, BTreeSet::new());
            ruin.standing.shaken = gone.iter().map(|p| p.center(&plan)).collect();
            ruin.shed(|_, _| [0.; 3]);
            let mut times = Vec::new();
            let mut cost = vec![0; bodies.len()];
            while ruin.restless() {
                let start = Instant::now();
                for fall in ruin.advance(&floor, &bodies) {
                    if let Who::Mob(i) = fall.on {
                        cost[i] += fall.damage;
                    }
                }
                times.push(start.elapsed().as_secs_f64() * 1e3);
                assert!(times.len() < 3000, "it comes to rest");
            }
            println!("it cost {cost:?}");
            let mut below = cost.chunks(3).flat_map(|c| &c[..rows]);
            assert!(below.all(|&c| c >= hurts));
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
            // It lands on what was the walls.
            assert!(sum / count > 0.6);
        }
    }

    fn flat() -> Colliders {
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, _| 0.1);
        Colliders::new().with_terrain(ground, 1)
    }

    #[test]
    fn a_pile_under_a_roof_comes_to_rest() {
        let floor = flat();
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
                ruin.advance(&floor, &[]);
            }
        }
        let mut times = Vec::new();
        while ruin.restless() {
            let start = Instant::now();
            ruin.advance(&floor, &[]);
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

    /// Somebody who stands on flat ground at z 0.1.
    fn person(i: usize, x: f32, y: f32) -> Body {
        Body {
            who: Who::Mob(i),
            feet: [x, y, 0.1],
            radius: PLAYER_BREADTH,
            height: PLAYER_HEIGHT,
        }
    }

    /// One stone of a wall, let go somewhere.
    fn stone(ruin: &Ruin, seat: u16, at: V3, speed: V3) -> Rubble {
        let cluster = Cluster::of(&ruin.plan, vec![ruin.plan.whole(seat)], BTreeSet::new());
        Rubble {
            at,
            ..Rubble::new(&ruin.plan, cluster, speed, [0.; 3])
        }
    }

    /// Everything that comes down on `bodies` until nothing moves.
    fn falls(ruin: &mut Ruin, floor: &Colliders, bodies: &[Body]) -> Vec<Fall> {
        let mut falls = Vec::new();
        while ruin.restless() {
            falls.extend(ruin.advance(floor, bodies));
        }
        falls
    }

    /// A quarter of a large building loses all that it stands on.
    #[test]
    fn the_plaster_of_a_shop_comes_down_in_plates() {
        let plan = Building::Shop.plan(5, Frame::level([0.; 3]));
        let mut ruin = Ruin::new(&plan);
        let plaster = |p: &Piece| p.seat(&plan).breaks() == Breaks::Flakes;
        let sheet = plan.built().pieces.into_iter().find(plaster);
        ruin.blast(Killer::Nobody, sheet.expect("it is lined").center(&plan));
        let loose = ruin.loose.values().flat_map(|r| &r.cluster.pieces);
        let wide = loose.filter(|p| plaster(p)).map(|p| {
            let [lo, hi] = p.bounds(&plan);
            (0..3).map(|k| hi[k] - lo[k]).fold(0., f32::max)
        });
        let wide: Vec<f32> = wide.collect();
        println!("{wide:.2?}");
        assert!(wide.len() > 5 && wide.iter().all(|&w| w < 0.45));
    }

    /// Plates that only dropped would stand on edge on the battens behind them.
    #[test]
    fn plaster_falls_away_from_its_wall() {
        let plan = Building::Shop.plan(5, Frame::level([0.; 3]));
        let plaster = |p: &Piece| p.seat(&plan).breaks() == Breaks::Flakes;
        // The two sheets of a wall with nothing in front of it.
        let sheets = plan.built().pieces.into_iter().filter(|p| {
            let [lo, hi] = p.bounds(&plan);
            plaster(p) && lo[0] < 0.3 && hi[1] - lo[1] > 0.7 && hi[2] - lo[2] > 1.5
        });
        let (mut plates, mut hang) = (0, 0);
        for sheet in sheets {
            let mut ruin = Ruin::new(&plan);
            settle(&mut ruin);
            let [x, y, z] = sheet.center(&plan);
            for [along, up] in [[-0.2, 0.3], [0.1, 0.1], [0., -0.3], [0.3, 0.4], [0.2, -0.2]] {
                ruin.hit([x + 0.005, y + along, z + up], [-1., 0., 0.], LASER);
                (0..20).for_each(|_| drop(ruin.advance(&flat(), &[])));
            }
            settle(&mut ruin);
            for plate in ruin
                .loose
                .values()
                .filter(|r| plaster(&r.cluster.pieces[0]))
            {
                let off = plate.at[0] - plate.center[0];
                plates += 1;
                hang += usize::from(off.abs() < 0.03 && plate.at[2] > 0.5);
            }
        }
        println!("{hang} of {plates}");
        assert!(plates > 40 && hang * 10 < plates, "{hang} of {plates}");
    }

    /// A room that just woke knows nothing of its balance yet.
    #[test]
    fn a_blow_costs_a_building_as_much_right_after_it_woke() {
        let plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
        let parted = |calm: usize| {
            let mut ruin = Ruin::new(&plan);
            let whole = ruin.standing.joints.len();
            for _ in 0..calm {
                ruin.advance(&flat(), &[]);
            }
            ruin.hit([6.4, 1.2, 1.5], [-1., 0., 0.], LASER);
            settle(&mut ruin);
            whole - ruin.standing.joints.len()
        };
        let [woken, calm] = [0, 100].map(parted);
        assert!((5..25).contains(&calm), "{calm}");
        assert!(woken.abs_diff(calm) < 5, "{woken} {calm}");
    }

    #[test]
    fn a_large_ruin_lies_still_before_long() {
        for what in [Building::Temple, Building::Castle] {
            let [w, d] = what.size();
            let plan = what.plan(5, Frame::level([-0.5 * w, -0.5 * d, 0.]));
            let mut ruin = Ruin::new(&plan);
            let gone = |p: &Piece| {
                let [x, y, z] = p.center(&plan);
                x < 0. && y < 0.1 * d && (0.2..1.2).contains(&z)
            };
            let pieces = std::mem::take(&mut ruin.standing).pieces;
            let (gone, left): (Vec<_>, Vec<_>) = pieces.into_iter().partition(gone);
            assert!(gone.len() > 90, "{}", gone.len());
            ruin.standing = Cluster::of(&plan, left, BTreeSet::new());
            ruin.standing.shaken = gone.iter().map(|p| p.center(&plan)).collect();
            ruin.shed(|_, _| [0.; 3]);
            let (all, mut ticks, mut most) = (ruin.standing.pieces.len(), 0, 0);
            while ruin.restless() {
                ruin.advance(&flat(), &[]);
                let moving = ruin.loose.values().filter(|r| r.moving > 0).count();
                (ticks, most) = (ticks + 1, most.max(moving));
                // Any change to the physics lets it fall another way: six
                // castles took from 19 to 32 seconds.
                assert!(
                    ticks < 40 * 30,
                    "{moving} things of the {what:?} find no rest"
                );
            }
            let left = ruin.standing.pieces.len();
            println!("{what:?}: {left} of {all} stand after {ticks} ticks, {most} moved at once");
            assert!(left < all * 9 / 10, "it came down");
            assert!(ruin.loose.len() <= MOST_LYING);
        }
    }

    #[test]
    fn a_chunk_that_loses_a_stone_goes_on_as_what_it_was() {
        let mut ruin = ruin();
        let chunk = std::mem::take(&mut ruin.standing);
        let pieces = chunk.pieces.len();
        ruin.add(Rubble::new(&ruin.plan, chunk, [0.; 3], [0.; 3]));
        for _ in 0..3 {
            ruin.advance(&flat(), &[]);
        }
        let body = |ruin: &Ruin| ruin.tumble.as_ref().expect("it falls").bodies[&0].0;
        let (had, age, at) = (
            body(&ruin),
            ruin.loose[&0].moving,
            ruin.loose[&0].moved().at,
        );
        while ruin.loose.len() == 1 {
            let middle = ruin.loose[&0].at;
            ruin.crack(0, middle, 400., ruin.next, [0.; 3]);
            ruin.next += 1;
        }
        let chunk = &ruin.loose[&0];
        assert!(chunk.cluster.pieces.len() > pieces / 2 && body(&ruin) == had);
        assert!(chunk.moving == age, "it is as old as it was");
        let off = (0..3)
            .map(|k| (chunk.moved().at[k] - at[k]).abs())
            .fold(0., f32::max);
        assert!(off < 1e-3, "and where it was: {off}");
    }

    /// Or other rubble would come to lie on what nobody sees.
    #[test]
    fn what_is_ground_to_gravel_leaves_the_physics() {
        let mut ruin = ruin();
        let six = Piece {
            seat: 60,
            cells: Cells::full(6),
        };
        let cluster = Cluster::of(&ruin.plan, vec![six], BTreeSet::new());
        ruin.add(Rubble::new(&ruin.plan, cluster, [0.; 3], [0.; 3]));
        ruin.advance(&flat(), &[]);
        let bodies = |ruin: &Ruin| ruin.tumble.as_ref().expect("it falls").bodies.len();
        assert_eq!(bodies(&ruin), 1);
        for key in 0..40 {
            if let Some((&id, stone)) = ruin.loose.iter().next() {
                ruin.crack(id, stone.at, 400., key, [0.; 3]);
            }
        }
        assert_eq!((ruin.loose.len(), bodies(&ruin)), (0, 0));
    }

    #[test]
    fn gravel_goes_from_the_top_of_a_heap() {
        let mut plan = Plan::new(Frame::level([0.; 3]));
        // A heavy one on a light one, and light ones all around.
        plan.seats
            .push(Seat::new([0, 0, 0], [70, 70, 70], Material::Brick));
        plan.seats.push(Seat::new(
            [-100, -100, 71],
            [300, 300, 200],
            Material::Brick,
        ));
        for i in 0..MOST_LYING as i16 {
            let at = [500 + 200 * (i % 20), 200 * (i / 20), 0];
            plan.seats
                .push(Seat::new(at, [100, 100, 100], Material::Brick));
        }
        let mut ruin = Ruin::new(&plan);
        let pieces = std::mem::take(&mut ruin.standing).pieces;
        for piece in pieces {
            let cluster = Cluster::of(&plan, vec![piece], BTreeSet::new());
            let mut rubble = Rubble::new(&plan, cluster, [0.; 3], [0.; 3]);
            rubble.rest();
            ruin.add(rubble);
        }
        ruin.crumble();
        assert_eq!(ruin.loose.len(), MOST_LYING);
        assert!(ruin.loose.contains_key(&0), "something lies on it");
        assert!(ruin.loose.values().all(|r| r.moving == 0), "nobody wakes");
    }

    #[test]
    fn a_stone_on_the_head_costs_by_its_weight_and_its_fall() {
        let (floor, head) = (flat(), 0.1 + PLAYER_HEIGHT);
        let drop = |seat, height: f32| {
            let mut ruin = ruin();
            let rubble = stone(&ruin, seat, [0.05, 5., head + 0.15 + height], [0.; 3]);
            let mass = rubble.cluster.mass(&ruin.plan);
            ruin.add(rubble);
            let falls = falls(&mut ruin, &floor, &[person(0, 0., 5.), person(1, 1.5, 5.)]);
            let [fall] = &falls[..] else {
                panic!("one stone hits one person once: {falls:?}");
            };
            assert_eq!((fall.on, fall.from), (Who::Mob(0), [0.; 2]));
            let lies = ruin.loose.values().all(|r| r.at[2] < 0.6);
            assert!(lies, "it does not stay on the head");
            (mass, fall.damage)
        };
        let (light, heavy) = (drop(60, 1.), drop(120, 1.));
        println!("from 1 m {light:?} {heavy:?}, from 2 m {:?}", drop(60, 2.));
        assert!(heavy.0 > 1.5 * light.0 && heavy.1 > light.1 + 5);
        assert!(drop(60, 2.).1 > light.1 + 5 && drop(60, 0.1).1 < light.1 / 2 + 1);
        assert!((20..40).contains(&light.1));
    }

    #[test]
    fn only_rubble_over_lost_support_wakes_and_drops_to_the_new_bed() {
        let mut ruin = ruin();
        for x in [0., 3.] {
            let mut piece = stone(&ruin, 60, [x, 5., 0.27], [0.; 3]);
            piece.rest();
            ruin.add(piece);
        }
        let after = Colliders::new().with_terrain(
            Heightfield::new([-20., -20.], 0.5, 81, 81, |x, y| {
                (0.55 * x.hypot(y - 5.) - 0.97).min(0.1)
            }),
            1,
        );
        let old = flat();
        let untouched = ruin.loose.values().next_back().unwrap().at;
        ruin.undermine(&old, &after, Killer::Here(PlayerId(7)));
        let mut pieces = ruin.loose.values();
        assert_ne!(pieces.next().unwrap().moving, 0);
        assert_eq!(pieces.next().unwrap().moving, 0);
        for _ in 0..4 {
            ruin.advance(&after, &[]);
        }
        let falling = ruin.loose.values().next().unwrap();
        assert!(falling.speed[2] < -0.5);
        let mut woke = Ruin::new(&ruin.plan);
        let saved = ruin.save();
        assert_eq!(saved.motion.len(), 1);
        let bytes = serde_json::to_vec(&saved).unwrap();
        woke.restore(serde_json::from_slice(&bytes).unwrap());
        let resumed = woke.loose.values().next().unwrap();
        assert_eq!(resumed.speed, falling.speed);
        assert_eq!(resumed.spin, falling.spin);
        assert_eq!(resumed.moving, falling.moving);
        assert_eq!(resumed.spot, falling.spot);
        // A pre-motion save has only the flag and the pose.
        let mut legacy = serde_json::to_value(&saved).unwrap();
        legacy.as_object_mut().unwrap().remove("motion");
        let mut old = Ruin::new(&ruin.plan);
        old.restore(serde_json::from_value(legacy).unwrap());
        let old_piece = old.loose.values().next().unwrap();
        assert_eq!(old_piece.moving, 1);
        assert_eq!(old_piece.at, falling.at);
        assert_eq!(old_piece.spot.0, falling.at);
        let mut ruin = woke;
        for _ in 0..450 {
            ruin.advance(&after, &[]);
            if !ruin.restless() {
                break;
            }
        }
        assert!(!ruin.restless());
        assert!(ruin.loose.values().any(|s| s.at[2] < -0.35));
        assert!(ruin.loose.values().any(|s| s.at == untouched));
    }

    #[test]
    fn stones_that_lie_or_are_pushed_hurt_nobody() {
        let floor = flat();
        let six = Piece {
            seat: 60,
            cells: Cells::full(6),
        };
        for piece in [ruin().plan.whole(60), six] {
            let mut ruin = ruin();
            let cluster = Cluster::of(&ruin.plan, vec![piece], BTreeSet::new());
            let mut rubble = Rubble::new(&ruin.plan, cluster, [0.; 3], [0.; 3]);
            // It lies on something at the height of a knee.
            rubble.at = [0., 5., 0.57];
            rubble.rest();
            ruin.add(rubble);
            let on = Body {
                feet: [0., 5., 0.6],
                ..person(0, 0., 0.)
            };
            let bodies = [on, person(1, 0.55, 5.), person(2, 1.1, 5.)];
            assert!(ruin.advance(&floor, &bodies).is_empty());
            let solids = solids(&mut ruin);
            ruin.shove(&solids, [-0.5, 5., 0.1], 0.);
            let speed = ruin.loose.values().next().unwrap().speed;
            assert!(speed[0] > 0.5 && speed[0] < HARMLESS, "{speed:?}");
            let falls = falls(&mut ruin, &floor, &bodies);
            assert!(falls.is_empty(), "{falls:?}");
        }
    }

    /// A wall of studs with a board of something on them, 1 m wide.
    fn lined(material: Material) -> Plan {
        let mut plan = Plan::new(Frame::level([0., 0., 0.1]));
        for x in [0, 950] {
            let stud = Seat::new([x, 0, 0], [50, 100, 2400], Material::Pine);
            plan.seats.push(stud);
        }
        let board = Seat::new([0, -13, 0], [1000, 13, 2400], material);
        plan.seats.push(board);
        plan
    }

    #[test]
    fn a_tuft_of_wool_sinks_slowly_and_hurts_nobody() {
        let floor = flat();
        let seat = Seat::new([0, 0, 0], [400, 100, 400], Material::Glasswool);
        let mut plan = Plan::new(Frame::level([-0.2, 4.95, 3.]));
        plan.seats.push(seat);
        let mut ruin = Ruin::new(&plan);
        let wool = std::mem::take(&mut ruin.standing);
        ruin.add(Rubble::new(&plan, wool, [0.; 3], [0.; 3]));
        let (mut ticks, mut fastest) = (0, 0_f32);
        while ruin.restless() {
            let falls = ruin.advance(&floor, &[person(0, 0., 5.)]);
            assert!(falls.is_empty(), "{falls:?}");
            let lowest = |r: &Rubble| -r.speed[2];
            fastest = ruin.loose.values().map(lowest).fold(fastest, f32::max);
            ticks += 1;
        }
        println!("down in {ticks} ticks, at most {fastest} m/s");
        assert!((0.3..1.5).contains(&fastest), "{fastest}");
        // And nobody stumbles over it.
        assert!(solids(&mut ruin).overlaps([0., 5.], 0.5, [0., 3.], LAYER_SOFT));
        assert!(!solids(&mut ruin).overlaps([0., 5.], 0.5, [0., 3.], LAYER_PIECE));
    }

    #[test]
    fn a_chunk_of_a_wall_is_a_few_boxes_that_weigh_as_much() {
        let mut plan = Plan::new(Frame::level([0., 0., 2.]));
        for row in 0..10 {
            for i in 0..8 {
                let at = [225 * i + 112 * (row % 2), 0, 75 * row];
                plan.seats
                    .push(Seat::new(at, [225, 112, 75], Material::Brick));
            }
        }
        let mut ruin = Ruin::new(&plan);
        let chunk = std::mem::take(&mut ruin.standing);
        let mass = chunk.mass(&plan);
        ruin.add(Rubble::new(&plan, chunk, [0.; 3], [0.; 3]));
        ruin.advance(&flat(), &[]);
        let tumble = ruin.tumble.as_ref().expect("it falls");
        let body = tumble.body(0);
        assert_eq!(body.colliders().len(), 10, "one for each row");
        assert!(
            (body.mass() / mass - 1.).abs() < 1e-3,
            "{} {mass}",
            body.mass()
        );
    }

    /// Panes and shingles are thinner than the space around other things.
    #[test]
    fn what_is_thin_has_a_size_and_its_weight() {
        for what in Building::ALL {
            let plan = what.plan(5, Frame::level([0.; 3]));
            for piece in plan.built().pieces {
                let firm = Firm::of(&plan, [&piece]);
                let made: Vec<_> = shapes(&plan, &firm[0]).iter().map(|b| b.build()).collect();
                let seat = piece.seat(&plan);
                for cuboid in made.iter().filter_map(|c| c.shape().as_cuboid()) {
                    let half = cuboid.half_extents.to_array();
                    assert!(half.iter().all(|&v| v > 0.), "{what:?} {seat:?}: {half:?}");
                }
                let mass: f32 = made.iter().map(|c| c.mass()).sum();
                let off = (mass / piece.mass(&plan) - 1.).abs();
                assert!(off < 0.01, "{what:?} {seat:?}: {mass}");
            }
        }
    }

    #[test]
    fn a_body_leans_through_a_torn_sheet_but_not_through_a_whole_one() {
        let leans = |material, torn: bool| {
            let mut ruin = Ruin::new(&lined(material));
            if torn {
                ruin.hit([0.5, -0.013, 1.1], [0., 1., 0.], SWING);
            }
            let left = |r: &Ruin| {
                let sheet = r.standing.pieces.iter().filter(|p| p.seat == 2);
                sheet.map(|p| p.cells.count()).sum::<usize>()
            };
            let before = left(&ruin);
            for _ in 0..30 {
                let solids = solids(&mut ruin);
                ruin.shove(&solids, [0.5, -0.4, 0.1], std::f32::consts::FRAC_PI_2);
                ruin.advance(&flat(), &[]);
            }
            (before, left(&ruin))
        };
        let (before, after) = leans(Material::Plasterboard, false);
        assert_eq!(before, after, "a whole sheet holds");
        let (before, after) = leans(Material::Plasterboard, true);
        assert!(after < before, "{before} {after}");
        let (before, after) = leans(Material::Brick, true);
        assert_eq!(before, after, "nobody leans through bricks");
    }

    #[test]
    fn a_room_that_wakes_goes_on_falling() {
        let mut ruin = ruin();
        let shaken = [1., 0., 0.5];
        ruin.standing.shaken = vec![shaken];
        let mut again = self::ruin();
        again.restore(ruin.save());
        assert!(again.restless() && again.standing.shaken == [shaken]);
        settle(&mut again);
        assert_eq!(again.damage, ruin.damage, "it held");
    }

    #[test]
    fn who_hews_at_a_wall_comes_to_little_harm() {
        let floor = floor();
        for away in [0.5, 0.9] {
            let mut ruin = ruin();
            let body = [Body {
                feet: [2., -0.3 - away, -0.05],
                ..person(0, 0., 0.)
            }];
            let mut cost = 0;
            for i in 0..60 {
                let [x, z] = [0.1 * (i % 5) as f32, [0.75, 1.1, 1.45][i % 3]];
                let deep = 0.1 * (i / 24) as f32;
                ruin.hit([2. + x, -0.28 + deep, z], [0., 1., 0.], SWING);
                for _ in 0..SWING_COOLDOWN {
                    let falls = ruin.advance(&floor, &body);
                    cost += falls.iter().map(|f| f.damage).sum::<i32>();
                }
            }
            println!("{} loose at {away} m cost {cost}", ruin.loose.len());
            assert!(ruin.loose.len() > 10 && cost < 25);
        }
    }

    /// A room with one player and one mob, and a stone in the air above one
    /// of them.
    fn room_with_a_stone(on: impl Fn(&MobPit) -> V3, by: fn(PlayerId) -> Killer) -> Fallen {
        let clock = ManualClock::new();
        let zone = "pit.1.-1";
        let config = RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap();
        let host = HostConfig::default();
        let mut room = ZoneHost::<MobPit>::new(zone, host, Arc::new(clock.clone()), config);
        let claims = TicketClaims::new("mason", zone, u64::MAX, "fall", Role::Player);
        let client = room.join(&claims, 0, "").unwrap().client;
        let pit = room.zone_mut();
        let player = *pit.players.keys().next().unwrap();
        for mob in &mut pit.mobs[1..] {
            (mob.state, mob.respawn_at) = (MobState::Dead, u64::MAX);
        }
        let (x, y) = pit.player_position(player).unwrap();
        pit.place_mob(1, x + 9., y);
        let mob = &mut pit.mobs[0];
        (mob.tier, mob.hp) = (1, 30);
        // It stays where it is until the stone is there.
        (mob.state, mob.timer) = (MobState::Windup, WINDUP_TICKS);
        pit.refresh_mob_supports();
        let [x, y, z] = on(pit);
        let ruin = pit.ruin.as_mut().unwrap();
        let rubble = stone(ruin, 120, [x, y, z + 1.], [0.; 3]);
        ruin.add(Rubble {
            by: by(player),
            ..rubble
        });
        Fallen {
            clock,
            room,
            client,
            player,
        }
    }

    struct Fallen {
        clock: ManualClock,
        room: ZoneHost<MobPit>,
        client: ClientId,
        player: PlayerId,
    }

    impl Fallen {
        /// Two seconds of a held input.
        fn wait(mut self, input: PitInput) -> ZoneHost<MobPit> {
            for _ in 0..60 {
                let seq = self.room.tick() as u32 + 1;
                let input = input.to_payload();
                self.room.push_input(self.client, seq, seq, &input);
                self.clock.advance(Duration::from_micros(33_334));
                self.room.advance();
                self.room.drain_outbound();
            }
            self.room
        }
    }

    #[test]
    fn a_mob_that_a_stone_kills_counts_for_who_brought_it_down() {
        let head = |pit: &MobPit| {
            let m = &pit.mobs[0];
            [m.x, m.y, m.support.z + mob_height(m.tier)]
        };
        for (by, kills) in [
            (Killer::Here as fn(PlayerId) -> Killer, 1),
            (|_| Killer::Nobody, 0),
        ] {
            let room = room_with_a_stone(head, by).wait(PitInput::default());
            let pit = room.zone();
            assert!(pit.mobs[0].state == MobState::Dead);
            assert_eq!(pit.kills, kills);
        }
    }

    #[test]
    fn a_raised_guard_takes_most_of_a_stone() {
        let head = |pit: &MobPit| {
            let p = pit.players.values().next().unwrap();
            [p.state.x, p.state.y, p.state.z + PLAYER_HEIGHT]
        };
        let hp = |buttons| {
            let fallen = room_with_a_stone(head, |_| Killer::Nobody);
            let player = fallen.player;
            let input = PitInput {
                buttons,
                ..PitInput::default()
            };
            fallen.wait(input).zone().players[&player].hp
        };
        let guard = PitInput::AIM | PitInput::BED_ONE;
        let (open, guarded) = (PLAYER_HP - hp(0), PLAYER_HP - hp(guard));
        println!("{open} HP, behind a guard {guarded}");
        assert!((20..90).contains(&open) && guarded > 0 && guarded <= open / 3);
    }

    /// Seven places of a cottage's walls, with the way in from outside, on its
    /// own lattice (m).
    const WALLS: [([f32; 2], [f32; 2]); 7] = [
        ([0.6, 0.], [0., 1.]),
        ([4.3, 0.], [0., 1.]),
        ([5.2, 0.], [0., 1.]),
        ([1.3, 4.34], [0., -1.]),
        ([4.3, 4.34], [0., -1.]),
        ([0., 1.2], [1., 0.]),
        ([6.44, 2.4], [-1., 0.]),
    ];

    #[test]
    fn who_hews_at_a_wall_gets_through_once_they_fit() {
        for (at, way) in WALLS {
            for jumps in [false, true] {
                let clock = ManualClock::new();
                let zone = "pit.2.-2";
                let config = RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap();
                let host = HostConfig::default();
                let mut room = ZoneHost::<MobPit>::new(zone, host, Arc::new(clock.clone()), config);
                let claims = TicketClaims::new("mason", zone, u64::MAX, "hew", Role::Player);
                let client = room.join(&claims, 0, "").unwrap().client;
                let pit = room.zone_mut();
                let me = *pit.players.keys().next().unwrap();
                let on = pit.movement.ruin().unwrap().frames[0];
                let [x, y] = [0, 1].map(|k| at[k] - 1.2 * way[k]);
                // Nothing but the cottage itself: shelves behind a wall are one more.
                let ruin = pit.ruin.as_mut().unwrap();
                let plan = ruin.plan.clone();
                let whole = std::mem::take(&mut ruin.standing.pieces);
                let of_it = |p: &Piece| plan.seats[usize::from(p.seat)].frame < LATTICES;
                let (stay, gone): (Vec<_>, Vec<_>) = whole.into_iter().partition(of_it);
                ruin.standing = Cluster::of(&plan, stay, Default::default());
                ruin.standing.shaken = gone.iter().map(|p| p.center(&plan)).collect();
                ruin.shed(|_, _| [0.; 3]);
                let from = on.place([x, y, 0.5]);
                pit.place_player(me, from[0], from[1]);
                let dir = turned(on.turn, [way[0], way[1], 0.]);
                let still = Frame::level([0.; 3]);
                let through = (1..=3000).find(|tick| {
                    let jump = if jumps && tick % 40 < 5 {
                        PitInput::JUMP
                    } else {
                        0
                    };
                    let input = PitInput {
                        mx: (127. * dir[0]) as i8,
                        my: (127. * dir[1]) as i8,
                        buttons: PitInput::ATTACK | jump,
                        ..PitInput::default()
                    };
                    let pit = room.zone();
                    let (was, stood) = (pit.players[&me].state, pit.ruin.as_ref().unwrap());
                    let stood = stood.standing.pieces.clone();
                    let seq = room.tick() as u32 + 1;
                    room.push_input(client, seq, seq, &input.to_payload());
                    clock.advance(Duration::from_micros(33_334));
                    room.advance();
                    room.drain_outbound();
                    let pit = room.zone_mut();
                    pit.players.get_mut(&me).unwrap().hp = PLAYER_HP;
                    let s = pit.players[&me].state;
                    // Nobody goes into a stone that stands. Rubble that slides
                    // under the feet may lift them into one, or a jump end on
                    // it, but then they get no deeper.
                    let plan = &pit.ruin.as_ref().unwrap().plan;
                    for [lo, hi] in stood.iter().flat_map(|p| p.boxes(plan, &still)) {
                        if lo[2] < was.z + 1.7 && hi[2] > was.z + 0.38 {
                            let away = |s: &MoveState| {
                                let d = |p: f32, k: usize| p - p.clamp(lo[k], hi[k]);
                                d(s.x, 0).hypot(d(s.y, 1))
                            };
                            let (from, to) = (away(&was), away(&s));
                            assert!(to > from.min(0.34) - 1e-4, "{at:?} {jumps}: {from} {to}");
                        }
                    }
                    let p = on.find([s.x, s.y, s.z]);
                    (p[0] - at[0]) * way[0] + (p[1] - at[1]) * way[1] > 0.7
                });
                println!("{at:?} {jumps}: through after {through:?} ticks");
                assert!(through.is_some(), "{at:?} {jumps}: never through");
            }
        }
    }
}
