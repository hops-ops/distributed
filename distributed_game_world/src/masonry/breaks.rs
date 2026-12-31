//! How each material comes apart, in numbers.
use super::{material::LATHED, *};

/// What a sword gives (J).
const SWORD: f32 = 38.;

fn plan(seats: Vec<Seat>) -> Plan {
    Plan {
        frames: vec![Frame::level([0.; 3])],
        ground: vec![0],
        seats,
        halls: Vec::new(),
    }
}

/// Strike along y, always what is in front, until nothing is left in the way.
/// How many blows that takes.
fn hew(plan: &Plan, all: &mut Cluster, [x, z]: [f32; 2], key: u32) -> u32 {
    let first = |all: &Cluster| {
        let at = (-2..80).map(|y| [x, 0.01 * y as f32, z]);
        at.into_iter()
            .find_map(|at| Some((all.piece_at(plan, at, 0.01)?, at)))
    };
    for blow in 0..100 {
        let Some((hit, at)) = first(all) else {
            return blow;
        };
        all.strike(plan, hit, Blow { at, work: SWORD }, key * 100 + blow);
        all.shed(true);
    }
    panic!("it never gives");
}

/// A stud of a wall, lined, with wool beside it.
fn stud_wall() -> Plan {
    let mut seats = vec![
        Seat::new([0, 0, 0], [2438, 89, 38], Material::Pine),
        Seat::new([0, 0, 2400], [2438, 89, 38], Material::Pine),
    ];
    for i in 0..7 {
        seats.push(Seat::new([400 * i, 0, 38], [38, 89, 2362], Material::Pine));
    }
    for i in 0..6 {
        let at = [400 * i + 38, 0, 38];
        seats.push(Seat::new(at, [362, 89, 2362], Material::Glasswool));
    }
    for i in 0..2 {
        let at = [1219 * i, -13, 0];
        seats.push(Seat::new(at, [1219, 13, 2438], Material::Plasterboard));
    }
    plan(seats)
}

/// Two bricks thick, in a running bond.
fn brick_wall() -> Plan {
    let mut seats = Vec::new();
    for row in 0..30_i16 {
        for i in 0..10 {
            for side in 0..2 {
                let at = [225 * i + 112 * (row % 2), 112 * side, 75 * row];
                seats.push(Seat::new(at, [225, 112, 75], Material::Brick));
            }
        }
    }
    plan(seats)
}

/// Blows of a sword to a way through: a sheet, a stud, a wall of bricks and one
/// of large stones.
#[test]
fn what_is_stronger_takes_more_blows() {
    let mean = |plan: &Plan, at: [f32; 2], only: Option<Material>| {
        let of = |p: &Piece| only.is_none_or(|m| p.seat(plan).material == m);
        let pieces: Vec<_> = plan.built().pieces.into_iter().filter(of).collect();
        let blows: Vec<_> = (0..12)
            .map(|key| {
                let mut all = Cluster::of(plan, pieces.clone(), BTreeSet::new());
                hew(plan, &mut all, at, key)
            })
            .collect();
        println!("{blows:?}");
        blows.iter().sum::<u32>() as f32 / blows.len() as f32
    };
    let lined = stud_wall();
    let sheet = mean(&lined, [1., 1.2], Some(Material::Plasterboard));
    let wool = mean(&lined, [1., 1.2], None);
    let stud = mean(&lined, [0.819, 1.2], Some(Material::Pine));
    let brick = mean(&brick_wall(), [1., 1.13], None);
    let stones = wall::wall(4, [60, 42], Frame::level([0.; 3]));
    let stone = mean(&stones, [1.7, 1.3], None);
    println!(
        "{sheet:.1} sheet, {wool:.1} with wool, {stud:.1} stud, {brick:.1} brick, {stone:.1} stone"
    );
    assert_eq!(sheet, 1.);
    assert!(wool < 4., "{wool}");
    assert!((2.5..6.0).contains(&stud), "{stud}");
    assert!((3.0..8.0).contains(&brick), "{brick}");
    assert!(stone > 1.3 * brick, "{stone}");
}

/// A stud on two posts with a stone on its middle. It bears 3.65 kN there: a
/// bending moment of 40 MPa * 38 * 89² / 6 mm³, on 2.2 m.
#[test]
fn a_stud_that_carries_too_much_snaps_near_its_middle() {
    let with = |high: i16| {
        let post = |x| Seat::new([x, -31, 0], [100, 100, 500], Material::Oak);
        let plan = plan(vec![
            post(0),
            post(2300),
            Seat::new([0, 0, 500], [2400, 38, 89], Material::Pine),
            Seat::new([1000, -181, 589], [400, 400, high], Material::Granite),
        ]);
        let mut all = plan.built();
        let stone = all.pieces[3].mass(&plan);
        let mut load = Load::default();
        let broken = (0..50).find_map(|_| load.part(&plan, &mut all)).unwrap();
        let mut parts: Vec<_> = all.pieces.iter().filter(|p| p.seat == 2).collect();
        parts.sort_by(|a, b| a.center(&plan)[0].total_cmp(&b.center(&plan)[0]));
        let ends = parts.iter().map(|p| p.bounds(&plan));
        let ends = ends.map(|[lo, hi]| [lo[0], hi[0]]).collect::<Vec<_>>();
        println!("{stone:.0} kg: {broken} broken, {ends:?}");
        (broken, ends)
    };
    assert_eq!(with(480).0, 0, "204 kg are fine");
    let (_, ends) = with(1200);
    assert_eq!(ends.len(), 2, "509 kg are not");
    assert!((0.9..1.5).contains(&ends[0][1]), "{ends:?}");
}

/// A board nailed at one end, with a load on the other.
#[test]
fn nails_pull_out_before_a_board_breaks() {
    let plan = plan(vec![
        Seat::new([0, 0, 0], [140, 140, 1000], Material::Oak),
        Seat::new([0, 0, 1000], [900, 140, 25], Material::Pine),
        Seat::new([760, 0, 1025], [140, 140, 140], Material::Granite),
    ]);
    let mut all = plan.built();
    let mut load = Load::default();
    let broken = (0..50).find_map(|_| load.part(&plan, &mut all)).unwrap();
    println!(
        "{broken} broken, {:?} parted, {} pieces",
        all.parted,
        all.pieces.len()
    );
    assert!(all.parted.contains(&[0, 1]) && all.pieces.len() == 3);
}

/// What one blow of a sword leaves of a single piece in the middle of a wall.
fn once(material: Material, size: [i16; 3], key: u32) -> (Plan, Vec<Piece>) {
    let plan = plan(vec![Seat::new([0; 3], size, material)]);
    let mut all = plan.built();
    let at = [0.45, 0., 0.55].map(|v| v * 1e-3 * f32::from(size[0].max(size[2])));
    let at = [
        at[0].min(1e-3 * f32::from(size[0])),
        0.,
        at[2].min(1e-3 * f32::from(size[2])),
    ];
    let hit = all.piece_at(&plan, at, 0.05).unwrap();
    all.strike(&plan, hit, Blow { at, work: SWORD }, key);
    (plan, all.pieces)
}

#[test]
fn a_pane_shatters_at_once() {
    for key in 0..20 {
        let (plan, left) = once(Material::Glass, [900, 6, 1200], key);
        let all = 0.9 * 1.2 * 0.006 * 2500.;
        let mass: Vec<f32> = left.iter().map(|p| p.mass(&plan)).collect();
        let most = mass.iter().copied().fold(0., f32::max);
        println!(
            "{} left, {:.2} of {all:.1} kg, {most:.2} the largest",
            left.len(),
            mass.iter().sum::<f32>()
        );
        assert!((3..24).contains(&left.len()));
        assert!(mass.iter().sum::<f32>() < 0.5 * all && most < 0.3 * all);
    }
}

#[test]
fn a_brick_stays_whole_or_snaps_in_halves() {
    let mut halves = 0;
    for key in 0..200 {
        let (plan, left) = once(Material::Brick, [225, 112, 75], key);
        let whole = plan.whole(0).mass(&plan);
        let mass: f32 = left.iter().map(|p| p.mass(&plan)).sum();
        assert!(mass > 0.75 * whole, "{mass} of {whole} kg");
        assert!((1..=2).contains(&left.len()), "{}", left.len());
        halves += usize::from(left.len() == 2);
    }
    println!("{halves} of 200 snap");
    assert!((60..140).contains(&halves));
}

/// Cracks go from the hole to the edges. What is between them hangs on its
/// screws and on its paper, until a blow tears that.
#[test]
fn a_sheet_cracks_around_a_hole_as_large_as_what_hit_it() {
    let plan = stud_wall();
    let mut cracked = 0;
    for key in 0..40 {
        let mut all = plan.built();
        let at = [0.6, -0.013, 1.2];
        let hit = all.piece_at(&plan, at, 0.05).unwrap();
        let sheet = all.pieces[hit].seat;
        let whole = plan.whole(sheet).mass(&plan);
        all.strike(&plan, hit, Blow { at, work: 60. }, key);
        let fell = all.shed(true);
        let parts = all.pieces.iter().filter(|p| p.seat == sheet);
        let mass: Vec<_> = parts.map(|p| p.mass(&plan) / whole).collect();
        let hole = (1. - mass.iter().sum::<f32>()) * 1.219 * 2.438;
        println!("{hole:.3} m² gone, {mass:.2?} stay, {} fell", fell.len());
        assert!((0.01..0.12).contains(&hole) && fell.is_empty());
        let on_paper = all.joints.iter().filter(|j| *j.bond == material::PAPER);
        if mass.len() > 1 {
            assert!(on_paper.count() + 1 >= mass.len());
            // Built again from what was saved, it hangs together as before.
            let again = Cluster::of(&plan, all.pieces.clone(), all.parted.clone());
            assert_eq!(again.joints.len(), all.joints.len());
            assert!(mass.iter().all(|&m| m < 0.7), "{mass:?}");
            cracked += 1;
        }
    }
    println!("{cracked} of 40 cracked");
    assert!((8..32).contains(&cracked));
}

/// Old plaster on a batten, like in the shop.
fn plaster() -> Plan {
    let mut sheet = Seat::new([0, 20, 50], [1200, 12, 1600], Material::Plasterboard);
    sheet.paint = LATHED;
    plan(vec![
        Seat::new([0, -100, 0], [1200, 100, 1700], Material::Oak),
        Seat::new([300, 0, 760], [600, 20, 80], Material::Pine),
        sheet,
    ])
}

/// How wide each part is that came down (m).
fn wide(plan: &Plan, fell: Vec<Cluster>) -> Vec<f32> {
    let fell = fell.into_iter().flat_map(|c| c.flake(plan));
    let long = fell.map(|c| {
        let [lo, hi] = c.pieces[0].bounds(plan);
        f32::max(hi[0] - lo[0], hi[2] - lo[2])
    });
    long.collect()
}

#[test]
fn old_plaster_comes_off_in_plates() {
    let plan = plaster();
    for key in 0..20 {
        let mut all = plan.built();
        let at = [0.3, 0.032, 1.1];
        let hit = all.piece_at(&plan, at, 0.05).unwrap();
        all.strike(&plan, hit, Blow { at, work: SWORD }, key);
        let some = wide(&plan, all.shed(true));
        println!("{some:.2?}");
        assert!((1..8).contains(&some.len()));
        assert!(some.iter().all(|w| (0.1..0.56).contains(w)), "{some:?}");
    }
    // When its batten gives way, all of it comes down.
    let mut all = plan.built();
    let batten = all
        .joints
        .iter()
        .position(|j| j.of == [1, 0] || j.of == [0, 1]);
    all.part(batten.unwrap());
    let rest = wide(&plan, all.shed(true));
    println!("{rest:.2?}");
    assert!(rest.len() > 12);
}

#[test]
fn wool_tears_out_in_a_light_tuft() {
    for key in 0..20 {
        let (plan, left) = once(Material::Glasswool, [362, 89, 2362], key);
        let least = left.iter().map(|p| p.mass(&plan)).fold(f32::MAX, f32::min);
        println!("{} parts, {least:.3} kg", left.len());
        assert!(left.len() >= 2 && least < 0.4);
    }
}

#[test]
fn iron_never_cracks() {
    for key in 0..200 {
        let (plan, left) = once(Material::Iron, [900, 20, 20], key);
        assert_eq!(left, [plan.whole(0)]);
    }
}

#[test]
fn a_sword_only_chips_a_large_stone() {
    for key in 0..200 {
        let (plan, left) = once(Material::Limestone, [900, 450, 450], key);
        let whole = plan.whole(0).mass(&plan);
        let mass: f32 = left.iter().map(|p| p.mass(&plan)).sum();
        assert!(left.len() == 1 && mass > 0.97 * whole);
    }
}

/// Drums of a column, each 0.4 m high, with a heavy stone on top.
fn column(drums: i16) -> Plan {
    let drum = |i| Seat::new([0, 0, 400 * i], [700, 700, 400], Material::Marble);
    let load = Seat::new(
        [-650, -650, 400 * drums],
        [2000, 2000, 900],
        Material::Granite,
    );
    plan((0..drums).map(drum).chain([load]).collect())
}

fn settled(plan: &Plan) -> Cluster {
    let (mut all, mut load) = (plan.built(), Load::default());
    assert!((0..100).any(|_| load.settle(plan, &mut all)));
    all
}

#[test]
fn what_weighs_on_a_stone_holds_it() {
    let plan = column(4);
    let blows = |mut all: Cluster| {
        let blow = Blow {
            at: [0.35, 0., 0.8],
            work: SWORD,
        };
        (1..200).find(|&key| {
            all.strike(&plan, 1, blow, key);
            !all.shed(true).is_empty()
        })
    };
    // Nothing is known of what weighs on it yet, as if that was nothing.
    let (loose, firm) = (blows(plan.built()), blows(settled(&plan)));
    println!("{loose:?} blows, {firm:?} below a load");
    assert!(loose.is_some_and(|n| n < 4), "{loose:?}");
    assert!(firm.is_none_or(|n| n > 20), "{firm:?}");
}

#[test]
fn parts_of_a_stone_share_what_it_carried() {
    let plan = column(4);
    let mut all = settled(&plan);
    // What the joints of all parts of a drum pass on to the one above it, about
    // the middle of the column.
    let passes = |all: &Cluster| {
        let mut sum = [0.; 6];
        for joint in &all.joints {
            let [a, b] = joint
                .of
                .map(|p| all.pieces.get(usize::from(p)).map(|p| p.seat));
            let sign = match (a, b) {
                (Some(1), Some(2)) => 1.,
                (Some(2), Some(1)) => -1.,
                _ => continue,
            };
            let [x, y, z, a, b, c] = joint.force.map(|v| sign * v as f32);
            let off = [joint.center[0] - 0.35, joint.center[1] - 0.35, 0.];
            let turn = cross(off, [x, y, z]);
            let all = [x, y, z, a + turn[0], b + turn[1], c + turn[2]];
            sum.iter_mut().zip(all).for_each(|(sum, v)| *sum += v);
        }
        sum
    };
    let before = passes(&all);
    let whole = plan.whole(1);
    let half = |side: bool| {
        let mut cells = Cells::default();
        let seat = whole.seat(&plan);
        let of = whole.cells.iter();
        of.filter(|&i| (seat.middle(i)[0] > 0.2) == side)
            .for_each(|i| cells.put(i));
        Piece { cells, ..whole }
    };
    let place = all.pieces.iter().position(|p| p.seat == 1).unwrap();
    all.leave(&plan, vec![(place, vec![half(false), half(true)])]);
    let after = passes(&all);
    println!("{before:.0?} {after:.0?}");
    assert!(before[2].abs() > 9e4);
    assert!((0..6).all(|k| (before[k] - after[k]).abs() < 1e-3 * before[2].abs()));
}

/// Its weight holds a crack shut that goes across.
#[test]
fn a_cracked_drum_stays_up() {
    let plan = column(4);
    let mut all = settled(&plan);
    let place = all.pieces.iter().position(|p| p.seat == 1).unwrap();
    let whole = plan.whole(1);
    let half = |side: bool| {
        let (mut cells, seat) = (Cells::default(), whole.seat(&plan));
        let of = whole.cells.iter();
        of.filter(|&i| (seat.middle(i)[2] > 0.6) == side)
            .for_each(|i| cells.put(i));
        Piece { cells, ..whole }
    };
    all.leave(&plan, vec![(place, vec![half(false), half(true)])]);
    let mut load = Load::default();
    let broken = (0..100).find_map(|_| load.part(&plan, &mut all));
    assert_eq!(broken, Some(0));
    assert!(all.shed(true).is_empty() && all.pieces.len() == 6);
}
