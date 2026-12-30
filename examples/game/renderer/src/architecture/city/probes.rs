//! Match room damage to the geometry currently lit. All boxes are absolute,
//! with north along -Z, independently of the active floating origin.
use super::{Building, CitySolid, Damage, Part};
use distributed_game_three::{render::visibility::Bounds, Vec3};
use game_sim::mobpit::ROOM_SIZE;

fn bounds((rx, ry): (i32, i32), p: CitySolid) -> Bounds {
    let x = f64::from(rx) * f64::from(ROOM_SIZE);
    let z = -f64::from(ry) * f64::from(ROOM_SIZE);
    Bounds {
        min: [x + f64::from(p.x0), f64::from(p.base), z - f64::from(p.y1)],
        max: [x + f64::from(p.x1), f64::from(p.top), z - f64::from(p.y0)],
    }
}

/// Use only the shell and large partitions. The simulation already splits
/// decks at stairwells and walls at open doors. Treat glazing as a one-sided
/// emitter on the exterior face. Dynamic props do not block diffuse bounce.
pub(crate) fn blockers(
    result: &mut Vec<Bounds>,
    region: Bounds,
    room: (i32, i32),
    buildings: &[Building],
    damage: &Damage,
) {
    let side = f64::from(ROOM_SIZE);
    let [x, z] = [f64::from(room.0) * side, -f64::from(room.1) * side];
    if [0, 2]
        .into_iter()
        .zip([x, z])
        .any(|(axis, at)| at + side * 0.5 < region.min[axis] || at - side * 0.5 > region.max[axis])
    {
        return;
    }
    for &building in buildings {
        building.parts(|part, piece| {
            if !matches!(
                part,
                Part::Wall { .. } | Part::Deck | Part::Gallery | Part::Partition
            ) || !damage.stands(piece.member)
            {
                return;
            }
            let b = bounds(room, building.world(piece));
            if (0..3).all(|i| b.min[i] <= region.max[i] && b.max[i] >= region.min[i]) {
                result.push(b);
            }
        });
    }
}

/// Union the affected members on the actual mesh swap. A room can have
/// received several damage reports while waiting for its streaming budget.
pub(crate) fn changed(
    room: (i32, i32),
    parts: &[CitySolid],
    before: &Damage,
    after: &Damage,
) -> Option<(Vec3, Vec3)> {
    if before.same_structure(after) {
        return None;
    }
    let b = parts
        .iter()
        .copied()
        .filter(|p| before.grade(p.member) != after.grade(p.member))
        .map(|p| bounds(room, p))
        .reduce(Bounds::union)?;
    let center = |i: usize| (b.min[i] + b.max[i]) * 0.5;
    let half = |i: usize| (b.max[i] - b.min[i]) * 0.5 + 0.55;
    // Include fittings, both wall faces and the broken edges.
    Some((
        Vec3::new(center(0), center(1), center(2)),
        Vec3::new(half(0), half(1), half(2)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{
        city::{buildings, Trade},
        pit_room, PitRoomContext, DEFAULT_SEED,
    };

    #[test]
    fn a_breach_opens_the_same_bay_for_history_and_light() {
        let room = (20, -60);
        let layout = pit_room(&PitRoomContext {
            seed: DEFAULT_SEED,
            x: room.0,
            y: room.1,
        });
        let lots = buildings(DEFAULT_SEED, room);
        let hall = lots.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let [x, y] = hall.point(-2.3, -hall.depth);
        let hit = [x, y, 1.3];
        let side = f64::from(ROOM_SIZE);
        let at = [20. * side + f64::from(x), 1.3, 60. * side - f64::from(y)];
        let near = Bounds {
            min: at.map(|v| v - 0.05),
            max: at.map(|v| v + 0.05),
        };
        let blocked = |d: &Damage| {
            let mut boxes = vec![];
            blockers(&mut boxes, near, room, &lots, d);
            !boxes.is_empty()
        };
        let visible = Damage::default();
        let mut next = visible.clone();
        assert!(blocked(&visible));
        assert!(next.strike(&lots, hit, 1));
        assert!(blocked(&next));
        assert!(next.strike(&lots, hit, 2));
        assert!(!blocked(&next));
        let (center, half) = changed(room, &layout.city, &visible, &next).unwrap();
        let d = center.add(Vec3::new(-at[0], -at[1], -at[2]));
        assert!(d.x.abs() < half.x && d.y.abs() < half.y && d.z.abs() < half.z);
        assert!(changed(room, &layout.city, &next, &next).is_none());
        assert!(changed(room, &layout.city, &next, &visible).is_some());
    }
}
