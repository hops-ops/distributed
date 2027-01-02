use super::{wall::wall, *};
use crate::architecture::Random;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

/// Everyday wall of the tests: 8.4 m long, 3 m high.
fn plan(key: u32) -> Plan {
    wall(key, [120, 42], Frame::level([-60. * CELL, -4. * CELL, 0.]))
}

/// The place of a voxel of a rough stone, on its lattice.
fn cell(seat: &Seat, i: usize) -> [i16; 3] {
    seat.middle(i).map(|v| (v / CELL).floor() as i16)
}

fn cut(plan: &Plan, all: &mut Cluster, out: impl Fn(V3) -> bool) {
    let kept: Vec<_> = all
        .pieces
        .iter()
        .filter(|p| !out(p.center(plan)))
        .copied()
        .collect();
    *all = Cluster::of(plan, kept, BTreeSet::new());
}

/// Go along a way through a building, from this height on (m): how high it ends.
/// Nothing may stand in it but what gives way to a body.
pub(super) fn walk(plan: &Plan, way: &[[f32; 2]], ground: f32) -> f32 {
    // Somebody this wide and tall, who steps this high (m).
    let [wide, tall, step] = [0.34, 1.7, 0.36];
    let pieces = plan.built().pieces;
    let firm = pieces.iter().filter(|p| !p.seat(plan).gives_way());
    let boxes: Vec<_> = firm
        .flat_map(|p| p.boxes(plan, &Frame::level([0.; 3])))
        .collect();
    let mut feet = ground;
    for leg in way.windows(2) {
        for i in 0..=100 {
            let at: [f32; 2] =
                std::array::from_fn(|k| leg[0][k] + (leg[1][k] - leg[0][k]) * i as f32 / 100.);
            let off = |[lo, hi]: &[V3; 2]| {
                let away = |k: usize| (lo[k] - at[k]).max(at[k] - hi[k]).max(0.);
                away(0).hypot(away(1))
            };
            let below = boxes
                .iter()
                .filter(|b| off(b) == 0. && b[1][2] < feet + step);
            feet = below.map(|b| b[1][2]).fold(ground, f32::max);
            let hits = |b: &&[V3; 2]| {
                off(b) < wide && b[1][2] > feet + step + 0.02 && b[0][2] < feet + tall
            };
            let hit = boxes.iter().find(hits);
            assert!(hit.is_none(), "{at:?} at {feet} m: {hit:?}");
        }
    }
    feet
}

#[test]
fn one_walks_through_the_house() {
    let plan = Building::House(House::PLAIN).plan(5, Frame::level([0.; 3]));
    // In at the door, into the kitchen and once around the island.
    let kitchen = [
        [3.5, 4.6],
        [4.0, 5.0],
        [5.5, 5.0],
        [5.55, 8.4],
        [7.35, 8.4],
        [7.35, 5.3],
        [5.5, 5.0],
    ];
    // And past the table and the chairs to the sofa and the far corner.
    let living = [[3.5, 4.6], [2.85, 5.9], [2.6, 6.4], [2.6, 7.6], [1.6, 7.6]];
    let level = 1e-3 * f32::from(plan.halls[0].from[2]);
    for way in [&kitchen[..], &living[..]] {
        let feet = walk(&plan, way, level);
        assert!((feet - level).abs() < 0.03, "{feet}");
    }
}

/// Where the middle of somebody can be who comes in here and goes no way that is
/// narrower than they are, in steps of 2 cm. The floor is so high.
fn reached(
    plan: &Plan,
    level: f32,
    from: [f32; 2],
    [long, deep]: [f32; 2],
) -> impl Fn([f32; 2]) -> bool {
    const STEP: f32 = 0.02;
    let cell = |at: [f32; 2]| at.map(|v| (v / STEP).round() as usize);
    let [wide, tall] = cell([long, deep]).map(|n| n + 1);
    let mut free = vec![true; wide * tall];
    for piece in plan.built().pieces {
        if piece.seat(plan).gives_way() {
            continue;
        }
        for [lo, hi] in piece.boxes(plan, &Frame::level([0.; 3])) {
            if hi[2] < level + 0.38 || lo[2] > level + 1.7 {
                continue;
            }
            let [x, y] = [0, 1].map(|k| {
                let end = |v: f32| (v / STEP).max(0.) as usize;
                end(lo[k] - 0.34)..end(hi[k] + 0.34) + 2
            });
            for j in y.start..y.end.min(tall) {
                for i in x.start..x.end.min(wide) {
                    let at = [i, j].map(|n| n as f32 * STEP);
                    let away = |k: usize| (lo[k] - at[k]).max(at[k] - hi[k]).max(0.);
                    free[j * wide + i] &= away(0).hypot(away(1)) >= 0.34;
                }
            }
        }
    }
    let mut been = vec![false; wide * tall];
    let [i, j] = cell(from);
    let mut next = vec![j * wide + i];
    while let Some(n) = next.pop() {
        if !free[n] || std::mem::replace(&mut been[n], true) {
            continue;
        }
        let (i, j) = (n % wide, n / wide);
        let ways = [(i > 0, n.wrapping_sub(1)), (i + 1 < wide, n + 1)];
        let ways = ways
            .into_iter()
            .chain([(j > 0, n.wrapping_sub(wide)), (j + 1 < tall, n + wide)]);
        next.extend(ways.filter(|w| w.0).map(|w| w.1));
    }
    move |at| {
        let [i, j] = cell(at);
        been[j * wide + i]
    }
}

#[test]
fn one_gets_to_everything_in_a_house_of_every_shape() {
    let plain = Building::House(House::PLAIN).plan(5, Frame::level([0.; 3]));
    let level = 1e-3 * f32::from(plain.halls[0].from[2]);
    for house in House::shapes() {
        let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
        let size = house.size();
        let place = |[a, d]: [i16; 2]| {
            let x = 0.05 + 1e-3 * f32::from(a);
            let x = if house.mirrored { size[0] - x } else { x };
            [x, 3.58 + 1e-3 * f32::from(d)]
        };
        let door = house.door().along;
        let there = reached(&plan, level, place([(door[0] + door[1]) / 2, 650]), size);
        let (inner, deep) = (house.inner, house.deep);
        let mut ways = vec![
            ("the sink", [house.long - 1300, house.sink()]),
            ("the range", [house.long - 1216, house.range()[0] + 380]),
            ("the books", [inner - 860, house.shelves()]),
            ("the sofa", [inner - 2569, deep - 1420]),
        ];
        let (up, end) = (1e-3 * f32::from(house.lift()), house.landing());
        if up > 0. {
            let (foot, hall) = ([650, end - 15 * 240 - 400], [650, end + 400]);
            ways.push(("the stairs", foot));
            let feet = walk(&plan, &[place(foot), place(hall)], level);
            assert!((feet - level - up).abs() < 0.03, "{feet} in {house:?}");
            let [a, d] = house.bath();
            let there = reached(&plan, level + up, place(hall), size);
            for (what, at) in [
                ("the wide bed", [inner - 2100, 2850]),
                ("the desk over the stairs", [1650, 800]),
                ("the bed of one", [inner + 1700, d - 1200]),
                ("the other desk", [inner + 1100, 1200]),
                ("the tub", [a + 1100, d + 1200]),
                ("the basin", [house.long - 1400, deep - 1000]),
            ] {
                assert!(there(place(at)), "{what} at {at:?} in {house:?}");
            }
        } else {
            ways.push(("the corner", [house.wing + 1650, deep - 2080]));
        }
        if house.wing > 0 {
            ways.extend([
                ("the bed", [840, deep - 1300]),
                ("its other side", [3000, deep - 1300]),
                ("the clothes", [3110, 1200]),
            ]);
        }
        if let Some([from, to]) = house.ell() {
            ways.extend([
                ("the chair at the desk in front", [from + 1500, -750]),
                ("the shelves beside it", [to - 860, -700]),
            ]);
        }
        for (what, at) in ways {
            assert!(there(place(at)), "{what} at {at:?} in {house:?}");
        }
    }
}

/// Lattices of their own are not in the check for pieces in the same place.
#[test]
fn nothing_stands_in_a_gutter_or_its_pipe() {
    let clad = of_bricks().step_by(3);
    for house in House::shapes().into_iter().chain(clad) {
        let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
        let is_one = |s: &&Seat| s.material == Material::Tin && COATED.contains(&s.paint);
        let (sheets, others): (Vec<_>, Vec<_>) = plan.seats.iter().partition(is_one);
        let others: Vec<_> = others.into_iter().map(|s| (s, plan.box_of(s))).collect();
        for sheet in sheets {
            let frame = &plan.frames[usize::from(sheet.frame)];
            let [lo, hi] = plan.box_of(sheet);
            let meets = |b: &[V3; 2]| (0..3).all(|k| b[0][k] < hi[k] && lo[k] < b[1][k]);
            let near: Vec<_> = others.iter().filter(|(_, b)| meets(b)).collect();
            let steps = sheet.size.map(|size| size / 20 + 1);
            for i in 0..steps.iter().product() {
                let step = [
                    i % steps[0],
                    i / steps[0] % steps[1],
                    i / steps[0] / steps[1],
                ];
                // So far from its faces it may touch something.
                let p = frame.place(std::array::from_fn(|k| {
                    let along = (f32::from(step[k]) + 0.5) / f32::from(steps[k]);
                    let wide = f32::from(sheet.size[k]);
                    1e-3 * (f32::from(sheet.at[k]) + along * wide)
                }));
                let inside = |s: &Seat| s.find(plan.frames[usize::from(s.frame)].find(p));
                let hit = near.iter().find(|(s, _)| inside(s).is_some());
                assert!(hit.is_none(), "{p:?} of {sheet:?} in {hit:?} of {house:?}");
            }
        }
    }
}

/// From nothing, which takes a shop of thousands of bricks many calls.
fn strains(plan: &Plan, all: &Cluster) -> Vec<f64> {
    let mut load = Load::default();
    let found = (0..200).find_map(|_| load.strains(plan, all));
    found.expect("a balance")
}

/// What falls until the rest holds.
fn fall(plan: &Plan, all: &mut Cluster) -> usize {
    let mut load = Load::default();
    let mut fell: usize = all.shed(true).iter().map(|c| c.pieces.len()).sum();
    for _ in 0..2000 {
        match load.part(plan, all) {
            Some(0) => return fell,
            Some(_) => {}
            None => continue,
        }
        fell += all.shed(true).iter().map(|c| c.pieces.len()).sum::<usize>();
    }
    panic!("it never comes to rest");
}

#[test]
fn a_wall_is_solid_and_no_two_stones_share_a_cell() {
    for key in 0..20 {
        let plan = plan(key);
        let mut taken = std::collections::HashSet::new();
        for seat in &plan.seats {
            assert!(seat.volume() <= MOST && seat.volume() > 0, "{seat:?}");
            for i in 0..seat.volume() {
                let cell = cell(seat, i);
                assert!(taken.insert(cell), "{key}: {cell:?}");
            }
        }
        // The high part has no gap in it.
        for x in 60..120 {
            for y in 0..8 {
                for z in 0..42 {
                    assert!(taken.contains(&[x, y, z]), "{key}: {:?}", [x, y, z]);
                }
            }
        }
    }
}

#[test]
fn a_wall_carries_itself() {
    for key in 0..6 {
        let plan = plan(key);
        let all = plan.built();
        let start = Instant::now();
        let strains = strains(&plan, &all);
        let worst = strains.iter().copied().fold(0., f64::max);
        println!(
            "{key}: {} stones, {} joints, {:.0} kg, worst {worst:.2}, {:?}",
            all.pieces.len(),
            all.joints.len(),
            all.mass(&plan),
            start.elapsed()
        );
        assert!(worst < 0.6);
    }
}

/// So a doorway or a room stays open.
#[test]
fn blocks_of_many_pieces_fill_no_more_than_these() {
    let volume = |[lo, hi]: [[i16; 3]; 2]| -> i64 {
        (0..3)
            .map(|k| i64::from(hi[k]) - i64::from(lo[k]))
            .product()
    };
    // Four walls around a room, with a door in the front one.
    let mut plan = Plan::new(Frame::level([0.; 3]));
    for row in 0..20 {
        for i in 0..10 {
            let along = 225 * i;
            let front = [[along, 0, 75 * row], [along, 2138, 75 * row]];
            let side = [[0, 112 + along, 75 * row], [2138, 112 + along, 75 * row]];
            for (k, at) in front.into_iter().enumerate() {
                if k == 1 || !(3..6).contains(&i) {
                    plan.seats
                        .push(Seat::new(at, [225, 112, 75], Material::Brick));
                }
            }
            if i < 9 {
                let size = [112, 225, 75];
                plan.seats
                    .extend(side.map(|at| Seat::new(at, size, Material::Brick)));
            }
        }
    }
    let pieces = plan.built().pieces;
    let firm = Firm::of(&plan, &pieces);
    let blocks = firm.iter().map(|f| match f {
        Firm::Block { ends, .. } => volume(*ends),
        Firm::Piece(piece) => panic!("{piece:?} is a whole block"),
    });
    let all: i64 = plan.seats.iter().map(|s| volume(s.ends())).sum();
    assert_eq!(blocks.sum::<i64>(), all);
    assert_eq!((pieces.len(), firm.len()), (700, 5));
}

#[test]
fn a_hole_stands_and_a_wide_cut_does_not() {
    for key in 0..2 {
        let plan = plan(key);
        let hole = |half: f32, high: f32| {
            let mut all = plan.built();
            cut(&plan, &mut all, |[x, _, z]| {
                (x - 1.8).abs() < half && z < high
            });
            let n = all.pieces.len();
            (fall(&plan, &mut all), n)
        };
        let (door, _) = hole(0.45, 1.9);
        let (wide, n) = hole(2.1, 0.8);
        let (all, _) = hole(9., 9.);
        assert_eq!(all, 0, "nothing is left that could fall");
        println!("{key}: door {door}, wide {wide} of {n}");
        assert!(door < 14, "a doorway stands: {door}");
        assert!(wide > n / 4, "the top falls: {wide} of {n}");
    }
}

#[test]
fn blows_loosen_a_stone_and_some_crack_it() {
    let (mut blows, mut whole, mut parts) = (0, 0, 0);
    for key in 0..12 {
        let plan = plan(key);
        let mut all = plan.built();
        let at = [1.7, -0.28, 1.3];
        for blow in 0.. {
            assert!(blow < 12, "a wall that never gives");
            let hit = all.piece_at(&plan, at, 0.1).expect("a stone there");
            all.strike(&plan, hit, Blow { at, work: 20. }, key * 100 + blow);
            let shed = all.shed(true);
            if !shed.is_empty() {
                blows += blow + 1;
                for piece in shed.iter().flat_map(|c| &c.pieces) {
                    if *piece == plan.whole(piece.seat) {
                        whole += 1;
                    } else {
                        parts += 1;
                    }
                }
                break;
            }
        }
    }
    // A few light blows for each of the twelve.
    assert!((24..96).contains(&blows), "{blows}");
    assert!(whole > 0 && parts > 0, "{whole} whole, {parts} parts");
}

#[test]
fn nothing_is_lost_on_the_wire() {
    survives_the_wire(&plan(3));
    survives_the_wire(&cottage::cottage(3, Frame::level([0.; 3])));
}

fn survives_the_wire(plan: &Plan) {
    let mut all = plan.built();
    assert!(wire::pack_damage(plan, &all.pieces).concat().is_empty());
    let mut loose = Vec::new();
    for i in 0..60 {
        let at = [6. * roll(5, i), 0., 0.2 + 2.4 * roll(6, i)];
        if let Some(hit) = all.piece_at(plan, at, 0.35) {
            all.strike(plan, hit, Blow { at, work: 30. }, i);
            loose.extend(all.shed(true));
        }
    }
    assert!(loose.len() > 10);
    let mut lying = Vec::new();
    let mut data = Vec::new();
    for (i, cluster) in loose.iter().enumerate() {
        lying.push(Loose {
            at: center(plan, &cluster.pieces),
            turn: [0., 0., 0.6, 0.8],
            pieces: cluster.pieces.clone(),
        });
        wire::pack_loose(plan, &lying[i], &mut data);
    }
    assert_eq!(wire::unpack_loose(plan, &data), lying);
    for cluster in &loose {
        let data = wire::pack(plan, &cluster.pieces);
        assert_eq!(wire::unpack(plan, &data).unwrap(), cluster.pieces);
        assert!(wire::unpack(plan, &data[..data.len() - 1]).is_none());
    }
    let sorted = |mut p: Vec<Piece>| {
        p.sort_by_key(|p| (p.seat, p.cells.0));
        p
    };
    let data = wire::pack_damage(plan, &all.pieces).concat();
    println!("{} bytes of damage", data.len());
    assert_eq!(
        sorted(wire::unpack_damage(plan, &data)),
        sorted(all.pieces.clone())
    );
    // Bytes from anywhere do no harm.
    for i in 0..2000 {
        let junk: Vec<u8> = (0..i % 90).map(|k| variation(i * 91 + k) as u8).collect();
        wire::unpack_damage(plan, &junk);
        wire::unpack(plan, &junk);
        wire::unpack_loose(plan, &junk);
    }
}

#[test]
fn a_wall_built_again_from_what_was_saved_is_as_weak() {
    let plan = plan(9);
    let mut all = plan.built();
    let at = [1.7, -0.28, 1.3];
    for i in 0..3 {
        let hit = all.piece_at(&plan, at, 0.3).unwrap();
        all.strike(&plan, hit, Blow { at, work: 20. }, i);
        all.shed(true);
    }
    let again = Cluster::of(&plan, all.pieces.clone(), all.parted.clone());
    assert!(!all.parted.is_empty());
    // Parts of one stone share their gaps, so a few joints more may be gone.
    let (before, after) = (all.joints.len(), again.joints.len());
    assert!(after <= before && after + 6 >= before, "{before} {after}");
}

#[test]
fn a_loose_stone_has_a_box_where_it_lies() {
    let plan = plan(1);
    let piece = plan.whole(5);
    let [lo, hi] = piece.bounds(&plan);
    let at = [3., -2., 1.];
    let half: V3 = std::array::from_fn(|k| 0.5 * (hi[k] - lo[k]));
    let lies = |turn| {
        Loose {
            at,
            turn,
            pieces: vec![piece],
        }
        .boxes(&plan)[0]
    };
    let close = |a: V3, b: V3| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4);
    let still = lies([0., 0., 0., 1.]);
    assert!(close(still[1], std::array::from_fn(|k| at[k] + half[k])));
    // On its end: a quarter turn about y swaps x and z.
    let h = 0.5_f32.sqrt();
    let ended = lies([0., h, 0., h]);
    assert!(close(
        ended[0],
        [at[0] - half[2], at[1] - half[1], at[2] - half[0]]
    ));
}

/// One after another, without end.
fn cottages() -> impl Iterator<Item = Plan> {
    (0..).map(|key| cottage::cottage(key, Frame::level([-3., 2., 0.1])))
}

#[test]
fn a_cottage_is_built_of_pieces_that_fit() {
    for plan in cottages().take(24) {
        let mut taken = std::collections::HashSet::new();
        for seat in &plan.seats {
            assert!(seat.volume() <= MOST && seat.cells.count() > 0, "{seat:?}");
        }
        for seat in plan.seats.iter().filter(|s| s.is_rough() && s.frame < 2) {
            for i in seat.cells.iter() {
                assert!(taken.insert((seat.frame, cell(seat, i))), "{seat:?}");
            }
        }
    }
}

#[test]
fn a_cottage_carries_itself() {
    let worst = |plan: &Plan, all: &Cluster| strains(plan, all).into_iter().fold(0., f64::max);
    for plan in cottages().take(24) {
        let mut all = plan.built();
        assert!(all.shed(true).is_empty());
        let whole = worst(&plan, &all);
        let (pieces, joints, mass) = (all.pieces.len(), all.joints.len(), all.mass(&plan));
        // Without the ties its feet push the walls apart.
        let tie = Seat::rough([0; 3], [2, cottage::DEEP - 2, 2], Material::Oak).size;
        let stays = |p: &&Piece| plan.seats[usize::from(p.seat)].size != tie;
        let stay = all.pieces.iter().filter(stays).copied().collect();
        let mut loose = Cluster::of(&plan, stay, BTreeSet::new());
        // What hung from them.
        loose.shed(true);
        let without = worst(&plan, &loose);
        println!("{pieces} pieces, {joints} joints, {mass:.0} kg, {whole:.2}, {without:.2}");
        assert!(whole < 1. && without > 1.15 * whole);
    }
}

#[test]
fn a_roof_falls_when_nothing_carries_it() {
    let of = |plan: &Plan, all: &Cluster| {
        let on =
            |p: &&Piece| (1..cottage::LATTICES).contains(&plan.seats[usize::from(p.seat)].frame);
        all.pieces.iter().filter(on).count()
    };
    for plan in cottages().take(8) {
        let without = |out: fn(V3) -> bool| {
            let mut all = plan.built();
            let on = plan.frames[0];
            cut(&plan, &mut all, |c| out(on.find(c)));
            let fell = fall(&plan, &mut all);
            (fell, of(&plan, &all))
        };
        let roof = of(&plan, &plan.built());
        let door = without(|[x, y, z]| y > 3.9 && z < 2. && (1.6..2.6).contains(&x));
        assert!(door.0 < 6 && door.1 == roof, "a doorway stands: {door:?}");
        let walls = without(|[_, y, z]| !(0.4..3.9).contains(&y) && z < 2.7);
        // A few rafters may stay on top of a gable and of the chimney.
        assert!(walls.1 < roof * 2 / 5, "the long walls carry it: {walls:?}");
    }
}

#[test]
fn a_beam_takes_a_few_blows() {
    let plan = cottages().next().unwrap();
    let mut blows = Vec::new();
    for (i, seat) in plan.seats.iter().enumerate() {
        if seat.material != Material::Oak || seat.size[seat.long()] < 2100 {
            continue;
        }
        let mut all = Cluster::of(&plan, vec![plan.whole(i as u16)], BTreeSet::new());
        // Against its side, near the middle.
        let mut at = seat.at.map(|v| f32::from(v) * 1e-3);
        for (k, at) in at.iter_mut().enumerate() {
            let along = if k == seat.long() { 0.45 } else { 0.25 };
            *at += 1e-3 * f32::from(seat.size[k]) * along;
        }
        let at = plan.frames[usize::from(seat.frame)].place(at);
        let mut count = 0;
        while all.pieces.len() == 1 {
            count += 1;
            assert!(count < 9, "{seat:?}");
            let hit = all.piece_at(&plan, at, 0.15).expect("it is there");
            all.strike(&plan, hit, Blow { at, work: 38. }, i as u32 * 100 + count);
        }
        // Cut in two, not to splinters.
        let long = all.pieces.iter().filter(|p| {
            let [lo, hi] = p.bounds(&plan);
            hi[seat.long()] - lo[seat.long()] > 0.8
        });
        assert!(long.count() >= 2, "{seat:?}");
        if !seat.is_board() {
            blows.push(count);
        }
    }
    let mean = f64::from(blows.iter().sum::<u32>()) / blows.len() as f64;
    println!("{mean:.1} blows for a beam: {blows:?}");
    assert!((2.5..6.).contains(&mean));
}

#[test]
fn what_lies_askew_has_short_boxes() {
    let plan = cottages().next().unwrap();
    let mut most = 0;
    for piece in plan.built().pieces {
        let seat = &plan.seats[usize::from(piece.seat)];
        let boxes = piece.boxes(&plan, &Frame::level([0.; 3]));
        most = most.max(boxes.len());
        for i in piece.cells.iter() {
            let at = seat.middle(i);
            let at = plan.frame(&piece).place(at);
            let inside = |[lo, hi]: &[V3; 2]| (0..3).all(|k| (lo[k]..hi[k]).contains(&at[k]));
            assert!(boxes.iter().any(inside), "{seat:?}");
        }
        if seat.frame == 1 {
            // Along x it is straight.
            for [lo, hi] in &boxes {
                assert!((1..3).all(|k| hi[k] - lo[k] < 0.5), "{seat:?}");
            }
        }
    }
    assert!((8..16).contains(&most), "{most}");
}

#[test]
fn what_is_bent_can_be_bent_back() {
    static VASE: [[f32; 2]; 4] = [[0., 0.7], [0.3, 1.], [0.8, 0.4], [1., 0.6]];
    static LEAVES: LazyLock<Relief> =
        LazyLock::new(|| Relief::of(|turn, up| 0.7 + 0.2 * up + 0.1 * (5. * turn).sin()));
    let forms = [
        Form::Block,
        Form::Wedge(0.8),
        Form::Slope([1., 0.4]),
        Form::Bars(3),
        Form::Arc {
            half: 0.3,
            inner: 0.6,
            lean: 0.1,
        },
        Form::Stave {
            half: 0.4,
            inner: 0.8,
            profile: &VASE,
        },
        Form::Point(0.7),
        Form::Spire(0.8),
        Form::Round {
            profile: &DRUM,
            flutes: 20,
        },
        Form::Round {
            profile: &VASE,
            flutes: 0,
        },
        Form::Carved(&LEAVES),
    ];
    for form in forms {
        for i in 0..1000 {
            let p: V3 = std::array::from_fn(|k| 0.01 + 0.98 * roll(77, 3 * i + k as u32));
            let back = form.unbend(form.bend(p));
            assert!(
                (0..3).all(|k| (p[k] - back[k]).abs() < 2e-3),
                "{form:?} {p:?} {back:?}"
            );
        }
    }
}

/// Real pieces of one lattice, and what holds them where they touch.
#[test]
fn a_stud_stands_nailed_on_its_plate() {
    let plan = Plan {
        frames: vec![Frame::level([0.; 3])],
        ground: vec![0],
        seats: vec![
            Seat::new([0, 0, 0], [2400, 140, 38], Material::Pine),
            Seat::new([400, 0, 38], [38, 140, 2360], Material::Pine),
            // Over the edges of both.
            Seat::new([0, -12, 0], [1200, 12, 2400], Material::Plywood),
            Seat::new([438, 0, 38], [368, 140, 1200], Material::Glasswool),
        ],
        halls: Vec::new(),
    };
    let all = plan.built();
    let area = |a: u16, b: u16| {
        let joint = all.joints.iter().find(|j| j.of == [b, a]);
        joint.map(|j| (j.area * 1e6).round())
    };
    assert_eq!(area(0, 1), Some(38. * 140.));
    assert_eq!(area(0, 2), Some(1200. * 38.));
    assert_eq!(area(1, 2), Some(38. * 2360.));
    assert_eq!(area(1, 3), Some(140. * 1200.));
    let stud = &all.pieces[1];
    assert!((stud.mass(&plan) - 480. * 0.038 * 0.14 * 2.36).abs() < 1e-3);
    // One that lost voxels touches with what is left.
    let mut worn = *stud;
    let seat = stud.seat(&plan);
    for i in 0..seat.volume() {
        if seat.voxel(i)[0] == 0 {
            worn.cells.take(i);
        }
    }
    let mut pieces = all.pieces.clone();
    pieces[1] = worn;
    let less = Cluster::of(&plan, pieces, BTreeSet::new());
    let foot = less.joints.iter().find(|j| j.of == [1, 0]).unwrap();
    assert!((foot.area * 1e6 - 19. * 140.).abs() < 1.);
}

#[test]
fn an_arch_of_wedges_carries_itself() {
    // Half round, 2.4 m wide within, of 13 stones between two that hold it.
    let (n, inner, deep) = (13, 1.2_f32, 0.3_f32);
    let mut plan = Plan::new(Frame::level([0.; 3]));
    let step = std::f32::consts::PI / n as f32;
    let wide = |r: f32| 2. * r * (0.5 * step).tan();
    for i in 0..n {
        let turn = 0.5 * ((i as f32 + 0.5) * step - std::f32::consts::FRAC_PI_2);
        let level = [0., 0., 1.];
        plan.frames.push(Frame {
            at: level,
            turn: [0., turn.sin(), 0., turn.cos()],
        });
        let (foot, top) = (wide(inner), wide(inner + deep));
        let size = [top, 0.3, deep].map(|v| (v * 1e3) as i16);
        let at = [-size[0] / 2, 0, (inner * 1e3) as i16];
        let seat = Seat::new(at, size, Material::Limestone).form(Form::Wedge(foot / top));
        plan.seats.push(seat.on(i as u16 + 1));
    }
    // As wide as the wall that such an arch is in: a slim pillar tips over.
    for x in [-2700, 1200] {
        plan.seats
            .push(Seat::new([x, 0, 0], [1500, 300, 1000], Material::Limestone));
    }
    let mut all = plan.built();
    assert!(all.shed(true).is_empty());
    assert_eq!(all.joints.len(), n + 1 + 2);
    let worst = strains(&plan, &all).into_iter().fold(0., f64::max);
    assert!(worst < 0.85, "{worst}");
    // Without its keystone it falls.
    all.pieces.remove(n / 2);
    let mut all = Cluster::of(&plan, all.pieces, BTreeSet::new());
    assert!(fall(&plan, &mut all) > n / 2);
}

/// Whatever is built stands by itself, and no two of its pieces are in one
/// place.
#[test]
fn every_building_fits_and_stands() {
    for what in Building::ALL {
        building_fits_and_stands(what, 5);
    }
}

fn fit_and_stand(houses: impl Iterator<Item = House>) {
    for house in houses {
        building_fits_and_stands(Building::House(house), 5);
    }
}

// All of them take minutes where coverage is measured, and no test may take five. So
// these part them.
fn low(house: &House) -> bool {
    house.lift() == 0
}

fn deep(house: &House) -> bool {
    house.deep > House::PLAIN.deep
}

/// And some that a world has.
fn of_wood() -> impl Iterator<Item = House> {
    House::shapes().into_iter().chain((0..12).map(House::new))
}

#[test]
fn a_house_of_every_shape_fits_and_stands() {
    fit_and_stand(of_wood().filter(|house| low(house) && !deep(house)));
}

#[test]
fn a_deep_house_of_every_shape_fits_and_stands() {
    fit_and_stand(of_wood().filter(|house| low(house) && deep(house)));
}

#[test]
fn a_house_of_every_shape_with_two_storeys_fits_and_stands() {
    fit_and_stand(of_wood().filter(|house| !low(house)));
}

/// Each of those shapes with bricks outside.
fn of_bricks() -> impl Iterator<Item = House> {
    House::shapes().into_iter().map(|house| House {
        bricks: Some(FIRED),
        ..house
    })
}

#[test]
fn a_house_of_bricks_of_every_shape_fits_and_stands() {
    fit_and_stand(of_bricks().filter(|house| low(house) && !deep(house)));
}

#[test]
fn a_deep_house_of_bricks_of_every_shape_fits_and_stands() {
    fit_and_stand(of_bricks().filter(|house| low(house) && deep(house)));
}

#[test]
fn a_house_of_bricks_of_every_shape_with_two_storeys_fits_and_stands() {
    fit_and_stand(of_bricks().filter(|house| !low(house)));
}

#[test]
fn a_house_stands_without_the_bricks_in_front() {
    for house in [House::PLAIN, House::PLAIN.higher()] {
        let bricks = Some(FIRED);
        let plan = Building::House(House { bricks, ..house }).plan(5, Frame::level([0.; 3]));
        let count = |all: &Cluster| {
            let is_one = |p: &&Piece| p.seat(&plan).paint == FIRED;
            let bricks = all.pieces.iter().filter(is_one).count();
            [bricks, all.pieces.len() - bricks]
        };
        let mut all = plan.built();
        let was = count(&all);
        cut(&plan, &mut all, |p| (3.48..3.55).contains(&p[1]));
        let [bricks, _] = count(&all);
        fall(&plan, &mut all);
        let left = count(&all);
        assert!(
            bricks + 900 < was[0] && left[0] == bricks,
            "{left:?} of {was:?}"
        );
        assert!(left[1] * 20 > was[1] * 19, "{left:?} of {was:?}");
    }
}

#[test]
fn a_second_storey_outlives_a_hole_below_it_but_not_its_walls() {
    let house = House::PLAIN.higher();
    let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
    let [long, deep] = house.size();
    let above = |all: &Cluster| {
        let high = |p: &&Piece| p.center(&plan)[2] > 3.7;
        all.pieces.iter().filter(high).count()
    };
    let left = |out: &dyn Fn(V3) -> bool| {
        let mut all = plan.built();
        let was = above(&all);
        cut(&plan, &mut all, out);
        fall(&plan, &mut all);
        above(&all) as f32 / was as f32
    };
    // Whatever is this close to a place in its front wall.
    let hole = left(&|p| (p[0] - 2.3).hypot(p[1] - 3.63).hypot(p[2] - 1.9) < 1.2);
    assert!(hole > 0.95, "{hole}");
    let walls = left(&|p| {
        let outer = [(p[0], 0., long), (p[1], 3.5, deep)];
        let outer = outer
            .iter()
            .any(|&(v, lo, hi)| v < lo + 0.3 || v > hi - 0.3);
        outer && (1.1..3.4).contains(&p[2])
    });
    assert!(walls < 0.2, "{walls}");
}

#[test]
fn a_room_in_front_falls_without_its_walls_and_the_house_stands() {
    let house = House::angled();
    let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
    let [from, to] = house.ell().expect("it has one");
    let [west, east] = [from, to].map(|a| 0.05 + 1e-3 * f32::from(a));
    let street = 3.58 - 2.44;
    let count = |all: &Cluster| {
        let centers = all.pieces.iter().map(|p| p.center(&plan));
        let centers: Vec<_> = centers.collect();
        let roof = |p: &&V3| p[2] > 3.7 && p[1] < 3.2 && p[0] < east + 0.3;
        let own = centers.iter().filter(roof).count();
        [own, centers.iter().filter(|p| p[1] > 3.8).count()]
    };
    let mut all = plan.built();
    let was = count(&all);
    cut(&plan, &mut all, |p| {
        let side = p[0] < west + 0.3 || p[0] > east - 0.3;
        let outer = p[1] < street + 0.3 || side && p[1] < 3.4;
        outer && p[0] < east + 0.1 && (1.1..3.4).contains(&p[2])
    });
    fall(&plan, &mut all);
    let left = count(&all);
    assert!(left[0] * 5 < was[0], "{left:?} of {was:?}");
    assert!(left[1] * 20 > was[1] * 19, "{left:?} of {was:?}");
}

#[test]
fn every_village_building_fits_and_stands() {
    for what in Village::all().map(Building::Village) {
        for key in 5..8 {
            building_fits_and_stands(what, key);
        }
    }
}

#[test]
fn every_wall_between_fields_fits_and_stands() {
    let region = crate::settlement::Region::Meadow;
    for (cut, gate) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = Building::Fence(Fence { region, cut, gate });
        (5..12).for_each(|key| building_fits_and_stands(what, key));
    }
}

#[test]
fn every_gate_fits_and_stands_until_its_keystone_is_gone() {
    use crate::settlement::Region::*;
    for region in [Highlands, Steppe, Forest, Meadow] {
        for arch in [true, false] {
            let what = Building::Gate(Gate { region, arch });
            building_fits_and_stands(what, 5);
            let plan = what.plan(5, Frame::level([0.; 3]));
            // The way through it is as wide and high as the view through a gate.
            for seat in &plan.seats {
                let [lo, hi] = plan.box_of(seat);
                let (x, z) = (0.5 * (lo[0] + hi[0]) - 3.41, 0.5 * (lo[2] + hi[2]) - 0.21);
                let far = if z > 3.9 { x.hypot(z - 3.9) } else { x.abs() };
                // Only the braces of a beam are in it.
                let beam = !arch && (z > 3.9 || seat.material == Material::Oak);
                assert!(far > 2.5 || beam, "{seat:?}");
            }
            if !arch {
                continue;
            }
            let mut pieces = plan.built().pieces;
            let turned = |p: &Piece| p.seat(&plan).form != Form::Block;
            let ring: Vec<_> = (0..pieces.len()).filter(|&i| turned(&pieces[i])).collect();
            pieces.remove(ring[ring.len() / 2]);
            let mut left = Cluster::of(&plan, pieces, BTreeSet::new());
            assert!(fall(&plan, &mut left) > ring.len() / 2, "{region:?}");
        }
    }
}

/// From the smallest to the largest that a room may have.
#[test]
fn all_steps_and_podiums_fit_and_stand() {
    use StepsKind::*;
    let sizes = [
        (Flight, [3200, 9000, 1590]),
        (Flight, [2500, 800, 800]),
        (Flight, [4000, 2200, 2200]),
        (Tiers, [2500, 460, 800]),
        (Tiers, [4000, 1270, 2200]),
        (Tiers, [3100, 2050, 2190]),
        (Podium, [1600, 1600, 600]),
        (Podium, [3200, 2300, 1300]),
    ];
    for (kind, size) in sizes {
        let region = crate::settlement::Region::Meadow;
        let what = Building::Steps(Steps { region, size, kind });
        for key in 5..8 {
            building_fits_and_stands(what, key);
            // Each step is as high as the last one, and one walks up no more than 0.36 m.
            let plan = what.plan(key, Frame::level([0.; 3]));
            let tops = plan.seats.iter().map(|s| s.at[2] + s.size[2]);
            let tops: std::collections::BTreeSet<_> = tops.collect();
            let tops: Vec<_> = tops.into_iter().collect();
            assert_eq!(*tops.last().unwrap(), size[2] + 250);
            let rises = tops.windows(2).map(|t| t[1] - t[0]);
            match kind {
                Flight => rises.for_each(|rise| assert!((120..260).contains(&rise), "{rise}")),
                Tiers => rises.for_each(|rise| assert!(rise > 420, "{rise}")),
                Podium => {}
            }
        }
    }
}

fn building_fits_and_stands(what: Building, key: u32) {
    let begin = Instant::now();
    let plan = what.plan(key, Frame::level([0.; 3]));
    let lot = (what.size(), what.eaves() + 0.12, -0.01);
    fits_and_stands(&format!("{what:?}"), begin, plan, lot);
}

/// The lot is how long and deep it is, how far something may stick out there, and
/// how far down.
fn fits_and_stands(what: &str, begin: Instant, plan: Plan, lot: ([f32; 2], f32, f32)) {
    let seats: Vec<_> = (0..plan.seats.len() as u16).collect();
    assert!(seats.len() < 1 << 15, "{what}");
    plan.meet(&seats, 0, |a, b| {
        let [a, b] = [a, b].map(|i| &plan.seats[usize::from(i)]);
        if a.frame != b.frame || a.form != Form::Block || b.form != Form::Block {
            return;
        }
        let ([p, q], [r, s]) = (a.ends(), b.ends());
        let deep = (0..3).map(|k| q[k].min(s[k]) - p[k].max(r[k])).min();
        // A stone that is cut to fit shares its box with others.
        let whole = [a, b].iter().all(|s| s.cells.count() == s.volume());
        assert!(!whole || deep <= Some(1), "{what}: {a:?} {b:?}");
    });
    let ([long, deep], out, low) = lot;
    for seat in &plan.seats {
        let [lo, hi] = plan.box_of(seat);
        assert!(
            lo[0] > -out && lo[1] > -out && lo[2] > low,
            "{what}: {seat:?}"
        );
        assert!(hi[0] < long + out && hi[1] < deep + out, "{what}: {seat:?}");
    }
    // What one mesh of flames can draw.
    let fires = plan.fires(&plan.seats).len();
    assert!(fires <= 16, "{what}: {fires} fires");
    let mut all = plan.built();
    let (pieces, joints, mass) = (all.pieces.len(), all.joints.len(), all.mass(&plan) * 1e-3);
    let built = begin.elapsed();
    let floats: Vec<_> = all.shed(true).into_iter().flat_map(|c| c.pieces).collect();
    let seats = floats.iter().map(|p| p.seat(&plan));
    let seats: Vec<_> = seats.map(|s| (s.frame, s.material, s.at, s.size)).collect();
    assert!(seats.is_empty(), "{what}, {}: {seats:?}", seats.len());
    let strains = strains(&plan, &all);
    let most = (0..strains.len()).max_by(|&a, &b| strains[a].total_cmp(&strains[b]));
    let most = most.expect("a joint");
    let worst = strains[most];
    let seats = all.joints[most].of.map(|i| {
        let piece = all.pieces.get(usize::from(i))?;
        let s = piece.seat(&plan);
        Some((s.frame, s.material, s.at, s.size))
    });
    println!(
        "{what}: {pieces} pieces, {joints} joints, {mass:.0} t, worst {worst:.2}, {built:?} {:?}",
        begin.elapsed()
    );
    assert!(worst < 0.95, "{what}: {worst} between {seats:?}");
}

/// The drums of a column in the middle of the left flank of a temple, the lowest
/// first.
fn drums(plan: &Plan) -> Vec<u16> {
    let fluted = |s: &Seat| s.frame == 0 && matches!(s.form, Form::Round { flutes: 20, .. });
    let on = |k: usize, seat: &Seat| 2 * seat.at[k] + seat.size[k];
    let all = (0..plan.seats.len() as u16).filter(|&i| fluted(&plan.seats[usize::from(i)]));
    let all: Vec<_> = all.collect();
    let of = |i: &u16| &plan.seats[usize::from(*i)];
    let left = all.iter().map(|i| on(0, of(i))).min().unwrap();
    let mut row: Vec<_> = all.iter().map(|i| on(1, of(i))).collect();
    row.sort_unstable();
    let middle = row[row.len() / 2];
    let mine = |i: &&u16| on(0, of(i)) == left && on(1, of(i)) == middle;
    let mut out: Vec<_> = all.iter().filter(mine).copied().collect();
    out.sort_by_key(|i| of(i).at[2]);
    out
}

#[test]
fn a_column_without_a_drum_comes_down_drum_by_drum() {
    let plan = Building::Temple.plan(5, Frame::level([0.; 3]));
    let column = drums(&plan);
    assert_eq!(column.len(), 8);
    let mut all = plan.built();
    let pieces = all.pieces.iter().filter(|p| p.seat != column[2]);
    all = Cluster::of(&plan, pieces.copied().collect(), BTreeSet::new());
    // Five drums and both parts of the capital hang from the beam now. They fall
    // before anybody knows what carries how much.
    let single = |c: &Cluster| {
        assert_eq!(c.pieces.len(), 1);
        c.pieces[0].seat
    };
    let fell: Vec<u16> = all.shed(true).iter().map(single).collect();
    assert_eq!(fell.len(), 7);
    assert!(column[3..].iter().all(|seat| fell.contains(seat)));
    let mut load = Load::default();
    let settled = (0..3000).any(|_| {
        let parted = load.part(&plan, &mut all);
        all.shed(true);
        parted == Some(0)
    });
    assert!(settled, "it never comes to rest");
    // The two below stay, and so does most of the temple.
    let stands = |seat: &u16| all.pieces.iter().any(|p| p.seat == *seat);
    assert!(column[..2].iter().all(stands));
    let left = all.pieces.len() as f32 / plan.seats.len() as f32;
    println!("{:.0}% stand", 100. * left);
    assert!(left > 0.7, "{left}");
}

/// A blow that takes nothing off leaves every joint with the load that it had,
/// whichever of its two pieces was struck.
#[test]
fn what_is_left_of_a_piece_carries_on() {
    let plan = Building::Cottage.plan(3, Frame::level([0.; 3]));
    let mut all = plan.built();
    let mut load = Load::default();
    assert!((0..50).any(|_| load.part(&plan, &mut all) == Some(0)));
    // What each piece feels from each other one (N, Nm).
    let felt = |all: &Cluster| -> std::collections::BTreeMap<[u16; 2], [i64; 6]> {
        let seat = |p: u16| all.pieces.get(usize::from(p)).map_or(GROUND, |p| p.seat);
        let one = |j: &Joint| {
            let [a, b] = j.of.map(seat);
            [([a, b], 1.), ([b, a], -1.)].map(|(of, s)| (of, j.force.map(|v| (s * v * 1e3) as i64)))
        };
        all.joints.iter().flat_map(one).collect()
    };
    let was = felt(&all);
    assert!(was.values().flatten().any(|v| v.abs() > 1_000_000));
    for seat in 0..plan.seats.len() as u16 {
        if let Some(place) = all.pieces.iter().position(|p| p.seat == seat) {
            let piece = all.pieces[place];
            all.leave(&plan, vec![(place, vec![piece])]);
            // Not only in the end: struck from both sides, a wrong sign is gone.
            assert!(felt(&all) == was, "{seat}");
        }
    }
}

#[test]
fn what_breaks_at_once_is_joined_as_if_it_broke_piece_by_piece() {
    for kind in [
        Building::House(House::PLAIN),
        Building::Shop,
        Building::Castle,
    ] {
        let plan = kind.plan(5, Frame::level([0.; 3]));
        let mut whole = plan.built();
        let mut load = Load::default();
        assert!(
            (0..400).any(|_| load.settle(&plan, &mut whole)),
            "a balance"
        );
        // Every third piece breaks in two, and half of these lose one of them.
        let crack = |(place, piece): (usize, &Piece)| {
            let (first, half) = (piece.cells.iter(), piece.cells.count() / 2);
            let mut parts = [Cells::default(); 2];
            for (n, i) in first.enumerate() {
                parts[usize::from(n >= half)].put(i);
            }
            let parts = parts.map(|cells| Piece { cells, ..*piece });
            (place, parts[place % 2..].to_vec())
        };
        let pieces = whole.pieces.iter().enumerate();
        let broken: Vec<_> = pieces.step_by(3).map(crack).collect();
        let copy = || Cluster {
            pieces: whole.pieces.clone(),
            joints: whole.joints.clone(),
            ..Cluster::default()
        };
        let (mut once, mut each) = (copy(), copy());
        once.leave(&plan, broken.clone());
        for (place, parts) in broken {
            let piece = whole.pieces[place];
            let place = each.pieces.iter().position(|p| *p == piece);
            each.leave(&plan, vec![(place.expect("it is whole"), parts)]);
        }
        let known = |all: &Cluster| {
            let mm = |v: f32| (v * 1e3).round() as i64;
            let one = |j: &Joint| (all.seats(j), j.center.map(mm), mm(j.area), mm(j.left));
            let mut known: Vec<_> = all.joints.iter().map(one).collect();
            known.sort_unstable();
            known
        };
        assert!(once.joints.len() > whole.joints.len());
        assert_eq!(known(&once), known(&each));
        // What two stones pass on goes through what is left between them.
        let weight = |all: &Cluster| {
            let mut sum = BTreeMap::<_, f64>::new();
            for j in &all.joints {
                let down = if j.of[1] == GROUND
                    || all.seats(j)[0] == all.pieces[usize::from(j.of[0])].seat
                {
                    1.
                } else {
                    -1.
                };
                *sum.entry(all.seats(j)).or_default() += down * j.force[2];
            }
            sum
        };
        let (was, is) = (weight(&whole), weight(&once));
        for (of, down) in is.iter().filter(|(of, _)| of[0] != of[1]) {
            assert!((down - was[of]).abs() < 1., "{of:?} {down} {}", was[of]);
        }
    }
}

#[test]
fn a_building_learns_what_it_carries_and_keeps_that() {
    let plan = Building::Shop.plan(5, Frame::level([0.; 3]));
    let mut all = plan.built();
    let joints = all.joints.len();
    let mut load = Load::default();
    assert!((0..200).any(|_| load.settle(&plan, &mut all)), "a balance");
    assert_eq!(all.joints.len(), joints);
    // Who asks again has the answer at once.
    assert!(Load::default().settle(&plan, &mut all));
    // So has who strikes a stone out: only what is near has to give.
    let at = all.pieces[all.joints[joints / 2].of[0] as usize].center(&plan);
    all.shake(at);
    let calls = (1..100).find(|_| Load::default().part(&plan, &mut all) == Some(0));
    assert_eq!(calls, Some(1));
}

/// The middle of a whole piece is where the middles of its voxels are on average.
#[test]
fn a_whole_piece_has_the_middle_of_its_voxels() {
    for what in Building::ALL {
        let plan = what.plan(5, Frame::level([0.; 3]));
        for seat in &plan.seats {
            let mut sum = [0_f64; 3];
            for i in 0..seat.volume() {
                let at = seat.middle(i);
                sum = std::array::from_fn(|k| sum[k] + f64::from(at[k]));
            }
            let mean = sum.map(|v| (v / seat.volume() as f64) as f32);
            let off = (0..3).map(|k| (mean[k] - seat.center()[k]).abs());
            assert!(off.fold(0., f32::max) < 1e-3, "{what:?}: {seat:?} {mean:?}");
        }
    }
}

/// A charge breaks what is beside it. Further away its pressure only breaks a
/// pane.
#[test]
fn a_charge_breaks_panes_where_stones_stand() {
    let at = |x: i16, material| {
        let deep = if material == Material::Glass { 4 } else { 200 };
        Seat::new([x, 0, 0], [500, deep, 400], material)
    };
    let plan = Plan {
        frames: vec![Frame::level([0.; 3])],
        ground: vec![0],
        seats: vec![
            at(0, Material::Granite),
            at(500, Material::Glass),
            at(1000, Material::Sandstone),
            at(1500, Material::Sandstone),
        ],
        halls: Vec::new(),
    };
    let after = |far: f32| {
        let mut all = plan.built();
        let blow = Blow {
            at: [1., -far, 0.2],
            work: 90.,
        };
        all.blast(&plan, blow, |_| 0., 7);
        let whole = |s: u16| all.pieces.contains(&plan.whole(s));
        (all.joints.len(), [0, 1, 2, 3].map(whole))
    };
    let (joints, _) = after(100.);
    assert_eq!(joints, plan.built().joints.len());
    // The pane is gone, and with it what held it.
    let (left, whole) = after(2.8);
    assert_eq!(whole, [true, false, true, true]);
    assert!(left < joints);
    // Nothing holds on to anything.
    assert_eq!(after(0.3).0, 0);
}

/// A real stone breaks in faces. Nothing as thin as a voxel juts out of them.
#[test]
fn a_broken_stone_has_no_spurs() {
    let mut broken = 0;
    for key in 0..12 {
        let plan = plan(key);
        let mut all = plan.built();
        let at = [1.7, -0.4, 0.7];
        all.blast(&plan, Blow { at, work: 900. }, |_| 0., key);
        for piece in &all.pieces {
            let seat = piece.seat(&plan);
            if *piece == plan.whole(piece.seat) {
                continue;
            }
            broken += 1;
            let around = |cells: &Cells, i: usize| {
                let to = cell(seat, i);
                let off = |n| {
                    (0..3)
                        .map(|k| (cell(seat, n)[k] - to[k]).abs())
                        .sum::<i16>()
                };
                cells.iter().filter(|&n| off(n) == 1).count()
            };
            for i in piece.cells.iter() {
                let (now, once) = (around(&piece.cells, i), around(&seat.cells, i));
                assert!(now == 0 || 2 * now >= once, "{now} of {once} hold on");
            }
        }
    }
    assert!(broken > 100, "{broken}");
}

/// Grass grows up to its walls, but not through its yard.
#[test]
fn the_castle_stands_where_nothing_grows() {
    let covers = Building::Castle.covers();
    let plan = Building::Castle.plan(7, Frame::level([0.; 3]));
    for seat in &plan.seats {
        let [lo, hi] = plan.box_of(seat);
        let [x, y] = [0, 1].map(|k| 0.5 * (lo[k] + hi[k]));
        // Only its foundations, and not the heap outside of the breach, which
        // lies in the grass.
        if lo[2] > 0.5 * Building::Castle.depth() || x > castle::SIZE[0] - 1.9 {
            continue;
        }
        assert!(
            covers
                .iter()
                .any(|[from, to]| from[0] <= x && x <= to[0] && from[1] <= y && y <= to[1]),
            "{x} {y}"
        );
    }
}

#[test]
fn joints_are_the_same_however_many_goes_it_takes_to_find_them() {
    let plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
    let whole = plan.built();
    let parted: BTreeSet<_> = whole.joints.iter().step_by(9).map(|j| j.of).collect();
    let worn: BTreeMap<_, _> = whole.joints.iter().step_by(7).map(|j| (j.of, 99)).collect();
    let mut once = Cluster::of(&plan, whole.pieces.clone(), parted.clone());
    once.wear(&worn);
    let mut slow = Cluster::begun(&plan, whole.pieces, parted.clone());
    slow.wear(&worn);
    let mut goes = 0;
    while !slow.join(&plan, 7000) {
        // What is saved meanwhile is what it began with.
        assert!(slow.waits() && slow.gaps() == parted);
        assert_eq!(slow.worn().collect::<BTreeMap<_, _>>(), worn);
        goes += 1;
    }
    assert!(goes > 5 && !slow.waits() && !slow.join(&plan, 1));
    assert_eq!(format!("{:?}", slow.joints), format!("{:?}", once.joints));
}

/// A house of so many bays and storeys, as somebody would build it: what comes next, and
/// what it needs is there.
fn camp([wide, deep, storeys]: [i8; 3]) -> Vec<camp::Unit> {
    use camp::{Kind::*, Unit};
    let mut all: Vec<Unit> = Vec::new();
    let mut add = |kind, at, turn| {
        all.push(Unit {
            kind,
            at,
            turn,
            own: 0,
        })
    };
    let bays = || (0..deep).flat_map(move |y| (0..wide).map(move |x| [x, y]));
    for [x, y] in bays() {
        add(Foundation, [x, y, 0], 0);
    }
    add(Steps, [0, -1, 0], 0);
    for z in 0..storeys {
        for [x, y] in bays().filter(|_| z > 0) {
            // No flight stands over another one.
            if [x, y] == [(wide - 1) * (z % 2), 0] {
                add(Stairs, [x, y, z - 1], 0);
            } else {
                add(Floor, [x, y, z], 0);
            }
        }
        for turn in 0..4 {
            let long = if turn % 2 == 0 { wide } else { deep };
            for i in 0..long {
                let [x, y] = match turn {
                    0 => [i, 0],
                    1 => [wide - 1, i],
                    2 => [wide - 1 - i, deep - 1],
                    _ => [0, deep - 1 - i],
                };
                let kind = match (turn, i, z) {
                    (0, 0, 0) => Door,
                    _ if i % 2 == 0 => Window,
                    _ => Wall,
                };
                add(kind, [x, y, z], turn);
            }
        }
        for [x, y] in bays().filter(|[x, y]| *x > 0 && *y > 0) {
            add(Post, [x, y, z], 0);
        }
    }
    for y in 0..deep {
        add(Roof, [0, y, storeys - 1], 3);
        add(Roof, [1, y, storeys - 1], 1);
    }
    for (y, [left, right]) in [(0, [Right, Left]), (deep - 1, [Left, Right])] {
        add(left, [0, y, storeys - 1], 3);
        add(right, [1, y, storeys - 1], 1);
    }
    all
}

fn add(plan: &mut Plan, standing: &mut Cluster, unit: camp::Unit) -> Result<(), camp::No> {
    let mut trial = camp::Trial::new(plan, standing, 0, unit)?;
    while !trial.holds()? {}
    *plan = trial.build(standing);
    Ok(())
}

#[test]
fn what_players_build_stands() {
    for size in [[2, 1, 1], [2, 2, 2], [2, 3, 3]] {
        let begin = Instant::now();
        let what = format!("a camp {size:?}");
        let mut plan = Plan::new(Frame::level([7.; 3]));
        let mut standing = plan.built();
        for unit in camp(size) {
            let mut build = || add(&mut plan, &mut standing, unit);
            assert_eq!(build(), Ok(()), "{what}: {unit:?}");
            // It is there now.
            assert_eq!(build(), Err(camp::No::Taken), "{what}: {unit:?}");
        }
        // The same as if all of it had come at once.
        let all = |cluster: &Cluster| {
            let mut all: Vec<_> = cluster.joints.iter().map(|j| j.of).collect();
            all.sort_unstable();
            (cluster.pieces.clone(), all)
        };
        assert!(all(&standing) == all(&plan.built()), "{what}");
        fits_and_stands(&what, begin, plan, ([20.; 2], 0., 6.));
    }
}

#[test]
fn no_part_that_players_build_is_in_another() {
    let mut plan = Plan::new(Frame::level([7.; 3]));
    let mut standing = plan.built();
    for unit in camp([2, 2, 2]) {
        add(&mut plan, &mut standing, unit).unwrap();
    }
    let all: Vec<_> = (standing.pieces.iter())
        .map(|p| (p, plan.box_of(p.seat(&plan))))
        .collect();
    for (i, (a, here)) in all.iter().enumerate() {
        for (b, there) in &all[i + 1..] {
            let [s, t] = [a, b].map(|p| p.seat(&plan));
            // Rafters are let into what carries them.
            let joined = s.frame != t.frame && [s, t].iter().all(|s| s.material != Material::Steel);
            let within = camp::meet(*here, *there) && camp::overlap(&plan, [a, b]);
            assert!(joined || !within, "{:?}", [s, t].map(|s| (s.at, s.size)));
        }
    }
}

/// What stands beside it has nothing to do with it, whatever state that is in.
#[test]
fn a_camp_does_not_care_for_a_house_that_gives_way() {
    use camp::{Kind::*, Unit};
    let mut plan = Building::House(House::PLAIN).plan(5, Frame::level([0.; 3]));
    plan.join(Plan::new(Frame::level([40., 0., 0.])));
    let on = plan.frames.len() as u16 - 1;
    let mut standing = plan.built();
    // Its floor and all below that are gone.
    let left: Vec<_> = (standing.pieces.iter().copied())
        .filter(|p| p.center(&plan)[2] > 1.)
        .collect();
    standing = Cluster::of(&plan, left, BTreeSet::new());
    let gaps = BTreeSet::from([[3, 7]]);
    standing.parted = gaps.clone();
    let had = (standing.pieces.clone(), standing.joints.len());
    for (kind, turn) in [
        (Foundation, 0),
        (Wall, 0),
        (Door, 1),
        (Window, 2),
        (Wall, 3),
    ] {
        let unit = Unit {
            kind,
            at: [0; 3],
            turn,
            own: 0,
        };
        let mut trial = camp::Trial::new(&plan, &standing, on, unit).unwrap();
        while !trial.holds().unwrap() {}
        plan = trial.build(&mut standing);
    }
    assert!(standing.pieces.len() > had.0.len() + 150);
    assert!(standing.pieces.is_sorted());
    let first = standing
        .pieces
        .partition_point(|p| p.seat(&plan).frame != on);
    assert!(standing.pieces[..first] == had.0);
    let old = |j: &&Joint| usize::from(j.of[0]) < first;
    assert_eq!(standing.joints.iter().filter(old).count(), had.1);
    assert_eq!(standing.parted, gaps);
}

/// Whatever somebody tries, in whatever order: what is not refused stands, and what was
/// there before does so too.
#[test]
fn a_camp_grows_by_what_it_can_bear() {
    use camp::{Kind, Unit};
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    for seed in 0..6 {
        let mut random = Random::new(seed);
        let mut below = |n: usize| ((random.sample() * n as f32) as usize).min(n - 1);
        let mut plan = Plan::new(Frame::level([7.; 3]));
        let mut standing = plan.built();
        let mut slowest = Duration::ZERO;
        for i in 0..400 {
            let kinds = if i < 12 { &Kind::ALL[..1] } else { &Kind::ALL };
            let unit = Unit {
                kind: kinds[below(kinds.len())],
                at: [below(3), below(3), below(3)].map(|v| v as i8),
                turn: below(4) as u8,
                own: 0,
            };
            let begin = Instant::now();
            let built = add(&mut plan, &mut standing, unit);
            slowest = slowest.max(begin.elapsed());
            let what = format!("{:?} {:?}", built.err(), unit.kind);
            *all.entry(what).or_default() += 1;
            assert!(standing.shed(true).is_empty(), "{seed}: {unit:?}");
        }
        assert_eq!(standing.pieces.len(), plan.seats.len());
        let strains = strains(&plan, &standing);
        let worst = strains.into_iter().fold(0., f64::max);
        let count = plan.seats.len();
        println!("{seed}: {count} pieces, worst {worst:.2}, {slowest:?}");
        assert!(worst < 1., "{seed}: {worst}");
    }
    println!("{all:#?}");
}
