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

/// What falls until the rest holds.
fn fall(plan: &Plan, all: &mut Cluster) -> usize {
    let mut load = Load::default();
    let mut fell: usize = all.shed(true).iter().map(|c| c.pieces.len()).sum();
    for _ in 0..500 {
        if !load.part(plan, all) {
            return fell;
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
        let strains = Load::default().strains(&plan, &all);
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
    let plan = plan(3);
    let mut all = plan.built();
    assert!(wire::pack_damage(&plan, &all.pieces).is_empty());
    let mut loose = Vec::new();
    for i in 0..60 {
        let at = [2.5 * roll(5, i), -0.28, 0.2 + 2.4 * roll(6, i)];
        if let Some(hit) = all.piece_at(&plan, at, 0.2) {
            all.strike(&plan, hit, Blow { at, work: 30. }, i);
            loose.extend(all.shed(true));
        }
    }
    assert!(loose.len() > 10);
    let mut lying = Vec::new();
    let mut data = Vec::new();
    for (i, cluster) in loose.iter().enumerate() {
        lying.push(Loose {
            at: center(&plan, &cluster.pieces),
            turn: [0., 0., 0.6, 0.8],
            pieces: cluster.pieces.clone(),
        });
        wire::pack_loose(&plan, &lying[i], &mut data);
    }
    assert_eq!(wire::unpack_loose(&plan, &data), lying);
    for cluster in &loose {
        let data = wire::pack(&plan, &cluster.pieces);
        assert_eq!(wire::unpack(&plan, &data).unwrap(), cluster.pieces);
        assert!(wire::unpack(&plan, &data[..data.len() - 1]).is_none());
    }
    let sorted = |mut p: Vec<Piece>| {
        p.sort_by_key(|p| (p.seat, p.cells.0));
        p
    };
    let data = wire::pack_damage(&plan, &all.pieces);
    println!("{} bytes of damage", data.len());
    assert_eq!(
        sorted(wire::unpack_damage(&plan, &data)),
        sorted(all.pieces.clone())
    );
    // Bytes from anywhere do no harm.
    for i in 0..2000 {
        let junk: Vec<u8> = (0..i % 90).map(|k| variation(i * 91 + k) as u8).collect();
        wire::unpack_damage(&plan, &junk);
        wire::unpack(&plan, &junk);
        wire::unpack_loose(&plan, &junk);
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
