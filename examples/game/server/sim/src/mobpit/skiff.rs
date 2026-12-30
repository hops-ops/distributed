//! Horizontal skiff collision shared by authority, prediction and the
//! boarding prompt. Only the active room owns movement. Additional sites
//! over an open edge are generated from the seed without waking a zone.
use super::{
    arena, living, pit_room, terrain, PitRoomContext, PitRoomLayout, RoomTerrain, DOORWAYS,
    DOOR_HALF, PASSAGE, ROOM_SIZE, WALL_THICKNESS,
};
use distributed_game::collide::Collider;
use std::sync::OnceLock;

pub(super) type Circle = (f32, f32, f32);

impl PitRoomLayout {
    pub(super) fn movement_circles<'a>(
        &'a self,
        sites: &'a living::Sites,
    ) -> impl Iterator<Item = (f32, f32, f32)> + 'a {
        self.obstacles.iter().map(|o| (o.x, o.y, o.r)).chain(
            sites
                .cylinders()
                .chain(sites.ledge())
                .map(|([x, y], r, _)| (x, y, r)),
        )
    }
}

/// A cached survey of solids for the current room. A hull can reach
/// across an open boundary before the player's centre changes owners.
pub struct SkiffClearance {
    context: PitRoomContext,
    open: u8,
    local: Vec<Circle>,
    overlap: OnceLock<Vec<Circle>>,
    supports: Vec<Collider>,
}

impl SkiffClearance {
    pub fn new(context: PitRoomContext, layout: &PitRoomLayout, sites: &living::Sites) -> Self {
        Self {
            context,
            open: layout.open,
            local: layout.movement_circles(sites).collect(),
            overlap: OnceLock::new(),
            supports: layout
                .ramps
                .iter()
                .map(|r| r.collider())
                .chain(layout.platforms.iter().map(|p| p.collider()))
                .collect(),
        }
    }

    /// Highest actual ground support under a rendered point, including
    /// platforms and sloped ramps above the surveyed terrain. Missing bed
    /// stays missing unless a physical support spans it.
    pub fn support(&self, terrain: &RoomTerrain, x: f32, y: f32) -> Option<f32> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.supports
            .iter()
            .filter_map(|c| c.top_at([x, y]).map(|(h, _)| h))
            .chain(terrain.surface(x, y).map(|(h, _)| h))
            .reduce(|highest, height| if height > highest { height } else { highest })
    }

    /// Board only with room for the entire hull. Water depth, ice and
    /// input transitions are handled by the caller.
    pub fn fits(&self, p: [f32; 2]) -> bool {
        !boat_swept_blocked(p, p, self.at(p).iter().copied(), self.open, false)
    }

    /// Lower the hull beside a wader when the dry lip of a bank just
    /// touches the bow. Stay within the existing player's footprint and
    /// sweep the full hull to the seat. Solids can never be sidestepped.
    /// Prefer the current point, otherwise seat over the deepest clear bed.
    pub fn launch(
        &self,
        from: [f32; 2],
        level: f32,
        support: impl Fn(f32, f32) -> Option<f32>,
    ) -> Option<[f32; 2]> {
        let wet =
            |h: f32| h >= super::drainage::REEF_FLOOR - 0.01 && level - h >= living::EMBARK_DEPTH;
        if !support(from[0], from[1]).is_some_and(wet) || !self.fits(from) {
            return None;
        }
        // A threshold launch can immediately scrape back onto the bank
        // before the first stroke. Prefer twelve centimetres of clearance
        // beyond the moving draft when a deeper seat is within reach.
        if living::keel_clear(from, level - 0.12, &support) {
            return Some(from);
        }
        const R: f32 = arena::PLAYER_RADIUS * 0.70;
        const D: f32 = R * std::f32::consts::FRAC_1_SQRT_2;
        let mut best = living::keel_clear(from, level, &support).then_some(from);
        let mut lowest = best
            .and_then(|[x, y]| support(x, y))
            .unwrap_or(f32::INFINITY);
        for [u, v] in [[R, 0.], [D, D], [0., R], [-D, D]] {
            for sign in [-1., 1.] {
                let [x, y] = [from[0] + sign * u, from[1] + sign * v];
                // Never move a handoff into a different authoritative room.
                if super::crossing(x, y).is_some() {
                    continue;
                }
                let Some(h) = support(x, y).filter(|&h| h < lowest && wet(h)) else {
                    continue;
                };
                if living::keel_clear([x, y], level, &support)
                    && !boat_swept_blocked(
                        from,
                        [x, y],
                        self.at([x, y]).iter().copied(),
                        self.open,
                        false,
                    )
                {
                    lowest = h;
                    best = Some([x, y]);
                }
            }
        }
        best
    }

    pub(super) fn at(&self, [x, y]: [f32; 2]) -> &[Circle] {
        // Include a complete input tick of travel so the sweep cannot
        // cross into a neighbouring solid before collecting its footprint.
        const REACH: f32 = living::SKIFF_CLEARANCE_RADIUS + arena::DASH_SPEED * arena::DT;
        let near = |(bit, (dx, dy)): &(u8, (i32, i32))| {
            self.open & *bit != 0 && x * *dx as f32 + y * *dy as f32 >= arena::HALF - REACH
        };
        if !DOORWAYS.iter().any(near) {
            return &self.local;
        }
        self.overlap.get_or_init(|| {
            let mut solids = self.local.clone();
            for (bit, (dx, dy)) in DOORWAYS {
                if self.open & bit == 0 {
                    continue;
                }
                let adjacent = PitRoomContext {
                    x: self.context.x.wrapping_add(dx),
                    y: self.context.y.wrapping_add(dy),
                    seed: self.context.seed,
                };
                let layout = pit_room(&adjacent);
                let sites = living::Sites::new(&adjacent, &layout, &terrain(&adjacent));
                let offset = [dx as f32 * ROOM_SIZE, dy as f32 * ROOM_SIZE];
                for (x, y, radius) in layout.movement_circles(&sites) {
                    let u = x + offset[0];
                    let v = y + offset[1];
                    let nearest = u.abs().max(v.abs()) - radius - arena::HALF;
                    if nearest <= PASSAGE + living::SKIFF_CLEARANCE_RADIUS {
                        solids.push((u, v, radius));
                    }
                }
            }
            solids
        })
    }
}

/// How far a grounded skiff can push itself off a bank in one tick, m.
const SHOVE_OFF: f32 = 0.1;

impl super::RoomMovement {
    /// Remove only motion into the bank. Quantize and re-test the slide,
    /// including the swept wall and obstacle envelope. A near head-on
    /// impact in deep water stops at the last floating pose. A grounding
    /// in wading depth or a receding tide can still beach the craft.
    pub(super) fn skirt_bank(
        &self,
        state: super::PitState,
        next: super::PitState,
        level: f32,
        shoal: [f32; 2],
    ) -> Option<super::PitState> {
        let from = [state.x, state.y];
        let support = |x, y| {
            self.ground
                .ground_at([x, y], super::GROUND_MASK)
                .map(|g| g.height)
        };
        let aground = living::shoal(from, level, support);
        let [x, y] = aground.unwrap_or(shoal);
        let [nx, ny, _] = super::ground(&self.ground, x, y).1;
        let steep = nx.hypot(ny);
        if steep > 3e-5 {
            let [nx, ny] = [nx / steep, ny / steep];
            let along = (next.x - state.x) * ny - (next.y - state.y) * nx;
            // Where the bank bends towards the boat its contour leads
            // aground again: lean out over the falling bed, up to 45 degrees.
            // A hull that a trough set down on the edge shoves off.
            let out = along.abs().max(match aground {
                Some(_) => SHOVE_OFF,
                None => 0.,
            });
            let solids = self.solids.at(from);
            for lean in [0f32, 0.25, 0.5, 1.] {
                let k = lean.hypot(1.).recip();
                let x = (ny * along + nx * out * lean) * k;
                let y = (ny * out * lean - nx * along) * k;
                let candidate = super::canonicalize(super::PitState {
                    x: state.x + x,
                    y: state.y + y,
                    vx: x / arena::DT,
                    vy: y / arena::DT,
                    ..next
                });
                let to = [candidate.x, candidate.y];
                if living::keel_clear(to, level, support)
                    && !boat_swept_blocked(from, to, solids.iter().copied(), self.open, true)
                {
                    return Some(candidate);
                }
            }
        }
        if aground.is_some() {
            return None;
        }
        // No safe tangential movement. Allow the passenger to step out
        // only near a real landing, never into deep water.
        (level - support(state.x, state.y)? > living::EMBARK_DEPTH).then_some(super::PitState {
            vx: 0.,
            vy: 0.,
            ..state
        })
    }
}

/// Closest point on an entire movement segment, including both endpoints.
fn segment_distance_squared(from: [f32; 2], to: [f32; 2], point: [f32; 2]) -> f32 {
    let delta = [to[0] - from[0], to[1] - from[1]];
    let offset = [point[0] - from[0], point[1] - from[1]];
    let length = delta[0] * delta[0] + delta[1] * delta[1];
    let t = ((offset[0] * delta[0] + offset[1] * delta[1]) / length.max(1e-12)).clamp(0., 1.);
    (offset[0] - delta[0] * t).powi(2) + (offset[1] - delta[1] * t).powi(2)
}

/// Squared distance between the complete movement segment and a wall box.
/// A closest point lies at an endpoint, a rectangle corner, or at a cross
/// section through one of its edges.
fn segment_box_distance_squared(
    from: [f32; 2],
    to: [f32; 2],
    low: [f32; 2],
    high: [f32; 2],
) -> f32 {
    let distance = |p: [f32; 2]| {
        (p[0] - p[0].clamp(low[0], high[0])).powi(2) + (p[1] - p[1].clamp(low[1], high[1])).powi(2)
    };
    let delta = [to[0] - from[0], to[1] - from[1]];
    let mut best = distance(from).min(distance(to));
    for x in [low[0], high[0]] {
        for y in [low[1], high[1]] {
            best = best.min(segment_distance_squared(from, to, [x, y]));
        }
    }
    for axis in 0..2 {
        if delta[axis].abs() <= 1e-6 {
            continue;
        }
        for edge in [low[axis], high[axis]] {
            let t = (edge - from[axis]) / delta[axis];
            if (0. ..=1.).contains(&t) {
                best = best.min(distance([from[0] + delta[0] * t, from[1] + delta[1] * t]));
            }
        }
    }
    best
}

/// The craft can face independently of its movement. Sweep its enclosing
/// circle against the existing walls and solid sites in either direction
/// across a room cut. Older saved states may begin inside this new margin:
/// permit escape without pushing the player sideways.
pub(super) fn boat_swept_blocked(
    from: [f32; 2],
    to: [f32; 2],
    obstacles: impl IntoIterator<Item = (f32, f32, f32)>,
    open: u8,
    already_aboard: bool,
) -> bool {
    let radius = living::SKIFF_CLEARANCE_RADIUS;
    let enters = |start: f32, closest: f32, safe: f32| {
        let limit = if already_aboard {
            safe.min(start)
        } else {
            safe
        };
        closest + 0.001 < limit
    };
    if obstacles.into_iter().any(|(x, y, r)| {
        let start = (from[0] - x).powi(2) + (from[1] - y).powi(2);
        enters(
            start,
            segment_distance_squared(from, to, [x, y]),
            (r + radius).powi(2),
        )
    }) {
        return true;
    }
    let half = arena::HALF;
    let inner = half - WALL_THICKNESS;
    // The common open-water path cannot hit the perimeter.
    if from.into_iter().chain(to).all(|v| v.abs() + radius < inner) {
        return false;
    }
    let outer = half + WALL_THICKNESS;
    let hits = |low, high| {
        enters(
            segment_box_distance_squared(from, from, low, high),
            segment_box_distance_squared(from, to, low, high),
            radius * radius,
        )
    };
    // Both halves of a wall share this footprint at a seam. On an open
    // edge the only remaining solids are the four-room corner posts.
    for sign in [-1., 1.] {
        let a = (sign * inner).min(sign * outer);
        let b = (sign * inner).max(sign * outer);
        for side in [-1., 1.] {
            let c = (side * DOOR_HALF).min(side * outer);
            let d = (side * DOOR_HALF).max(side * outer);
            let x_closed = open & if sign > 0. { 1 } else { 2 } == 0;
            let y_closed = open & if sign > 0. { 4 } else { 8 } == 0;
            if (x_closed && hits([a, c], [b, d])) || (y_closed && hits([c, a], [d, b])) {
                return true;
            }
            let e = (side * inner).min(side * outer);
            let f = (side * inner).max(side * outer);
            if hits([a, e], [b, f]) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{RoomMovement, DEFAULT_SEED};

    #[test]
    fn rendered_support_matches_authority_on_raised_and_missing_ground() {
        let mut ramps = 0;
        let mut platforms = 0;
        let mut bare = 0;
        let mut missing = 0;
        let mut bridged = 0;
        for (x, y) in [(0, 0), (23, -6), (-6, 0), (6, 8), (-9, -16), (-3, -3)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let movement = RoomMovement::new(ctx);
            let terrain = terrain(&ctx);
            for y in -44..=44 {
                for x in -44..=44 {
                    let p = [x as f32 * 0.5, y as f32 * 0.5];
                    let expected = movement
                        .ground()
                        .ground_at(p, super::super::GROUND_MASK)
                        .map(|g| g.height);
                    let found = movement.solids.support(&terrain, p[0], p[1]);
                    assert_eq!(
                        found.map(f32::to_bits),
                        expected.map(f32::to_bits),
                        "{ctx:?} at {p:?}"
                    );
                    let bed = terrain.surface(p[0], p[1]).map(|(h, _)| h);
                    if let Some(h) = found {
                        bridged += usize::from(bed.is_none());
                        if bed == Some(h) {
                            bare += 1;
                        } else {
                            ramps +=
                                usize::from(layout.ramps.iter().any(|r| {
                                    r.collider().top_at(p).is_some_and(|(top, _)| top == h)
                                }));
                            platforms +=
                                usize::from(layout.platforms.iter().any(|r| {
                                    r.collider().top_at(p).is_some_and(|(top, _)| top == h)
                                }));
                        }
                    } else {
                        missing += 1;
                    }
                }
            }
            assert_eq!(movement.solids.support(&terrain, 100., 100.), None);
            assert_eq!(movement.solids.support(&terrain, f32::NAN, 0.), None);
        }
        assert!(
            ramps > 0 && platforms > 0 && bare > 0 && missing > 0 && bridged > 0,
            "ramps={ramps}, platforms={platforms}, bare={bare}, missing={missing}, bridged={bridged}"
        );
    }

    #[test]
    fn an_open_edge_sees_the_house_on_the_other_bank_before_handoff() {
        let left = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: -20,
            y: -17,
        });
        let right = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: -19,
            y: -17,
        });
        assert_eq!(left.open & 1, 1);
        let y = 12.624254;
        let chart = &left.solids;
        assert_eq!(chart.at([12., y]), chart.local);
        assert!(chart.overlap.get().is_none());
        let point = [20.4, y];
        assert!(!boat_swept_blocked(
            point,
            point,
            chart.local.iter().copied(),
            left.open,
            false
        ));
        assert!(!chart.fits(point), "bow reaches the adjacent house");
        assert!(chart.overlap.get().is_some());
        for i in -10..=10 {
            let x = i as f32 * 0.05;
            assert_eq!(chart.fits([20. + x, y]), right.solids.fits([-20. + x, y]));
        }
        assert!(chart.fits([19.6, y]));
    }

    /// Beside this landing the bank bends towards the channel, and the waves
    /// let a hull down on its edge.
    #[test]
    fn a_skiff_leaves_a_curved_bank_whenever_it_is_launched() {
        use crate::mobpit::{PitInput, PitState};
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 6,
            y: 8,
        };
        let movement = RoomMovement::new(ctx);
        for start in (0..1536).step_by(12) {
            for idle in [0, 20, 160] {
                let mut t = 1_798_596_000. + f64::from(start);
                let mut s = PitState {
                    x: 4.5,
                    y: 4.5,
                    z: super::super::ground(movement.ground(), 4.5, 4.5).0,
                    ..Default::default()
                };
                let mut step = |s: &mut PitState, input| {
                    t += f64::from(arena::DT);
                    let field = living::water_field(&ctx, t);
                    s.ambient =
                        living::WaterContact::at(&ctx, field, t, [s.x, s.y], false).encode();
                    *s = movement.step(*s, input);
                    s.travel & living::MODE == living::BOAT
                };
                for _ in 0..30 {
                    step(&mut s, PitInput::default());
                }
                let board = PitInput {
                    buttons: PitInput::INTERACT,
                    ..Default::default()
                };
                assert!(step(&mut s, board), "no skiff at {start} s");
                for _ in 0..idle {
                    step(&mut s, PitInput::default());
                }
                // Row to the middle of the northern opening.
                for _ in 0..180 {
                    let [x, y] = [-s.x, (20. - s.y).max(2.)];
                    let gain = 127. / x.hypot(y);
                    let row = PitInput {
                        mx: (x * gain) as i8,
                        my: (y * gain) as i8,
                        ..Default::default()
                    };
                    assert!(
                        step(&mut s, row),
                        "aground at {start} s after {idle}: {s:?}"
                    );
                    if s.y > 15. {
                        break;
                    }
                }
                assert!(s.y > 15., "stuck at {start} s after {idle}: {s:?}");
            }
        }
    }
}
