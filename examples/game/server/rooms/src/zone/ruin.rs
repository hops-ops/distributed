//! The building of a room: what stands of it, what fell, and how
//! its pieces tumble. Pieces, joints and weight are `distributed_game_world::masonry`.
//! Rapier moves the loose ones, only while any of them moves.
use super::*;
use distributed_game::FieldType;
use distributed_game_world::masonry::{
    camp::Trial,
    center, closest, cross, ties, turned,
    wire::{self, PART},
    Blow, Breaks, Burst, Cluster, Firm, Frame, Load, Loose, Material, Piece, Plan, Tie, V3,
};
use game_sim::{
    arena::snap,
    mobpit::{
        boundary::{less, part, theirs, Sides},
        camp::Built,
        ruin::PiecesReport,
        LAYER_SOFT,
    },
};
use rapier3d::parry::{query, shape::Capsule};
use rapier3d::prelude::{
    Array2, ColliderBuilder, ColliderHandle, ImpulseJointHandle, PhysicsWorld, Pose, RigidBody,
    RigidBodyBuilder, RigidBodyHandle, RigidBodyType, RopeJointBuilder, Rotation, Vector,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Above players, who count up from 1000, and what they ride and hold.
pub(super) const LOOSE_ENTITY_BASE: u32 = 0x40000;
/// The parts of the building are right below. A plan has no more.
const PART_ENTITY_BASE: u32 = LOOSE_ENTITY_BASE - (1 << 16) / PART as u32;
/// What players built is below those, in parts of so many bytes.
const CAMP_ENTITY_BASE: u32 = PART_ENTITY_BASE - 0x400;
const CAMP_PART: usize = 32 * game_sim::mobpit::camp::RECORD;
/// Wire types of a loose stone's place and turn.
pub const LOOSE_POS: FieldType = FieldType::quant_centered(32.0, 16);
pub const LOOSE_TURN: FieldType = FieldType::quant_centered(1.01, 13);

/// A plain blow and a laser shot, as work that breaks (J) and as push
/// on what it breaks out (N s).
const SWING: [f32; 2] = [38., 300.];
pub(super) const LASER: [f32; 2] = [60., 420.];
/// The same for each hit point that a round would cost.
pub(super) const ROUND: [f32; 2] = [0.4, 1.];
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
/// How many goes the search for the balance has in a tick after a blow, while fewer
/// things than that move. Otherwise it has one.
const GOES: usize = 3;
const FEW: usize = 100;
/// How many spots on its stones a room that just opened feels out in one go, to find
/// which of them touch.
const SPOTS: usize = 40_000;
/// How many parts of its building a room gives to the physics in a tick, for what may
/// fall later, and how close to what moves it has to have all of them (m).
const PARTS: usize = 3;
const CLOSE: f32 = 1.;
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
/// The same for one that hangs, until steel has bent as far as it does.
const SWINGS: u32 = 60 * 8;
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
/// How far from where it lands a blow has to do with anything (m).
const AROUND: f32 = 0.5;
/// The pull at which steel gives way (Pa), and which part of that its grip in the
/// concrete bears at least and at most.
const TEARS: f32 = 250e6;
const GRIPS: [f32; 2] = [0.05, 0.6];
/// Below this only one thing holds another one that hangs, and below that nothing
/// does (kg).
const LIGHT: f32 = 6.;
const BIT: f32 = 1.;
/// Work that cuts through it (J/m²), and how far from a blow that reaches (m).
const CUTS: f32 = 8e4;
const NEAR: f32 = 0.3;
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
#[derive(Clone, Copy)]
pub(super) struct Body {
    pub who: Who,
    pub feet: V3,
    pub radius: f32,
    pub height: f32,
}

impl Body {
    pub fn bounds(&self) -> [V3; 2] {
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

    /// Whether a point may be so close to it. To the physics it is a bit smaller.
    fn near(&self, at: V3, far: f32) -> bool {
        holds(grown(self.bounds, far + SLACK), at)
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
    /// What stands, by [`PART`], and which of these are not as it stands now.
    standing: Vec<Shapes>,
    stale: BTreeSet<usize>,
    /// What bars hang from that are in something that stands.
    anchor: RigidBodyHandle,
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

fn apart(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// Whether a box holds a point.
fn holds([lo, hi]: [V3; 2], p: V3) -> bool {
    (0..3).all(|k| (lo[k]..hi[k]).contains(&p[k]))
}

const NOTHING: [V3; 2] = [[f32::MAX; 3], [f32::MIN; 3]];

/// The box around two others.
fn around([a, b]: [V3; 2], [c, d]: [V3; 2]) -> [V3; 2] {
    [
        std::array::from_fn(|k| a[k].min(c[k])),
        std::array::from_fn(|k| b[k].max(d[k])),
    ]
}

fn voxels(pieces: impl Iterator<Item = Piece>) -> u32 {
    pieces.map(|p| p.cells.count() as u32).sum()
}

/// How far a charge of so much `power` throws what lies loose (m).
pub(super) fn reach(power: f32) -> f32 {
    THROWS * power.cbrt()
}

fn grown([lo, hi]: [V3; 2], by: f32) -> [V3; 2] {
    [lo.map(|v| v - by), hi.map(|v| v + by)]
}

impl Tumble {
    /// One among so many parts of a building.
    fn new(floor: &Colliders, parts: usize) -> Self {
        let mut world = PhysicsWorld {
            gravity: Vector::new(0., 0., -9.81),
            ..PhysicsWorld::default()
        };
        world.integration_parameters.dt = DT;
        let anchor = world.insert_body(RigidBodyBuilder::fixed());
        let mut new = Self {
            world,
            anchor,
            ground: None,
            shapes: BTreeMap::new(),
            standing: vec![Shapes::new(); parts],
            stale: (0..parts).collect(),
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

    /// Take out of `had` what is not among some pieces and put in what is new.
    fn fit<'a>(
        &mut self,
        plan: &Plan,
        pieces: impl IntoIterator<Item = &'a Piece>,
        body: Option<RigidBodyHandle>,
        had: &mut Shapes,
    ) {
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
        for firm in now {
            let made = self.shapes.entry(firm);
            let made = made.or_insert_with(|| shapes(plan, &firm));
            let put = |b: &ColliderBuilder| self.world.insert_collider(b.clone(), body);
            let new = || made.iter().map(put).collect();
            had.entry(firm).or_insert_with(new);
        }
    }

    /// Put in what stands of the parts that changed: of those that are within `there`,
    /// and of a few others. Wool holds nothing up.
    fn stand(&mut self, plan: &Plan, pieces: &[Piece], there: [V3; 2]) {
        if self.stale.is_empty() {
            return;
        }
        let part = |p: &Piece| usize::from(p.seat) / PART;
        let mut now: BTreeSet<_> = self.stale.iter().copied().take(PARTS).collect();
        for piece in pieces.iter().filter(|p| self.stale.contains(&part(p))) {
            let [lo, hi] = plan.box_of(piece.seat(plan));
            if (0..3).all(|k| lo[k] < there[1][k] && there[0][k] < hi[k]) {
                now.insert(part(piece));
            }
        }
        for part in now {
            self.stale.remove(&part);
            let here = pieces.iter().filter(|p| usize::from(p.seat) / PART == part);
            let firm = here.filter(|p| p.seat(plan).material != Material::Glasswool);
            let mut standing = std::mem::take(&mut self.standing[part]);
            self.fit(plan, firm, None, &mut standing);
            self.standing[part] = standing;
        }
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
        self.fit(plan, &rubble.cluster.pieces, Some(handle), &mut had);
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

    /// Bars are a rope between where they come out of both parts, which was one
    /// place when they were built.
    fn tie(&mut self, bound: &Bound, slack: f32) -> ImpulseJointHandle {
        let [a, b] = bound
            .ends
            .map(|end| end.map_or(self.anchor, |id| self.bodies[&id].0));
        let at = vector(bound.tie.at);
        let rope = RopeJointBuilder::new(slack)
            .local_anchor1(at)
            .local_anchor2(at);
        self.world.insert_impulse_joint(a, b, rope)
    }

    /// How hard a rope is pulled (N).
    fn pull(&self, rope: ImpulseJointHandle) -> f32 {
        let joint = self.world.impulse_joints.get(rope);
        joint.map_or(0., |j| j.data.limits[0].impulse.abs() / DT)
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

/// A blow to what stands.
struct Struck {
    at: V3,
    by: Killer,
    /// How fast it throws what comes off, by where that is and its mass.
    throws: Box<dyn Fn(V3, f32) -> V3 + Send>,
}

/// Steel that still holds two parts of a broken piece together, of which one at
/// least is loose.
struct Bound {
    seat: u16,
    tie: Tie,
    /// Which loose things its ends are in. Nothing is what stands.
    ends: [Option<u32>; 2],
    /// The rope that it is to the physics.
    rope: Option<ImpulseJointHandle>,
}

/// A blow that waits until the joints are known.
type Early = Box<dyn FnOnce(&mut Ruin) + Send>;

/// The building of a room and all that came out of it.
pub(super) struct Ruin {
    plan: Plan,
    standing: Cluster,
    /// What stands of the walls around the room on the ground of the next ones. Only
    /// these say what happens to it.
    beyond: Vec<Piece>,
    /// The seats of the walls on each side: of its own half, and of the other one.
    walls: [Sides; 2],
    /// What players built, in the seats after all others.
    built: Built,
    load: Load,
    /// Whether its joints know what they carry.
    settled: bool,
    loose: BTreeMap<u32, Rubble>,
    bound: Vec<Bound>,
    /// Where such steel was cut or tore, and of which piece that was.
    cut: Vec<(u16, V3)>,
    next: u32,
    /// Steps that things have moved for since the last one came off what stands.
    calm: u32,
    tumble: Option<Tumble>,
    /// Told to viewers: [`wire::pack_damage`].
    pub damage: Vec<Vec<u8>>,
    /// What the stones block has changed.
    changed: bool,
    /// Who struck it last. What comes down of it is their doing.
    by: Killer,
    /// The blows of this tick to what stands. What they broke loose comes out at
    /// its end: to find that takes a look at all of the building, and many may
    /// shoot at it at once.
    blows: Vec<Struck>,
    /// Those that came before the room knew which of its stones touch. They land
    /// as soon as it does.
    early: Vec<Early>,
}

/// A ruin at rest or not, for a room that sleeps.
#[derive(Debug, Serialize, Deserialize, Default)]
pub(super) struct SavedRuin {
    /// What players built ([`Built::records`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub built: String,
    standing: String,
    /// The sides where the next room's half of a wall is damaged, and how. Not by the
    /// seats of this room: what is built here later would move those.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    beyond: Vec<(usize, String)>,
    parted: BTreeSet<[u16; 2]>,
    /// The joints that blows have worn, here and in what is loose.
    worn: BTreeSet<([u16; 2], i16)>,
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
    /// Where the steel in a piece was cut.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cut: Vec<(u16, V3)>,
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
    pub fn new(plan: &Plan, walls: &[Sides; 2]) -> Self {
        let whole = (0..plan.seats.len() as u16).map(|seat| plan.whole(seat));
        let theirs = theirs(&walls[1]);
        let (beyond, own) = whole.partition(|p| theirs.contains(&p.seat));
        Self {
            standing: Cluster::begun(plan, own, BTreeSet::new()),
            beyond,
            walls: walls.clone(),
            built: Built::default(),
            plan: plan.clone(),
            load: Load::default(),
            settled: false,
            loose: BTreeMap::new(),
            bound: Vec::new(),
            cut: Vec::new(),
            next: 0,
            calm: 0,
            tumble: None,
            damage: vec![Vec::new(); plan.seats.len().div_ceil(PART)],
            changed: false,
            by: Killer::Nobody,
            blows: Vec::new(),
            early: Vec::new(),
        }
    }

    pub fn save(&self) -> SavedRuin {
        let loose = self.loose.values().map(|r| &r.cluster);
        let whole = theirs(&self.walls[1]).map(|seat| self.plan.whole(seat));
        let whole: Vec<_> = whole.collect();
        let own = [&self.standing.pieces[..], &whole].concat();
        // Of what players built only that is kept of which something is left.
        let first = self.built.first().unwrap_or(usize::MAX);
        let pieces = own.iter().chain(loose.clone().flat_map(|c| &c.pieces));
        let used = pieces.map(|p| p.seat).filter(|&s| usize::from(s) >= first);
        let used: BTreeSet<u16> = used.collect();
        let (records, moves) = self.built.tidy(|seat| used.contains(&seat));
        let mut plan = self.plan.clone();
        self.built.clone().learn(&mut plan, &records);
        let seat = |seat: u16| {
            let moved = moves.iter().find(|(from, _)| from.contains(&seat));
            match moved {
                Some((from, to)) => Some(to + seat - from.start),
                None => (usize::from(seat) < first).then_some(seat),
            }
        };
        let both = |[a, b]: [u16; 2]| Some([seat(a)?, seat(b)?]);
        let place = |p: &Piece| {
            Some(Piece {
                seat: seat(p.seat)?,
                ..*p
            })
        };
        let own: Vec<_> = own.iter().filter_map(place).collect();
        SavedRuin {
            built: hex(&records),
            standing: hex(&wire::pack_damage(&plan, &own).concat()),
            beyond: (0..self.walls[1].len())
                .map(|side| (side, hex(&self.wall(1, side).1)))
                .filter(|(_, damage)| !damage.is_empty())
                .collect(),
            parted: self.standing.gaps().into_iter().filter_map(both).collect(),
            worn: loose
                .chain([&self.standing])
                .flat_map(Cluster::worn)
                .filter_map(|(of, left)| Some((both(of)?, left)))
                .collect(),
            shaken: self.standing.shaken.clone(),
            cut: (self.cut.iter())
                .filter_map(|&(of, at)| Some((seat(of)?, at)))
                .collect(),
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
                    let (mut data, mut lies) = (Vec::new(), r.lies());
                    lies.pieces = lies.pieces.iter().filter_map(place).collect();
                    wire::pack_loose(&plan, &lies, &mut data);
                    let gaps = r.cluster.gaps().into_iter().filter_map(both);
                    (hex(&data), gaps.collect(), r.moving > 0)
                })
                .collect(),
        }
    }

    pub fn restore(&mut self, saved: SavedRuin) {
        self.built.learn(&mut self.plan, &unhex(&saved.built));
        let mut motion = saved.motion.into_iter();
        let all = wire::unpack_damage(&self.plan, &unhex(&saved.standing)).into_iter();
        let theirs = theirs(&self.walls[1]);
        let own = all.filter(|p| !theirs.contains(&p.seat));
        let own = own.collect();
        self.standing = Cluster::begun(&self.plan, own, saved.parted);
        for (side, damage) in saved.beyond {
            if let Some(beyond) = self.told(side, &unhex(&damage)) {
                self.beyond = beyond;
            }
        }
        self.standing.shaken = saved.shaken;
        // Of two halves of a stone the one that holds less counts: it comes last.
        let worn = saved.worn.into_iter().rev().collect();
        self.standing.wear(&worn);
        for (data, parted, moves) in saved.loose {
            let flight = if moves { motion.next() } else { None };
            for lies in wire::unpack_loose(&self.plan, &unhex(&data)) {
                let mut cluster = Cluster::of(&self.plan, lies.pieces, parted.clone());
                cluster.wear(&worn);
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
        self.cut = saved.cut;
        self.assess();
        self.bind();
        self.changed = true;
    }

    /// Whether weight or a stone still moves.
    pub fn restless(&self) -> bool {
        self.uneasy() || self.loose.values().any(|r| r.moving > 0)
    }

    /// Whether what stands may give way.
    fn uneasy(&self) -> bool {
        !self.standing.shaken.is_empty() || !self.early.is_empty()
    }

    /// The parts of which something is gone.
    pub fn parts(&self) -> impl Iterator<Item = (u32, RuinView)> + '_ {
        let told = (PART_ENTITY_BASE..).zip(&self.damage);
        let told = told.filter(|(_, damage)| !damage.is_empty());
        told.map(|(id, damage)| {
            let damage = damage.clone();
            (id, RuinView { damage })
        })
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

    /// What was built here, in parts that change one at a time.
    pub fn camps(&self) -> impl Iterator<Item = (u32, CampView)> + '_ {
        let records = self.built.records().chunks(CAMP_PART);
        (CAMP_ENTITY_BASE..).zip(records.map(|records| CampView {
            records: records.to_vec(),
        }))
    }

    /// Whether all of it is at rest and knows what it carries, so that one can tell what
    /// more it would.
    pub fn rests(&self) -> bool {
        self.settled && self.blows.is_empty() && !self.standing.waits() && !self.uneasy()
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    pub fn standing(&self) -> &Cluster {
        &self.standing
    }

    pub fn built(&self) -> &Built {
        &self.built
    }

    /// The things that lie in some boxes, and their mass (kg).
    fn among(&self, boxes: &[[V3; 2]]) -> Vec<(u32, f32)> {
        let meets = |[lo, hi]: [V3; 2]| {
            let over = |[a, b]: &[V3; 2]| (0..3).all(|k| a[k] < hi[k] && lo[k] < b[k]);
            boxes.iter().any(over)
        };
        let there = self.loose.iter().filter(|(_, r)| meets(r.bounds));
        there
            .map(|(&id, r)| (id, r.cluster.mass(&self.plan)))
            .collect()
    }

    /// Whether what lies in some boxes is too heavy to be put aside.
    pub fn blocked(&self, boxes: &[[V3; 2]]) -> bool {
        self.among(boxes).iter().any(|&(_, mass)| mass > HEAVY)
    }

    /// Somebody built what holds, in these `boxes`, or took down what stood there. `records`
    /// are all that is built now.
    pub fn change(&mut self, trial: Trial, records: &[u8], boxes: &[[V3; 2]]) {
        let plan = trial.build(&mut self.standing);
        let before = self.plan.seats.len();
        let first = self.built.learn(&mut self.plan, records);
        if let Some(first) = first.filter(|_| self.plan.seats.len() > before) {
            debug_assert!(plan == self.plan);
            if let Some(tumble) = &mut self.tumble {
                let parts = self.plan.seats.len().div_ceil(PART);
                tumble.standing.resize(parts, Shapes::new());
                tumble.stale.extend(first / PART..parts);
            }
            // They put aside what lay there.
            for (id, _) in self.among(boxes) {
                self.lose(id);
            }
        }
        self.load = Load::default();
        self.assess();
        self.changed = true;
        let there = boxes.iter().copied().fold(NOTHING, around);
        self.stir(grown(there, 0.05), |_, _| true);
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
            damage: self.damage.concat(),
            loose,
            built: self.built.records().to_vec(),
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

    /// Find what steel holds which parts together, after something came apart.
    fn bind(&mut self) {
        let plan = &self.plan;
        let steel = |p: &&Piece| {
            let seat = p.seat(plan);
            let traits = seat.material.traits();
            (seat.material == Material::Reinforced || matches!(traits.breaks, Breaks::Folds))
                && p.cells != seat.cells
                && p.mass(plan) > BIT
        };
        let mut parts: BTreeMap<u16, Vec<(Option<u32>, Piece)>> = BTreeMap::new();
        let loose = self.loose.iter();
        let loose = loose.flat_map(|(&id, r)| r.cluster.pieces.iter().map(move |p| (Some(id), p)));
        let all = self.standing.pieces.iter().map(|p| (None, p)).chain(loose);
        for (thing, piece) in all.filter(|(_, p)| steel(p)) {
            parts.entry(piece.seat).or_default().push((thing, *piece));
        }
        let apart = |a: V3, b: V3| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        // What is light hangs from something, but nothing else hangs from that: the
        // physics would shake it to pieces.
        let mut hangs = BTreeSet::new();
        let light = |id: &u32| self.loose[id].cluster.mass(plan) < LIGHT;
        let mut old = std::mem::take(&mut self.bound);
        for (&seat, parts) in parts.iter().filter(|(_, parts)| parts.len() > 1) {
            let pieces: Vec<_> = parts.iter().map(|p| p.1).collect();
            for tie in ties(plan, &pieces) {
                let ends = tie.of.map(|i| parts[i].0);
                let cut = |&(of, at): &(u16, V3)| of == seat && apart(at, tie.at) < NEAR;
                if ends[0] == ends[1] || self.cut.iter().any(cut) {
                    continue;
                }
                let small: Vec<u32> = ends.into_iter().flatten().filter(light).collect();
                if !small.iter().all(|&id| hangs.insert(id)) {
                    continue;
                }
                let same = old.iter().position(|b| {
                    b.seat == seat && b.ends == ends && apart(b.tie.at, tie.at) < 1e-3
                });
                let rope = same.and_then(|i| old.swap_remove(i).rope);
                self.bound.push(Bound {
                    seat,
                    tie,
                    ends,
                    rope,
                });
            }
        }
        // What hung from something falls.
        let wakes: BTreeSet<u32> = old.iter().flat_map(|b| b.ends).flatten().collect();
        if let Some(tumble) = &mut self.tumble {
            for rope in old.iter().filter_map(|b| b.rope) {
                tumble.world.remove_impulse_joint(rope);
            }
        }
        for id in wakes {
            self.wake(id);
        }
        self.rope();
    }

    /// Tie what is bound in the physics as well.
    fn rope(&mut self) {
        let Some(tumble) = &mut self.tumble else {
            return;
        };
        for bound in self.bound.iter_mut().filter(|b| b.rope.is_none()) {
            let slack = self.plan.seats[usize::from(bound.seat)].slack();
            bound.rope = Some(tumble.tie(bound, slack));
        }
    }

    /// Something that lay still, or hung from something, moves as it likes.
    fn wake(&mut self, id: u32) {
        let Some(rubble) = self.loose.get_mut(&id) else {
            return;
        };
        if rubble.moving == 0 {
            rubble.moving = 1;
            rubble.spot = (rubble.at, rubble.turn, 0);
            self.changed = true;
        }
        if let Some(tumble) = &mut self.tumble {
            tumble.put(&self.plan, id, rubble);
        }
    }

    /// How much more it takes to get anywhere, the longer all of them have been at
    /// it since the last one came down.
    fn weary(calm: u32) -> f32 {
        1. + (calm / TREMBLES).min(9) as f32
    }

    /// Steel that was pulled too hard slips out or tears, and a thing that lies
    /// there and is pulled comes along.
    fn strain(&mut self) {
        let Some(tumble) = &self.tumble else {
            return;
        };
        let (mut torn, mut dragged) = (Vec::new(), Vec::new());
        let much = Self::weary(self.calm);
        for bound in &self.bound {
            let pull = bound.rope.map_or(0., |rope| tumble.pull(rope));
            let key = bound.tie.at.map(f32::to_bits);
            let key = key
                .into_iter()
                .fold(u32::from(bound.seat), |k, v| game_sim::grid::hash32(k ^ v));
            let [least, most] = GRIPS;
            let grip = least + (most - least) * game_sim::grid::unit(key);
            if pull > grip * TEARS * bound.tie.area {
                torn.push((bound.seat, bound.tie.at));
            }
            // What hangs still from something hangs from it no longer once that goes.
            let ends = bound
                .ends
                .into_iter()
                .flatten()
                .map(|id| (id, &self.loose[&id]));
            let fast = |r: &Rubble| r.speed.iter().map(|v| v * v).sum::<f32>().sqrt();
            let goes = ends.clone().any(|(_, r)| fast(r) > much * KNOCK);
            let heavy = |r: &Rubble| pull > 0.5 * much * much * 9.81 * r.cluster.mass(&self.plan);
            let still = ends.filter(|(_, r)| r.moving == 0 && (goes || heavy(r)));
            dragged.extend(still.map(|(id, _)| id));
        }
        for id in dragged {
            self.wake(id);
        }
        if !torn.is_empty() {
            self.cut.extend(torn);
            self.bind();
        }
    }

    /// A blow meets bare steel close to it.
    fn sever(&mut self, at: V3, work: f32) {
        let near = |b: &&Bound| {
            let moved = b
                .ends
                .into_iter()
                .flatten()
                .next()
                .map(|id| self.loose[&id].moved());
            let ends = [Some(b.tie.at), moved.map(|f| f.place(b.tie.at))];
            ends.into_iter()
                .flatten()
                .any(|p| (0..3).map(|k| (p[k] - at[k]).powi(2)).sum::<f32>() < NEAR * NEAR)
        };
        let near: Vec<_> = self
            .bound
            .iter()
            .filter(near)
            .map(|b| (b.seat, b.tie))
            .collect();
        let before = self.cut.len();
        for (seat, tie) in near {
            if self.roll() < work / (CUTS * tie.area) {
                self.cut.push((seat, tie.at));
            }
        }
        if self.cut.len() > before {
            self.bind();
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
    fn shed(&mut self) {
        let blows = std::mem::take(&mut self.blows);
        let fell = self.standing.shed(true).into_iter();
        for cluster in fell.flat_map(|c| c.flake(&self.plan)).collect::<Vec<_>>() {
            self.calm = 0;
            let c = center(&self.plan, &cluster.pieces);
            // The closest blow has brought it down.
            let near = |a: &&Struck, b: &&Struck| apart(a.at, c).total_cmp(&apart(b.at, c));
            let struck = blows.iter().min_by(near);
            let mut speed = struck.map_or([0.; 3], |s| (s.throws)(c, cluster.mass(&self.plan)));
            let by = struck.map_or(&self.by, |s| &s.by).clone();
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
                by,
                ..Rubble::new(&self.plan, cluster, speed, spin)
            });
        }
        if self.assess() {
            self.bind();
        }
    }

    /// All that stands in the way.
    pub fn stands(&self) -> Vec<Piece> {
        [&self.standing.pieces[..], &self.beyond].concat()
    }

    /// Find out what is damaged now, and whether that has changed.
    fn assess(&mut self) -> bool {
        let damage = wire::pack_damage(&self.plan, &self.stands());
        let before = std::mem::replace(&mut self.damage, damage);
        for (part, (was, is)) in before.iter().zip(&self.damage).enumerate() {
            if let (true, Some(tumble)) = (was != is, &mut self.tumble) {
                tumble.stale.insert(part);
            }
        }
        let changed = before != self.damage;
        self.changed |= changed;
        changed
    }

    /// The damage to a half of the walls on a side, its own (0) or the other one: how
    /// many voxels are gone, and the bytes of [`wire::pack_damage`].
    pub fn wall(&self, half: usize, side: usize) -> (u32, Vec<u8>) {
        let seats = &self.walls[half][side];
        let wall = self.plan.only(seats.seats());
        let whole = (0..wall.seats.len() as u16).map(|seat| wall.whole(seat));
        let left = part(&self.stands(), seats);
        let gone = voxels(whole) - voxels(left.iter().copied());
        (gone, wire::pack_damage(&wall, &left).concat())
    }

    /// What stands of the next rooms' halves if the damage to the one on a side is news.
    fn told(&self, side: usize, damage: &[u8]) -> Option<Vec<Piece>> {
        let seats = self.walls[1].get(side)?;
        let left = wire::unpack_damage(&self.plan.only(seats.seats()), damage);
        less(&self.beyond, seats, &left)
    }

    /// The room on a side tells of its half of the walls there.
    pub fn hear(&mut self, side: usize, damage: &[u8]) {
        let Some(beyond) = self.told(side, damage) else {
            return;
        };
        // What lay on that falls.
        let still = Frame::level([0.; 3]);
        let seats = &self.walls[1][side];
        let had = self.beyond.iter().filter(|p| seats.contains(p.seat));
        let lost = had.filter(|p| !beyond.contains(p));
        let boxes = lost.flat_map(|p| p.boxes(&self.plan, &still));
        let there = boxes.fold(NOTHING, around);
        self.beyond = beyond;
        self.assess();
        self.stir(grown(there, 0.05), |_, _| true);
    }

    /// A strike or a bumper lands on something solid. `force` is its damage to a body
    /// next to that of a plain blow.
    pub fn blow(&mut self, by: Killer, at: V3, way: V3, force: f32) {
        self.by = by;
        self.hit(at, way, SWING.map(|v| v * force));
    }

    #[cfg(test)]
    fn swing(&mut self, by: Killer, solids: &Colliders, strike: Strike, force: f32) {
        if let Some(landing) = game_sim::mobpit::ruin::lands(solids, strike) {
            self.blow(by, landing.hit.point, landing.way, force);
        }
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
    pub fn shot(&mut self, by: Killer, from: V3, to: V3, force: [f32; 2]) {
        let way: V3 = std::array::from_fn(|k| to[k] - from[k]);
        let far = way.iter().map(|v| v * v).sum::<f32>().sqrt();
        if far > 1e-3 {
            self.by = by;
            self.hit(to, way.map(|v| v / far), force);
        }
    }

    /// A charge goes off at a point of the room, with so many times the `power` of
    /// the smallest one.
    pub(super) fn blast(&mut self, by: Killer, at: V3, power: f32) {
        if self.standing.waits() {
            let later = move |ruin: &mut Self| ruin.blast(by, at, power);
            self.early.push(Box::new(later));
            return;
        }
        self.by = by;
        let key = (self.roll() * 1e9) as u32;
        let [work, push] = CHARGE.map(|v| v * power);
        let burst = Arc::new(Burst::new(&self.plan, at, &self.standing.pieces));
        let shield = burst.clone();
        // Away from it, and up.
        let thrown = move |p: V3| -> V3 {
            let off = [p[0] - at[0], p[1] - at[1], (p[2] - at[2]).max(0.) + 0.3];
            let far = off.iter().map(|v| v * v).sum::<f32>().sqrt().max(0.3);
            off.map(|v| push * v / far / (far + shield.shade(p)).powi(2))
        };
        let [lo, hi] = grown([at; 2], reach(power));
        let near = |r: &Rubble| (0..3).all(|k| (lo[k]..hi[k]).contains(&r.at[k]));
        let lying = self.loose.iter().filter(|(_, r)| near(r));
        for id in lying.map(|(&id, _)| id).collect::<Vec<_>>() {
            let mut rubble = self.loose.remove(&id).expect("it is loose");
            let moved = rubble.moved();
            let blow = Blow {
                at: moved.find(at),
                work,
            };
            rubble.by = self.by.clone();
            let shade = |p| burst.shade(moved.place(p));
            rubble.cluster.blast(&self.plan, blow, shade, key);
            let push = thrown(rubble.at);
            self.scatter(id, rubble, push);
        }
        let shade = |p| burst.shade(p);
        self.standing
            .blast(&self.plan, Blow { at, work }, shade, key);
        let throws = move |c, mass: f32| thrown(c).map(|v| (v / mass).clamp(-FASTEST, FASTEST));
        self.blows.push(Struck {
            at,
            by: self.by.clone(),
            throws: Box::new(throws),
        });
    }

    /// A player walks against something. A loose stone gives, if it is not too
    /// heavy, so that rubble does not close a way that was hewn.
    pub fn shove(&mut self, solids: &Colliders, at: V3, face: f32) {
        let (s, c) = face.sin_cos();
        let way = [c, s, 0.];
        // All that they touch is around there.
        let middle = [at[0] + 0.3 * c, at[1] + 0.3 * s, at[2] + 0.95];
        let mut near = None;
        for up in [0.45, 0.65, 0.85, 1.05, 1.25, 1.45] {
            for side in [0., 0.25, -0.25] {
                let from = [at[0] - s * side, at[1] + c * side, at[2] + up];
                let ray = Ray::new(from, way, 0.6).mask(LAYER_PIECE | LAYER_SOFT);
                let Some(hit) = solids.raycast(&ray) else {
                    continue;
                };
                // What is thin gives way where it is broken.
                let near_by = || self.standing.near(&self.plan, middle, 0.7);
                let pieces = near.get_or_insert_with(near_by);
                if let Some((_, piece)) = closest(&self.plan, pieces, hit.point, 0.06) {
                    let breaks = piece.seat(&self.plan).breaks();
                    let thin =
                        matches!(breaks, Breaks::Crumbles | Breaks::Flakes | Breaks::Shatters);
                    if thin && piece != self.plan.whole(piece.seat) {
                        self.hit(hit.point, way, [LEAN, 0.]);
                        near = None;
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
        if self.standing.waits() {
            let by = self.by.clone();
            self.early.push(Box::new(move |ruin| {
                ruin.by = by;
                ruin.hit(at, way, [work, push]);
            }));
            return;
        }
        let key = (self.roll() * 1e9) as u32;
        self.stir(grown([at; 2], 0.4), |_, _| true);
        self.sever(at, work);
        // What stops a blow is a box around what is left of a stone. Where
        // that is hollow the stone is further away.
        let near = self.standing.near(&self.plan, at, AROUND);
        let find = |p, far| Some(closest(&self.plan, &near, p, far)?.0);
        let (mut standing, mut lying) = (None, None);
        for far in [0.06, 0.3] {
            standing = find(at, far);
            lying = self.lying_at(at, far);
            if standing.is_some() || lying.is_some() {
                break;
            }
        }
        if standing.is_none() && lying.is_none() {
            // Further still where a long one is hollow. Then it is whose box
            // that is, or nobody could ever break it.
            let any = |boxes: Vec<_>| boxes.into_iter().any(|b| holds(grown(b, 0.01), at));
            let still = Frame::level([0.; 3]);
            let boxed = near.iter().find(|(_, p)| any(p.boxes(&self.plan, &still)));
            standing = boxed.map(|&(place, _)| place);
            let mut loose = self.loose.iter();
            let boxed = |r: &Rubble| r.near(at, 0.01) && any(r.lies().boxes(&self.plan));
            lying = loose.find(|(_, r)| boxed(r)).map(|(&id, _)| id);
        }
        // With stones behind it a stone springs back out of its place, straight
        // away from the face that was hit so that it does not jam.
        let behind: V3 = std::array::from_fn(|k| at[k] + 0.42 * way[k]);
        let backed = find(behind, 0.02).is_some() || self.lying_at(behind, 0.02).is_some();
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
            let throws = move |c, mass: f32| {
                let near = (1.4 - apart(c, at) / 0.6).clamp(0., 1.);
                way.map(|v| v * (push / mass).min(fastest) * near)
            };
            self.blows.push(Struck {
                at,
                by: self.by.clone(),
                throws: Box::new(throws),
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
            let there = || r.cluster.piece_at(&self.plan, r.moved().find(at), far);
            r.near(at, far) && there().is_some()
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
        self.bind();
        self.changed = true;
    }

    /// One tick: weight finds its way, and loose stones move. Those that come
    /// down on somebody are what it returns.
    pub fn advance(&mut self, floor: &Colliders, bodies: &[Body]) -> Vec<Fall> {
        if !self.blows.is_empty() {
            self.shed();
        }
        let moving = self.loose.values().filter(|r| r.moving > 0).count();
        let hurry = moving < FEW && self.uneasy();
        for _ in 0..if hurry { GOES } else { 1 } {
            // Before all of it is in balance once, the search near a hit would put
            // too much on what is there.
            if self.standing.waits() {
                if self.standing.join(&self.plan, SPOTS) {
                    for blow in std::mem::take(&mut self.early) {
                        blow(self);
                    }
                    // It may have been saved between a blow and the end of its tick.
                    self.shed();
                }
            } else if !self.settled {
                self.settled = self.load.settle(&self.plan, &mut self.standing);
            } else if !self.standing.shaken.is_empty() {
                let broken = self.load.part(&self.plan, &mut self.standing);
                if broken.is_some_and(|n| n > 0) {
                    self.shed();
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
        let parts = self.damage.len();
        let tumble = self.tumble.get_or_insert_with(|| Tumble::new(floor, parts));
        // Little by little, so that nobody waits when something falls.
        let moves = self.loose.values().filter(|r| r.moving > 0);
        let there = moves.fold(NOTHING, |all, r| around(all, r.bounds));
        let stands = [&self.standing.pieces[..], &self.beyond].concat();
        tumble.stand(&self.plan, &stands, grown(there, CLOSE));
        if new {
            for (&id, rubble) in &self.loose {
                tumble.put(&self.plan, id, rubble);
            }
            self.rope();
        }
        if still {
            return Vec::new();
        }
        // What is too much has not to move first.
        self.crumble();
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
            let much = Self::weary(rubble.moving.max(self.calm));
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
        // Steel takes the swing of what hangs from it, and bends no further in the
        // end.
        let much = Self::weary(self.calm);
        for id in self.bound.iter().flat_map(|b| b.ends).flatten() {
            let body = &mut tumble.world.bodies[tumble.bodies[&id].0];
            body.set_angular_damping(ROLLING * much);
            body.set_linear_damping(body.linear_damping().max(2. * (much - 1.)));
        }
        self.strain();
        for (reach, above, heavy) in stirs {
            self.stir(reach, |plan, r| {
                above.is_some_and(|z| r.at[2] > z) || r.cluster.mass(plan) < heavy
            });
        }
        for (id, work) in broken {
            if work.is_infinite() {
                // It fell out of the world.
                self.lose(id);
                continue;
            }
            let key = (self.roll() * 1e9) as u32;
            let Some(point) = self.tumble.as_ref().and_then(|t| t.pressed(id)) else {
                continue;
            };
            let Some(mut rubble) = self.loose.remove(&id) else {
                continue;
            };
            let (at, before) = (rubble.moved().find(point), rubble.cluster.pieces.clone());
            if let Some(place) = rubble.cluster.piece_at(&self.plan, at, 0.5) {
                let blow = Blow { at, work };
                rubble.cluster.fall(&self.plan, place, blow, key);
            }
            // Broken only if something of it came apart.
            let parted = !rubble.cluster.clone().shed(false).is_empty();
            if parted || rubble.cluster.pieces != before {
                self.scatter(id, rubble, [0.; 3]);
            } else {
                self.loose.insert(id, rubble);
            }
        }
        let hangs: BTreeSet<_> = self.bound.iter().flat_map(|b| b.ends).flatten().collect();
        let swings = (SWINGS as f32 / Self::weary(self.calm)) as u32;
        let late: Vec<u32> = self
            .loose
            .iter()
            .filter(|(id, r)| {
                let sleeps = |t: &Tumble| t.body(**id).is_sleeping();
                r.moving > if hangs.contains(id) { swings } else { RESTLESS }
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
        // Steel that it hangs from carries it as well.
        let held = self.bound.iter().filter(|b| b.ends.contains(&Some(id)));
        let held = held.filter_map(|b| {
            let piece = rubble.cluster.piece_at(&self.plan, b.tie.at, 0.5)?;
            Some((piece as u16, b.tie.at))
        });
        let on: Vec<_> = on.chain(held).collect();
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
                self.lose(id);
                self.changed = true;
            }
        }
    }

    /// Something is gone for good.
    fn lose(&mut self, id: u32) {
        self.loose.remove(&id);
        if let Some(tumble) = &mut self.tumble {
            tumble.remove(id);
        }
        if self.bound.iter().any(|b| b.ends.contains(&Some(id))) {
            self.bind();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::{Collider, Heightfield};
    use distributed_game::{
        ClientId, GameInput, HostConfig, ManualClock, Role, TicketClaims, ZoneHost,
    };
    use distributed_game_world::masonry::{
        cottage::{cottage, LATTICES},
        wall::wall,
        Building, Cells, House, Material, Seat, Village,
    };
    use game_sim::mobpit::boundary::Side;
    use std::{
        cmp::Ordering,
        sync::Arc,
        time::{Duration, Instant},
    };

    fn floor() -> Colliders {
        // A slope along y tells whether the physics has it the right way.
        let ground = Heightfield::new([-20., -20.], 0.5, 81, 81, |_, y| 0.05 * y);
        Colliders::new().with_terrain(ground, 1)
    }

    fn ruin() -> Ruin {
        alone(&wall(4, [120, 41], Frame::level([-4.2, -0.28, -0.2])))
    }

    /// A blow, alone in its tick.
    fn strike(ruin: &mut Ruin, at: V3, way: V3, force: [f32; 2]) {
        ruin.hit(at, way, force);
        ruin.shed();
    }

    /// A building in a room that has no walls of stones around it.
    fn alone(plan: &Plan) -> Ruin {
        let end = plan.seats.len() as u16;
        let none = || Side {
            walls: end..end,
            gate: end..end,
        };
        let walls = std::array::from_fn(|_| std::array::from_fn(|_| none()));
        let mut ruin = Ruin::new(plan, &walls);
        ruin.standing.join(plan, usize::MAX);
        ruin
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
        assert!(!ruin.restless() && ruin.damage.concat().is_empty() && ruin.views().count() == 0);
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
        ruin.blast(Killer::Nobody, [1.5, -0.6, 0.1], 1.);
        ruin.shed();
        // Nobody stood on the side that it went off on.
        assert!(ruin.loose.len() > 10 && ruin.loose.values().all(|r| r.speed[1] > -1.));
        assert!(ruin.loose.values().any(|r| r.speed[1] > 2.));
        settle(&mut ruin);
        assert!(whole(&ruin, 0. ..0.5) < near / 2, "{near}");
        assert!(whole(&ruin, 2.5..9.) > far * 9 / 10, "{far}");
        // Another one throws what lies there.
        let before: Vec<_> = ruin.loose.values().map(|r| r.at).collect();
        ruin.blast(Killer::Nobody, [1.5, 0.2, 0.1], 1.);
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

    /// Or a podium flies away as a whole, and nothing lies where it stood.
    #[test]
    fn stones_shield_those_behind_them_and_a_heap_is_left() {
        use distributed_game_world::{
            masonry::{Steps, StepsKind},
            settlement::Region,
        };
        for (kind, size) in [
            (StepsKind::Podium, [2700, 2700, 800]),
            (StepsKind::Flight, [3000, 6400, 2100]),
        ] {
            let steps = Steps {
                region: Region::Meadow,
                size,
                kind,
            };
            let plan = steps.plan(7, Frame::level([0., 0., -0.25]));
            let mut ruin = alone(&plan);
            while !ruin.settled {
                ruin.advance(&flat(), &[]);
            }
            let whole = ruin.standing.mass(&plan);
            let at = [1.35, -0.1, 0.3];
            ruin.blast(Killer::Nobody, at, 40.);
            settle(&mut ruin);
            let left = ruin.standing.mass(&plan);
            let near = |r: &&Rubble| apart(r.at, at) < 4.;
            let near = ruin.loose.values().filter(near);
            let heap: f32 = near.map(|r| r.cluster.mass(&plan)).sum();
            println!("{kind:?}: {left} of {whole} kg stand, {heap} kg lie there");
            assert!((0.4..0.95).contains(&(left / whole)));
            assert!(heap > 0.3 * (whole - left));
            let y = |p: &Piece| p.center(&plan)[1];
            let back = |p: &&Piece| y(p) > 1e-3 * f32::from(size[1]) - 0.7;
            let back = ruin.standing.pieces.iter().filter(back).count();
            assert!(back > 0, "nothing stands at the back");
        }
    }

    /// Or a crowd that shoots at a building stalls its room.
    #[test]
    fn all_blows_of_a_tick_take_one_look_at_the_building() {
        let mut ruin = ruin();
        for i in 0..20 {
            let x = [0., 3.][i % 2];
            ruin.shot(
                Killer::Here(PlayerId(i as u32 % 2)),
                [x, -2., 1.],
                [x, -0.28, 1.],
                LASER,
            );
        }
        assert!(ruin.loose.is_empty() && ruin.damage.concat().is_empty());
        ruin.shed();
        assert!(ruin.blows.is_empty() && !ruin.damage.concat().is_empty());
        // Each stone fell for who shot at that end.
        let by = |end: u32| {
            let at = |r: &&Rubble| u32::from(r.center[0] > 1.5) == end;
            let all: Vec<_> = ruin.loose.values().filter(at).map(|r| &r.by).collect();
            let theirs = |by: &&&Killer| matches!(by, Killer::Here(PlayerId(id)) if *id == end);
            (all.iter().filter(theirs).count(), all.len())
        };
        for (theirs, all) in [by(0), by(1)] {
            assert!(all > 0 && theirs == all, "{theirs} of {all}");
        }
    }

    /// Or thirty people who miss a building cost its room as much as thirty who
    /// hit it.
    #[test]
    fn who_misses_or_leans_takes_one_look_at_the_building() {
        let [w, d] = Building::Shop.size();
        let plan = Building::Shop.plan(5, Frame::level([-0.5 * w, -0.5 * d, 0.]));
        let mut ruin = alone(&plan);
        let least = |f: &mut dyn FnMut()| {
            let took = |_| {
                let start = Instant::now();
                f();
                start.elapsed()
            };
            (0..30).map(took).min().unwrap()
        };
        let shop = ruin.standing.clone();
        let look = least(&mut || assert_eq!(shop.piece_at(&plan, [9.; 3], 0.3), None));
        let miss = least(&mut || ruin.shot(Killer::Nobody, [18., 18., 1.], [17., 17., 0.1], LASER));
        assert!(miss < 5 * look, "a miss: {miss:?}, a look: {look:?}");
        assert!(ruin.blows.is_empty());

        // A plain box where its front is, since rays take long as well.
        let boxes = plan.seats.iter().map(|s| plan.box_of(s));
        let [lo, hi] = boxes.min_by(|a, b| a[0][1].total_cmp(&b[0][1])).unwrap();
        let [x, y] = [0.5 * (lo[0] + hi[0]), lo[1]];
        let front = Collider::aabb([x - 1., y], [x + 1., y + 1.], 3.).on_layers(LAYER_PIECE);
        let solids = Colliders::new().with(front);
        let face = std::f32::consts::FRAC_PI_2;
        let lean = least(&mut || ruin.shove(&solids, [x, y - 0.4, 0.1], face));
        println!("a look: {look:?}, a miss: {miss:?}, to lean: {lean:?}");
        assert!(lean < 5 * look, "to lean: {lean:?}, a look: {look:?}");
    }

    /// And finds there what it would find in all of it.
    #[test]
    fn a_blow_finds_all_that_is_near() {
        for what in [Building::House(House::PLAIN), Building::Cottage] {
            let [w, d] = what.size();
            let plan = what.plan(5, Frame::level([0.; 3]));
            let all = plan.built();
            let still = Frame::level([0.; 3]);
            let mut found = 0;
            for i in 0..400_u32 {
                let r = |k| game_sim::grid::unit(game_sim::grid::hash32(3 * i + k));
                let at = [w * r(0), d * r(1), 4. * r(2)];
                let near = all.near(&plan, at, AROUND);
                let here = closest(&plan, &near, at, 0.3);
                let place = all.piece_at(&plan, at, 0.3);
                assert_eq!(here.map(|(place, _)| place), place);
                found += usize::from(place.is_some());
                for (place, piece) in all.pieces.iter().enumerate() {
                    let mut boxes = piece.boxes(&plan, &still).into_iter();
                    if boxes.any(|b| holds(grown(b, 0.01), at)) {
                        assert!(near.iter().any(|n| n.0 == place), "{at:?} {piece:?}");
                    }
                }
            }
            assert!(found > 40, "{found}");
        }
    }

    #[test]
    fn stones_come_out_and_lie_on_the_ground() {
        let mut ruin = ruin();
        let mut swings = 0;
        while ruin.loose.len() < 5 {
            swings += 1;
            assert!(swings < 40);
            strike(&mut ruin, [2., -0.28, 1.], [0., 1., 0.], SWING);
            settle(&mut ruin);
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
            strike(&mut ruin, [3.8, -0.28, 1.8], [0., 1., 0.], LASER);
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
            let mut ruin = alone(&plan);
            ruin.standing = Cluster::of(&plan, vec![piece], BTreeSet::new());
            for _ in 0..2 {
                strike(&mut ruin, front, [0., 1., 0.], SWING);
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
                strike(&mut ruin, [x, y, z], [0., 1., 0.], SWING);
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
            strike(
                &mut ruin,
                [1. + 0.05 * i as f32, -0.28, 0.9],
                [0., 1., 0.],
                LASER,
            );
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
    fn a_sleep_heals_no_joint() {
        let mut ruin = ruin();
        // Leaves some 25 lumps with worn joints. How many exactly depends on
        // how the machine rounds sines.
        ruin.blast(Killer::Nobody, [2.5, -1.6, 0.1], 2.);
        settle(&mut ruin);
        let worn = |r: &Ruin| r.save().worn.into_iter().rev().collect::<BTreeMap<_, _>>();
        let before = worn(&ruin);
        let chunks = ruin.loose.values().filter(|r| r.cluster.worn().count() > 0);
        assert!(ruin.standing.worn().count() > 20 && chunks.count() > 0);
        assert!(before.values().any(|&left| left < 0), "one half shoved off");
        for _ in 0..3 {
            let text = serde_json::to_string(&ruin.save()).unwrap();
            ruin = self::ruin();
            ruin.restore(serde_json::from_str(&text).unwrap());
        }
        assert_eq!(worn(&ruin), before);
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
        again.standing.join(&ruin.plan, usize::MAX);
        assert_eq!(again.standing.joints.len(), held);
    }

    /// Nobody stays long in some rooms.
    #[test]
    fn a_room_that_sleeps_before_it_knows_its_joints_forgets_nothing() {
        let mut ruin = ruin();
        ruin.blast(Killer::Nobody, [0.1, -0.6, 0.4], 1.);
        settle(&mut ruin);
        let text = |ruin: &Ruin| serde_json::to_string(&ruin.save()).unwrap();
        let known = text(&ruin);
        let mut again = self::ruin();
        again.restore(serde_json::from_str(&known).unwrap());
        for _ in 0..2 {
            assert!(again.standing.waits());
            assert_eq!(text(&again), known);
            again.standing.join(&ruin.plan, 1000);
        }
        settle(&mut again);
        while again.standing.waits() {
            again.advance(&floor(), &[]);
        }
        assert_eq!(text(&again), known);
        // And one that was saved in the middle of a blow goes on with that.
        ruin.blast(Killer::Nobody, [0.1, -0.6, 0.4], 40.);
        let stood = ruin.standing.pieces.len();
        again = self::ruin();
        again.restore(ruin.save());
        settle(&mut again);
        assert!(again.standing.pieces.len() < stood && !again.loose.is_empty());
    }

    #[test]
    fn blows_that_come_too_early_land_once_the_joints_are_known() {
        let mut ruin = self::ruin();
        ruin.restore(SavedRuin::default());
        let whole = ruin.standing.pieces.len();
        for x in [-2., 0.1] {
            ruin.shot(
                Killer::Here(PlayerId(7)),
                [x, -3., 0.9],
                [x, -0.28, 0.9],
                LASER,
            );
        }
        ruin.blast(Killer::Here(PlayerId(8)), [2., -0.6, 0.4], 40.);
        assert!(ruin.restless() && ruin.early.len() == 3);
        assert!(ruin.loose.is_empty() && ruin.damage.concat().is_empty());
        let mut ticks = 0;
        while ruin.standing.waits() {
            assert!(ruin.loose.is_empty());
            ruin.advance(&floor(), &[]);
            ticks += 1;
        }
        assert!(ticks < 30 && ruin.early.is_empty(), "{ticks}");
        assert!(ruin.standing.pieces.len() < whole && !ruin.loose.is_empty());
        let near = |r: &&Rubble| apart(r.at, [2., -0.6, 0.4]) < 1.;
        let thrown: Vec<_> = ruin.loose.values().filter(near).collect();
        assert!(!thrown.is_empty());
        let who = |r: &&Rubble| matches!(r.by, Killer::Here(PlayerId(8)));
        assert!(thrown.iter().all(who));
    }

    #[test]
    fn the_physics_has_all_that_is_close_to_what_moves_and_the_rest_soon() {
        let plan = Building::Castle.plan(5, Frame::level([0.; 3]));
        let mut ruin = alone(&plan);
        let of = |p: &Piece| plan.box_of(p.seat(&plan));
        let low = ruin
            .standing
            .pieces
            .iter()
            .min_by(|a, b| of(a)[0][0].total_cmp(&of(b)[0][0]));
        let [lo, hi] = of(low.expect("a stone"));
        let at = [lo[0] - 0.3, 0.5 * (lo[1] + hi[1]), hi[2]];
        ruin.blast(Killer::Nobody, at, 4.);
        let mut ticks = 0;
        loop {
            let moving = |r: &&Rubble| r.moving > 0;
            let before: Vec<_> = ruin
                .loose
                .values()
                .filter(moving)
                .map(|r| r.bounds)
                .collect();
            ruin.advance(&floor(), &[]);
            let tumble = ruin.tumble.as_ref().expect("something fell");
            for piece in &ruin.standing.pieces {
                let [lo, hi] = of(piece);
                let meets = |b: &[V3; 2]| (0..3).all(|k| lo[k] < b[1][k] && b[0][k] < hi[k]);
                if tumble.stale.contains(&(usize::from(piece.seat) / PART)) {
                    assert!(!before.iter().any(meets));
                }
            }
            if ticks == 0 {
                assert!(tumble.stale.len() > 9, "{}", tumble.stale.len());
            }
            ticks += 1;
            if tumble.stale.is_empty() {
                break;
            }
        }
        assert!(ticks < 60, "{ticks}");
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
            let mut ruin = alone(&plan);
            let stays = |p: &Piece| !out(plan.frames[0].find(p.center(&plan)));
            let whole = std::mem::take(&mut ruin.standing.pieces);
            let (stay, gone): (Vec<_>, Vec<_>) = whole.into_iter().partition(stays);
            ruin.standing = Cluster::of(&plan, stay, BTreeSet::new());
            ruin.standing.shaken = gone.iter().map(|p| p.center(&plan)).collect();
            ruin.shed();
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
        let mut ruin = alone(&cottage(3, Frame::level([-3., -2., 0.])));
        // Someone shoots the front wall to pieces.
        for shot in 0..90 {
            let [x, z] = [0.618, 0.7549].map(|v| (shot as f32 * v).fract());
            let at = |y| [-2.8 + 6. * x, y, 0.4 + 1.6 * z];
            let hit = (0..60).map(|i| at(-2.4 + 0.05 * i as f32)).find(|&p| {
                ruin.standing.piece_at(&ruin.plan, p, 0.06).is_some()
                    || ruin.lying_at(p, 0.02).is_some()
            });
            if let Some(at) = hit {
                strike(&mut ruin, at, [0., 1., 0.], LASER);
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
        let mut ruin = alone(&plan);
        let plaster = |p: &Piece| p.seat(&plan).breaks() == Breaks::Flakes;
        let sheet = plan.built().pieces.into_iter().find(plaster);
        ruin.blast(
            Killer::Nobody,
            sheet.expect("it is lined").center(&plan),
            1.,
        );
        ruin.shed();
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
            let mut ruin = alone(&plan);
            settle(&mut ruin);
            let [x, y, z] = sheet.center(&plan);
            for [along, up] in [[-0.2, 0.3], [0.1, 0.1], [0., -0.3], [0.3, 0.4], [0.2, -0.2]] {
                strike(
                    &mut ruin,
                    [x + 0.005, y + along, z + up],
                    [-1., 0., 0.],
                    LASER,
                );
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

    /// A room that just woke knows nothing of its balance yet, nor what weighs on
    /// a stone.
    #[test]
    fn a_blow_right_after_it_woke_costs_a_building_little_more() {
        let plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
        let parted = |calm: usize| {
            let mut ruin = alone(&plan);
            let whole = ruin.standing.joints.len();
            for _ in 0..calm {
                ruin.advance(&flat(), &[]);
            }
            strike(&mut ruin, [6.4, 1.2, 1.5], [-1., 0., 0.], LASER);
            settle(&mut ruin);
            whole - ruin.standing.joints.len()
        };
        let [woken, calm] = [0, 100].map(parted);
        assert!((1..10).contains(&calm), "{calm}");
        assert!((calm..25).contains(&woken), "{woken} {calm}");
    }

    #[test]
    fn a_large_ruin_lies_still_before_long() {
        // The columns of a workshop were cast in one, as high as its beams.
        let all = [
            (Building::Temple, 1.2),
            (Building::Castle, 1.2),
            (Building::Workshop, 3.),
        ];
        for (what, high) in all {
            let [w, d] = what.size();
            let plan = what.plan(5, Frame::level([-0.5 * w, -0.5 * d, 0.]));
            let mut ruin = alone(&plan);
            let gone = |p: &Piece| {
                let [x, y, z] = p.center(&plan);
                x < 0. && y < 0.1 * d && (0.2..high).contains(&z)
            };
            let pieces = std::mem::take(&mut ruin.standing).pieces;
            let (gone, left): (Vec<_>, Vec<_>) = pieces.into_iter().partition(gone);
            assert!(gone.len() > 90, "{what:?} {}", gone.len());
            ruin.standing = Cluster::of(&plan, left, BTreeSet::new());
            ruin.standing.shaken = gone.iter().map(|p| p.center(&plan)).collect();
            ruin.shed();
            let (all, mut ticks, mut most) = (ruin.standing.pieces.len(), 0, 0);
            while ruin.restless() {
                ruin.advance(&flat(), &[]);
                let moving = ruin.loose.values().filter(|r| r.moving > 0).count();
                (ticks, most) = (ticks + 1, most.max(moving));
                // Any change to the physics lets it fall another way: 48
                // castles took from 19 to 34 seconds.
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

    /// Nobody takes down a temple with a shotgun. That takes large bombs.
    #[test]
    fn stone_stands_up_to_all_that_a_hand_holds() {
        for (what, from, to) in [
            // A column of its flank, the wall beside a gate, and a large wall.
            (Building::Temple, [2.6, -7., 1.6], [2.9, 0., 2.4]),
            (Building::Castle, [15., -4., 1.6], [13.2, 2., 1.6]),
            (Building::Castle, [6., -4., 1.6], [6., 2., 1.6]),
        ] {
            let plan = what.plan(5, Frame::level([0.; 3]));
            let mut ruin = alone(&plan);
            let whole = ruin.standing.mass(&plan);
            while !ruin.settled {
                ruin.advance(&flat(), &[]);
            }
            let mut left = |blows: usize, hit: &mut dyn FnMut(&mut Ruin, V3)| {
                for _ in 0..blows {
                    let aim = std::array::from_fn(|k| to[k] - from[k] + 0.3 * (ruin.roll() - 0.5));
                    let ray = Ray::new(from, aim, 40.).mask(LAYER_PIECE);
                    let at = solids(&mut ruin).raycast(&ray).expect("it stands").point;
                    hit(&mut ruin, at);
                    for _ in 0..450 {
                        ruin.advance(&flat(), &[]);
                        if !ruin.restless() {
                            break;
                        }
                    }
                }
                ruin.standing.mass(&plan) / whole
            };
            let pellets = left(6, &mut |ruin, at| {
                for i in 0..8 {
                    let at = [at[0] + 0.04 * (i as f32 - 3.5), at[1], at[2]];
                    ruin.shot(Killer::Nobody, from, at, ROUND.map(|v| 17. * v));
                }
            });
            let laser = left(12, &mut |ruin, at| {
                ruin.shot(Killer::Nobody, from, at, LASER);
            });
            let charge = left(1, &mut |ruin, at| ruin.blast(Killer::Nobody, at, 1.));
            let bombs = left(3, &mut |ruin, at| ruin.blast(Killer::Nobody, at, 40.));
            println!("{what:?}: {pellets:.4}, {laser:.4}, {charge:.4}, {bombs:.4}");
            assert!(pellets > 0.9999, "pellets left {pellets} of the {what:?}");
            assert!(laser > 0.999, "a laser left {laser} of the {what:?}");
            assert!(charge > 0.98, "a charge left {charge} of the {what:?}");
            assert!(bombs < 0.96, "bombs left {bombs} of the {what:?}");
        }
    }

    /// Not even those of the slimmest, on which nothing weighs. A demolition charge
    /// levels all of it.
    #[test]
    fn pellets_do_not_shift_the_drums_of_a_pillar_or_a_pedestal() {
        use distributed_game_world::settlement::{Recipe, Region};
        let settled = |plan: &Plan| {
            let mut ruin = alone(plan);
            while !ruin.settled {
                ruin.advance(&flat(), &[]);
            }
            ruin
        };
        for (what, radius) in [(Recipe::Column, 0.8), (Recipe::Altar, 0.6)] {
            let slim = Village::on(what, Region::Meadow, radius).expect("it has room");
            let slim = Building::Village(slim);
            let middle = 0.5 * slim.size()[0];
            let mut hits = 0;
            for key in 0..6 {
                let plan = slim.plan(key, Frame::level([0.; 3]));
                let mut ruin = settled(&plan);
                let whole = ruin.standing.mass(&plan);
                for up in [0.8, 1.4, 2., 2.6, 3.2, 3.9] {
                    let from = [middle, -4., up];
                    let ray = Ray::new(from, [0., 1., 0.], 9.).mask(LAYER_PIECE);
                    let Some(hit) = solids(&mut ruin).raycast(&ray) else {
                        continue;
                    };
                    for _ in 0..80 {
                        ruin.shot(Killer::Nobody, from, hit.point, ROUND.map(|v| 17. * v));
                    }
                    ruin.advance(&flat(), &[]);
                    hits += 1;
                }
                let left = ruin.standing.mass(&plan) / whole;
                assert!(
                    left > 0.99,
                    "ten blasts at each height left {left} of {what:?}"
                );
                let mut ruin = settled(&plan);
                ruin.blast(Killer::Nobody, [middle, -1., 0.3], 40.);
                for _ in 0..300 {
                    ruin.advance(&flat(), &[]);
                }
                let left = ruin.standing.mass(&plan) / whole;
                assert!(left < 0.1, "a charge left {left} of {what:?}");
            }
            assert!(hits > 15, "{hits}");
        }
    }

    /// A beam on a pillar, broken where it leaves that.
    #[test]
    fn a_lump_hangs_from_its_bars_until_they_are_cut() {
        let mut plan = Plan::new(Frame::level([0.; 3]));
        let mut add = |at, size, material| plan.seats.push(Seat::new(at, size, material));
        add([0, 0, 2000], [2400, 300, 300], Material::Reinforced);
        add([0, 0, 0], [800, 300, 2000], Material::Concrete);
        let [stays, falls] = [Ordering::Greater, Ordering::Less].map(|side| {
            let mut part = plan.whole(0);
            let seat = &plan.seats[0];
            let gone = (0..seat.volume()).filter(|&i| 9.cmp(&seat.voxel(i)[0]) != side);
            gone.for_each(|i| part.cells.take(i));
            part
        });
        let mut ruin = alone(&plan);
        ruin.standing = Cluster::of(&plan, vec![stays, plan.whole(1)], BTreeSet::new());
        ruin.damage = wire::pack_damage(&plan, &ruin.standing.pieces);
        let lump = Cluster::of(&plan, vec![falls], BTreeSet::new());
        ruin.add(Rubble::new(&plan, lump, [0.; 3], [0.; 3]));
        ruin.bind();
        let lowest = |ruin: &Ruin| ruin.loose[&0].bounds[0][2];
        let rest = |ruin: &mut Ruin| {
            let mut ticks = 0;
            while ruin.restless() {
                ruin.advance(&flat(), &[]);
                ticks += 1;
                assert!(ticks < 900);
            }
            ticks
        };
        let ticks = rest(&mut ruin);
        println!("{} m high after {ticks} ticks", lowest(&ruin));
        assert!(ruin.bound.len() == 1 && ruin.cut.is_empty());
        assert!((0.3..1.2).contains(&lowest(&ruin)), "it hangs");
        // As it does for who comes later.
        let mut later = alone(&plan);
        later.restore(ruin.save());
        rest(&mut later);
        assert!(later.bound.len() == 1 && (0.3..1.2).contains(&lowest(&later)));
        // Some shots go through the bars.
        let mut shots = 0;
        while !ruin.bound.is_empty() {
            let at = ruin.bound[0].tie.at;
            ruin.shot(Killer::Nobody, [at[0], -4., at[2]], at, LASER);
            shots += 1;
            assert!(shots < 20);
        }
        rest(&mut ruin);
        assert!(lowest(&ruin) < 0.2, "it fell: {}", lowest(&ruin));
        later = alone(&plan);
        later.restore(ruin.save());
        // Its parts may still hang on each other, but on nothing that stands.
        assert!(later.cut == ruin.cut && later.bound.len() == ruin.bound.len());
        assert!(later.bound.iter().all(|b| b.ends[0].is_some()));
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
        let mut ruin = alone(&plan);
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
        let mut woke = alone(&ruin.plan);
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
        let mut old = alone(&ruin.plan);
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
        let mut ruin = alone(&plan);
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
        let mut ruin = alone(&plan);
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
            let mut ruin = alone(&lined(material));
            if torn {
                strike(&mut ruin, [0.5, -0.013, 1.1], [0., 1., 0.], SWING);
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
                strike(&mut ruin, [2. + x, -0.28 + deep, z], [0., 1., 0.], SWING);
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
                ruin.shed();
                let from = on.place([x, y, 0.5]);
                pit.place_player(me, from[0], from[1]);
                let dir = turned(on.turn, [way[0], way[1], 0.]);
                // Most take a minute, but which stone comes loose first is luck.
                let through = (1..=9000).find(|tick| {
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
                    // it, but then they get no deeper. Planks side by side are one
                    // block, as they are to whoever runs into them.
                    let plan = &pit.ruin.as_ref().unwrap().plan;
                    let firm = Firm::of(plan, &stood);
                    for [lo, hi] in firm.iter().flat_map(|f| f.boxes(plan)) {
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

    /// The pressure of a blast reaches a whole house. What is nailed down stays on
    /// beyond some metres.
    #[test]
    fn a_big_bomb_takes_the_shingles_near_it_and_not_the_whole_roof() {
        let plan = Building::House(House::PLAIN).plan(5, Frame::level([0.; 3]));
        let mut ruin = alone(&plan);
        while !ruin.settled {
            ruin.advance(&flat(), &[]);
        }
        let at = [4.3, -1.2, 0.3];
        let shingles = |ruin: &Ruin, [lo, hi]: [f32; 2]| {
            let all = ruin.standing.pieces.iter();
            let far = |p: &&Piece| (lo..hi).contains(&apart(p.center(&plan), at));
            let is = |p: &&Piece| p.seat(&plan).material == Material::Shingle;
            all.filter(is).filter(far).count()
        };
        let (near, far) = ([0., 6.], [9., 99.]);
        let whole = shingles(&ruin, far);
        assert!(shingles(&ruin, near) > 50 && whole > 300);
        ruin.blast(Killer::Nobody, at, 40.);
        ruin.shed();
        assert_eq!(shingles(&ruin, near), 0);
        assert_eq!(shingles(&ruin, far), whole);
    }
}
