use super::{wall::wall, *};
use std::time::Instant;

/// Everyday wall of the tests: 8.4 m long, 3 m high.
fn plan(key: u32) -> Plan {
    wall(key, [-60, -4], [120, 42], 0.)
}

fn cut(plan: &Plan, all: &mut Cluster, out: impl Fn(V3) -> bool) {
    let kept: Vec<_> = all
        .pieces
        .iter()
        .filter(|p| !out(p.center(plan)))
        .copied()
        .collect();
    *all = Cluster::default();
    for piece in kept {
        all.lay(plan, piece);
    }
}

fn strains(plan: &Plan, all: &Cluster) -> Vec<f64> {
    let mut load = Load::default();
    let found = (0..20).find_map(|_| load.strains(plan, all));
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
                let v = seat.voxel(i);
                let cell: [i16; 3] = std::array::from_fn(|k| seat.at[k] + i16::from(v[k]));
                assert!(taken.insert(cell), "{key}: {cell:?}");
            }
        }
        // The high part has no gap in it.
        for x in 0..60 {
            for y in -4..4 {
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
    assert!(wire::pack_damage(plan, &all.pieces).is_empty());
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
    let data = wire::pack_damage(plan, &all.pieces);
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
    let mut again = Cluster {
        parted: all.parted.clone(),
        ..Cluster::default()
    };
    for piece in &all.pieces {
        again.lay(&plan, *piece);
    }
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
            for i in seat.cells.iter() {
                assert!(taken.insert((seat.frame, seat.cell(i))), "{seat:?}");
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
        let tie = Seat::new([0; 3], [2, cottage::DEEP - 2, 2], Material::Oak).size;
        let stays = |p: &&Piece| plan.seats[usize::from(p.seat)].size != tie;
        let mut loose = Cluster::default();
        for piece in all.pieces.iter().filter(stays) {
            loose.lay(&plan, *piece);
        }
        let without = worst(&plan, &loose);
        println!("{pieces} pieces, {joints} joints, {mass:.0} kg, {whole:.2}, {without:.2}");
        assert!(whole < 0.75 && without > 1.2);
    }
}

#[test]
fn a_roof_falls_when_nothing_carries_it() {
    let of = |plan: &Plan, all: &Cluster, frame| {
        let on = |p: &&Piece| plan.seats[usize::from(p.seat)].frame == frame;
        all.pieces.iter().filter(on).count()
    };
    for plan in cottages().take(8) {
        let without = |out: fn(V3) -> bool| {
            let mut all = plan.built();
            let on = plan.frames[0];
            cut(&plan, &mut all, |c| out(on.find(c)));
            let fell = fall(&plan, &mut all);
            (fell, of(&plan, &all, 1))
        };
        let roof = of(&plan, &plan.built(), 1);
        let door = without(|[x, y, z]| y > 3.9 && z < 2. && (1.6..2.6).contains(&x));
        assert!(door.0 < 6 && door.1 == roof, "a doorway stands: {door:?}");
        let walls = without(|[_, y, z]| !(0.4..3.9).contains(&y) && z < 2.7);
        // A rafter may stay on top of a gable.
        assert!(walls.1 < roof / 8, "the long walls carry it: {walls:?}");
    }
}

#[test]
fn a_beam_takes_a_few_blows() {
    let plan = cottages().next().unwrap();
    let mut blows = Vec::new();
    for (i, seat) in plan.seats.iter().enumerate() {
        if seat.material != Material::Oak || seat.size[seat.long()] < 30 {
            continue;
        }
        let mut all = Cluster::default();
        all.lay(&plan, plan.whole(i as u16));
        // Against its side, near the middle.
        let mut at = corner(seat.at);
        for (k, at) in at.iter_mut().enumerate() {
            let along = if k == seat.long() { 0.45 } else { 0.25 };
            *at += CELL * f32::from(seat.size[k]) * along;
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
            let at = corner(seat.cell(i)).map(|v| v + 0.5 * CELL);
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
