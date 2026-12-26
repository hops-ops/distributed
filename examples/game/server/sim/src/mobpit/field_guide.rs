//! Static, room-local landmarks for the field atlas. Only locations present
//! in the shared terrain, layout or native ecological survey are charted.
use super::{
    living::{Sites, DIVE_DEPTH},
    pit_room, terrain, PitRoomContext, PitRoomLayout, RoomTerrain, BASIN, DWELLING_FOUNDATION_LOOK,
};
use crate::{arena, grid};
use distributed_game::{game_pure, GameRecord};
use std::collections::VecDeque;

/// A surveyed room-local location. Kinds: garden 1, smithy 2, fruit tree 3,
/// waterfall pool 4, dwelling 5, volcanic fissure 6, dive site 7.
#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct SurveyMark {
    pub kind: u8,
    pub x: f32,
    pub y: f32,
}

impl SurveyMark {
    fn new(kind: u8, [x, y]: [f32; 2]) -> Self {
        Self { kind, x, y }
    }
}

#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct FieldGuide {
    pub places: Vec<SurveyMark>,
}

/// A volcanic sheet exists only in this seeded subset of real dry cuts.
/// The mark is its actual geometric centre in the room's local frame.
pub fn volcanic_fissure(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    index: usize,
) -> Option<[f32; 2]> {
    let hole = layout.holes.get(index)?;
    (layout.biome <= 1 && grid::mix(ctx.seed, 0x2fc71 + index as u32, ctx.x, ctx.y) % 5 < 3)
        .then_some([(hole.x0 + hole.x1) * 0.5, (hole.y0 + hole.y1) * 0.5])
}

/// Find a genuinely deep shelf that can be approached from a reserved
/// spawn point. The stricter low-water datum and metre-spaced clearance
/// samples keep the static mark away from seasonal puddles, steep jumps,
/// holes, solid ledges and offshore spaces outside the room.
pub fn dive_site(layout: &PitRoomLayout, bed: &RoomTerrain, sites: &Sites) -> Option<[f32; 2]> {
    let limit = BASIN.level() - DIVE_DEPTH - 0.2;
    if !bed.heights.iter().any(|&h| h > -100. && h < limit) {
        return None;
    }
    const N: usize = 38;
    const START: f32 = -18.5;
    let point = |i: usize| [START + (i % N) as f32, START + (i / N) as f32];
    // One extra half-step of clearance covers the whole segment between
    // the survey's neighbouring metre-spaced nodes.
    let margin = arena::PLAYER_RADIUS + 0.5;
    let solids: Vec<_> = layout
        .obstacles
        .iter()
        .map(|o| ([o.x, o.y], o.r))
        .chain(
            sites
                .cylinders()
                .chain(sites.ledge())
                .map(|(p, r, _)| (p, r)),
        )
        .collect();
    let free = |[x, y]: [f32; 2]| {
        let apart = |x0: f32, y0: f32, x1: f32, y1: f32| {
            x < x0 - margin || x > x1 + margin || y < y0 - margin || y > y1 + margin
        };
        solids
            .iter()
            .all(|(p, r)| (x - p[0]).hypot(y - p[1]) >= r + margin)
            && layout.holes.iter().all(|h| apart(h.x0, h.y0, h.x1, h.y1))
            && layout.ramps.iter().all(|r| apart(r.x0, r.y0, r.x1, r.y1))
            && layout
                .platforms
                .iter()
                .all(|p| apart(p.x0, p.y0, p.x1, p.y1))
    };
    let heights: Vec<_> = (0..N * N)
        .map(|i| {
            let p = point(i);
            if free(p) {
                bed.surface(p[0], p[1]).map(|v| v.0)
            } else {
                None
            }
        })
        .collect();
    let mut seen = [false; N * N];
    let mut queue = VecDeque::new();
    for [x, y] in [[4.5, 4.5], [-4.5, 4.5], [4.5, -4.5], [-4.5, -4.5]] {
        let i = (x - START) as usize + N * (y - START) as usize;
        if heights[i].is_some() {
            seen[i] = true;
            queue.push_back(i);
        }
    }
    let mut best: Option<(f32, [f32; 2])> = None;
    while let Some(i) = queue.pop_front() {
        let h = heights[i].expect("only reachable surveyed bed is queued");
        let p = point(i);
        if h < limit
            && best.is_none_or(|(depth, _)| h < depth)
            && [[-0.5, 0.], [0.5, 0.], [0., -0.5], [0., 0.5]]
                .into_iter()
                .all(|[dx, dy]| {
                    bed.surface(p[0] + dx, p[1] + dy)
                        .is_some_and(|(h, _)| h < limit)
                })
        {
            best = Some((h, p));
        }
        let [x, y] = [i % N, i / N];
        for [nx, ny] in [
            [x.wrapping_sub(1), y],
            [x + 1, y],
            [x, y.wrapping_sub(1)],
            [x, y + 1],
        ] {
            if nx >= N || ny >= N {
                continue;
            }
            let j = ny * N + nx;
            if seen[j] {
                continue;
            }
            let Some(next) = heights[j] else {
                continue;
            };
            if (next - h).abs() <= 0.70 || h.max(next) < BASIN.level() - super::living::SWIM_DEPTH {
                let q = point(j);
                if bed
                    .surface((p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5)
                    .is_some()
                {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Time-independent landmarks. Exact seasonal state is surveyed separately
/// by the living room, so a dive site can be iced over and a garden dormant.
#[game_pure(FieldGuideFn)]
pub fn field_guide(ctx: &PitRoomContext) -> FieldGuide {
    let layout = pit_room(ctx);
    let bed = terrain(ctx);
    let sites = Sites::new(ctx, &layout, &bed);
    let mut places = Vec::new();
    for (kind, p) in [
        (1, sites.garden.map(|g| g.center)),
        (2, sites.smithy),
        (3, sites.tree),
        (4, sites.fall.map(|f| f.pool)),
    ] {
        if let Some(p) = p {
            places.push(SurveyMark::new(kind, p));
        }
    }
    places.extend(
        layout
            .obstacles
            .iter()
            .filter(|o| o.look == DWELLING_FOUNDATION_LOOK)
            .map(|o| SurveyMark::new(5, [o.x, o.y])),
    );
    places.extend(
        (0..layout.holes.len())
            .filter_map(|i| volcanic_fissure(ctx, &layout, i))
            .map(|p| SurveyMark::new(6, p)),
    );
    if let Some(p) = dive_site(&layout, &bed, &sites) {
        places.push(SurveyMark::new(7, p));
    }
    FieldGuide { places }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{DEFAULT_SEED, MAX_ROOM};
    use distributed_game::{
        prediction::PredictContext, protocol::wire::Reader, pure::call_bytes, Wire,
    };

    fn context(x: i32, y: i32) -> PitRoomContext {
        PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        }
    }

    #[test]
    fn field_guide_matches_live_sites_and_wire_at_signed_coordinates() {
        let volcanic = (-6..=6)
            .flat_map(|y| (-6..=6).map(move |x| context(x, y)))
            .find(|ctx| {
                let layout = pit_room(ctx);
                (0..layout.holes.len()).any(|i| volcanic_fissure(ctx, &layout, i).is_some())
            })
            .expect("a real volcanic room");
        let fixtures = [
            context(0, 2),
            context(-16, -2),
            volcanic,
            context(MAX_ROOM, -MAX_ROOM),
            context(-MAX_ROOM, MAX_ROOM),
        ];
        let mut kinds = [false; 8];
        for ctx in fixtures {
            let layout = pit_room(&ctx);
            let bed = terrain(&ctx);
            let sites = Sites::new(&ctx, &layout, &bed);
            let host = crate::mobpit::RoomMovement::new(ctx).sites();
            assert_eq!(sites.garden, host.garden);
            assert_eq!(sites.smithy, host.smithy);
            assert_eq!(sites.tree, host.tree);
            assert_eq!(sites.fall, host.fall);
            let guide = field_guide(&ctx);
            let output = call_bytes::<FieldGuideFn>(&ctx.encode_context()).unwrap();
            let mut reader = Reader::new(&output);
            assert_eq!(FieldGuide::decode(&mut reader).unwrap(), guide);
            reader.finish().unwrap();
            assert_eq!(guide, field_guide(&ctx));
            for mark in &guide.places {
                kinds[usize::from(mark.kind)] = true;
                assert!(mark.x.abs() < arena::HALF && mark.y.abs() < arena::HALF);
            }
            let marks = |kind| {
                guide
                    .places
                    .iter()
                    .filter(|p| p.kind == kind)
                    .map(|p| [p.x, p.y])
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                marks(1),
                sites.garden.iter().map(|g| g.center).collect::<Vec<_>>()
            );
            assert_eq!(marks(2), sites.smithy.into_iter().collect::<Vec<_>>());
            assert_eq!(marks(3), sites.tree.into_iter().collect::<Vec<_>>());
            assert_eq!(
                marks(4),
                sites.fall.iter().map(|f| f.pool).collect::<Vec<_>>()
            );
            assert_eq!(
                marks(5),
                layout
                    .obstacles
                    .iter()
                    .filter(|o| o.look == DWELLING_FOUNDATION_LOOK)
                    .map(|o| [o.x, o.y])
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                marks(6),
                (0..layout.holes.len())
                    .filter_map(|i| volcanic_fissure(&ctx, &layout, i))
                    .collect::<Vec<_>>()
            );
            for [x, y] in marks(6) {
                assert!(layout.holes.iter().any(|h| h.contains(x, y)));
            }
            assert!(marks(7).len() <= 1);
            for [x, y] in marks(7) {
                assert!(BASIN.level() - bed.surface(x, y).unwrap().0 > DIVE_DEPTH + 0.19);
                assert!(layout
                    .obstacles
                    .iter()
                    .all(|o| (o.x - x).hypot(o.y - y) >= o.r + arena::PLAYER_RADIUS));
                assert!(sites
                    .cylinders()
                    .chain(sites.ledge())
                    .all(|(p, r, _)| (x - p[0]).hypot(y - p[1]) >= r + arena::PLAYER_RADIUS));
                assert!(layout.holes.iter().all(|h| !h.contains(x, y)));
            }
        }
        assert!(
            kinds[1..].iter().all(|&present| present),
            "fixture coverage {kinds:?}"
        );
    }

    #[test]
    fn a_deep_basin_behind_an_unsupported_cut_is_not_charted() {
        let mut layout = pit_room(&context(0, 2));
        layout.obstacles.clear();
        layout.holes.clear();
        layout.ramps.clear();
        layout.platforms.clear();
        let mut bed = RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.; 81 * 81],
        };
        for j in 0..81 {
            for i in 0..81 {
                let x = i as f32 * 0.5 - 20.;
                bed.heights[j * 81 + i] = if x > 12. {
                    -3.6
                } else if x > 10. {
                    -1000.
                } else {
                    0.
                };
            }
        }
        assert_eq!(dive_site(&layout, &bed, &Sites::default()), None);
        // Open a gradual, continuously traversable shore on the same bed.
        for j in 0..81 {
            for i in 0..81 {
                let x = i as f32 * 0.5 - 20.;
                bed.heights[j * 81 + i] = -((x - 6.) * 0.5).clamp(0., 3.6);
            }
        }
        let [x, _] = dive_site(&layout, &bed, &Sites::default()).expect("reachable deep shelf");
        assert!(x >= 10.5);
    }
}
