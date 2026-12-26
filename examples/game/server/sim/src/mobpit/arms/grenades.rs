//! Grenades (ARMS-REQ-014): the numbers the room and every client share, and
//! the rules both apply. The table is `client/src/mobpit/arms/grenades.json`,
//! read here and by `client/src/mobpit/arms/thrown.ts`;
//! `client/tests/grenade-cases.json` holds answers both sides must give alike.
//! A grenade's arc is flown with `ballistics::Flight`, the one gravity step:
//! nothing here integrates.
//!
//! The rules, all starting values the owner may change by amending the spec:
//!
//! - **Leaving a surface.** The part of the velocity along the surface's
//!   normal is turned back and kept by the restitution; the part along the
//!   surface is kept by `keep` (friction). A grenade that would leave a floor
//!   (a normal more up than 0.6) slower than `rest` comes to rest there: it
//!   never hops in place for ever.
//! - **A blast** wounds by the distance from its centre to the nearest part of
//!   a body it can reach: `centre` points at the centre, falling in a straight
//!   line to nothing at `radius`. A part is reached when the line from the
//!   centre to it meets nothing solid. A body partly behind cover is wounded
//!   for the nearest part that shows; wholly behind it, not at all.
use crate::mobpit::arms::regions::{Capsule, Part, Shape, CAPSULES};

/// Rows: the fragmentation grenade, the sticky grenade and the smoke
/// canister (ARMS-REQ-015), then the pouch (100) and the smoke cloud (101,
/// read by `smoke.rs`). A grenade's row: kind, fuse (ms), the fuse runs from
/// (0 the pin, 1 the moment it stops: sticks, or comes to rest), overhand
/// and lobbed speed (cm/s), restitution and the
/// share kept along a surface (permille), the speed below which it rests on a
/// floor (cm/s), points at the centre of the blast, the blast's reach (cm),
/// whether it sticks (0 or 1), and the longest it may fly before it is gone
/// unburst (ms). A canister's blast is nothing (centre and reach 0): it
/// lays smoke where it bursts. The pouch's row: 100, grenades a round,
/// live grenades a fighter may have, the hold a client may claim past what
/// the room saw (ms), the reach of the marker that warns of a live grenade
/// (cm), and smoke canisters a round.
pub(crate) const TABLE: [[i32; 12]; 5] =
    include!("../../../../../client/src/mobpit/arms/grenades.json");
/// How many of the table's rows are grenades.
const GRENADES: usize = 3;

pub const FRAG: u8 = 0;
pub const STICKY: u8 = 1;
/// The smoke canister (ARMS-REQ-015): thrown like a grenade, it lays a cloud where it bursts (`smoke.rs`).
pub const SMOKE: u8 = 2;
/// A floor, for coming to rest: a normal at least this much up.
pub const FLOOR: f32 = 0.6;
/// How far off a surface a grenade sits once it meets one (m): its own radius.
pub const GAP: f32 = 0.04;
/// The most times one grenade leaves a surface: after that it rests where it is.
pub const BOUNCES: u8 = 12;
/// A blast's centre stands this far off the surface it lies on, so the line
/// to a body does not graze the ground it lies on (m).
pub const LIFT: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grenade {
    pub kind: u8,
    pub fuse_ms: u64,
    /// The fuse is lit when the grenade stops (sticks, or comes to rest), not at the pin: it cannot be cooked.
    pub lit_on_sticking: bool,
    pub overhand: f32,
    pub lob: f32,
    pub restitution: f32,
    pub keep: f32,
    pub rest: f32,
    pub centre: f32,
    pub radius: f32,
    pub sticks: bool,
    pub flight_ms: u64,
}

impl Grenade {
    pub fn of(kind: u8) -> Option<Self> {
        let r = TABLE
            .iter()
            .take(GRENADES)
            .find(|r| r[0] == i32::from(kind))?;
        Some(Self {
            kind,
            fuse_ms: r[1] as u64,
            lit_on_sticking: r[2] == 1,
            overhand: r[3] as f32 / 100.,
            lob: r[4] as f32 / 100.,
            restitution: r[5] as f32 / 1000.,
            keep: r[6] as f32 / 1000.,
            rest: r[7] as f32 / 100.,
            centre: r[8] as f32,
            radius: r[9] as f32 / 100.,
            sticks: r[10] == 1,
            flight_ms: r[11] as u64,
        })
    }

    /// The room's own throwing speed (m/s): overhand, or lobbed.
    pub fn speed(&self, lob: bool) -> f32 {
        if lob {
            self.lob
        } else {
            self.overhand
        }
    }

    /// Points a blast takes from a part `distance` metres from its centre:
    /// `centre` there, falling in a straight line to nothing at `radius`.
    pub fn harm(&self, distance: f32) -> u8 {
        if distance.partial_cmp(&self.radius) != Some(std::cmp::Ordering::Less) {
            return 0;
        }
        let share = 1. - distance.max(0.) / self.radius;
        (self.centre * share).round().clamp(1., 255.) as u8
    }

    /// The velocity a grenade leaves a surface with (outward normal `n`), or
    /// None when it comes to rest there.
    pub fn bounce(&self, v: [f32; 3], n: [f32; 3]) -> Option<[f32; 3]> {
        let into = dot(v, n);
        let along = [v[0] - n[0] * into, v[1] - n[1] * into, v[2] - n[2] * into];
        let off = -into.min(0.) * self.restitution;
        if n[2] >= FLOOR && off < self.rest {
            return None;
        }
        Some([
            along[0] * self.keep + n[0] * off,
            along[1] * self.keep + n[1] * off,
            along[2] * self.keep + n[2] * off,
        ])
    }
}

/// What the pouch holds and allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pouch {
    /// Grenades a round, fragmentation and sticky together.
    pub stock: u8,
    /// Smoke canisters a round, apart from the grenades (ARMS-REQ-018 names them apart).
    pub smoke: u8,
    /// Live grenades one fighter may have at once: in the hand, flying, stuck or at rest.
    pub live: usize,
    /// How much longer than the room saw a client may say it held a grenade (ms).
    pub slack_ms: u64,
    /// How near a live grenade shows a direction marker (m).
    pub marker: f32,
}

pub const POUCH: Pouch = Pouch {
    stock: TABLE[GRENADES][1] as u8,
    live: TABLE[GRENADES][2] as usize,
    slack_ms: TABLE[GRENADES][3] as u64,
    marker: TABLE[GRENADES][4] as f32 / 100.,
    smoke: TABLE[GRENADES][5] as u8,
};

impl Grenade {
    /// Whether this is the smoke canister: it lays smoke where it bursts and wounds nobody.
    pub fn smoke(&self) -> bool {
        self.kind == SMOKE
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// The point of a capsule's axis nearest `p`, both in the same frame.
fn axis_nearest(c: &Capsule, p: [f32; 3]) -> [f32; 3] {
    let ab = sub(c.b, c.a);
    let n = dot(ab, ab);
    let k = if n > 1e-12 {
        (dot(sub(p, c.a), ab) / n).clamp(0., 1.)
    } else {
        0.
    };
    [c.a[0] + ab[0] * k, c.a[1] + ab[1] * k, c.a[2] + ab[2] * k]
}

/// Where a blast at `at` reaches a body standing on `feet` posed as `shape`:
/// for each capsule, the point of its axis nearest the blast, then its two
/// ends, each tried with `clear(from, to)` (nothing solid between); a capsule
/// is reached at the first of those that is clear, at that point's distance
/// less the capsule's radius. Returns the nearest reached capsule's distance
/// and its part, or None when cover hides every capsule. Capsules beyond
/// `reach` are not tried.
pub fn exposure(
    at: [f32; 3],
    feet: [f32; 3],
    shape: &Shape,
    reach: f32,
    clear: impl Fn([f32; 3], [f32; 3]) -> bool,
) -> Option<(f32, Part)> {
    let local = sub(at, feet);
    let mut best: Option<(f32, Part)> = None;
    for (i, c) in shape.capsules.iter().enumerate() {
        for p in [axis_nearest(c, local), c.a, c.b] {
            let d = (length(sub(p, local)) - c.radius).max(0.);
            if d >= reach || best.is_some_and(|b| d >= b.0) {
                continue;
            }
            if clear(at, [p[0] + feet[0], p[1] + feet[1], p[2] + feet[2]]) {
                best = Some((d, CAPSULES[i]));
                break;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::arms::regions::{regions, Stance};

    #[test]
    fn the_table_holds_both_grenades_and_the_pouch() {
        let frag = Grenade::of(FRAG).unwrap();
        let sticky = Grenade::of(STICKY).unwrap();
        let smoke = Grenade::of(SMOKE).unwrap();
        assert_eq!(
            (frag.fuse_ms, frag.lit_on_sticking, frag.sticks),
            (3500, false, false)
        );
        assert_eq!(
            (sticky.fuse_ms, sticky.lit_on_sticking, sticky.sticks),
            (2000, true, true)
        );
        assert_eq!(
            (
                smoke.fuse_ms,
                smoke.lit_on_sticking,
                smoke.sticks,
                smoke.smoke()
            ),
            (500, true, false, true)
        );
        assert_eq!(
            (smoke.harm(0.), smoke.radius),
            (0, 0.),
            "a canister wounds nobody"
        );
        assert_eq!((frag.centre, frag.radius), (140., 6.));
        assert!(
            Grenade::of(3).is_none() && Grenade::of(100).is_none() && Grenade::of(101).is_none(),
            "the pouch and the cloud are no grenade"
        );
        assert_eq!(
            (
                POUCH.stock,
                POUCH.live,
                POUCH.slack_ms,
                POUCH.marker,
                POUCH.smoke
            ),
            (2, 4, 150, 8., 1)
        );
    }

    #[test]
    fn a_bounce_turns_back_and_rests_on_a_floor() {
        let frag = Grenade::of(FRAG).unwrap();
        // Hard into the floor: back up at 0.4 of its speed in, along at 0.6.
        let out = frag.bounce([5., 0., -10.], [0., 0., 1.]).unwrap();
        assert!(
            (out[0] - 3.).abs() < 1e-5 && (out[2] - 4.).abs() < 1e-5,
            "{out:?}"
        );
        // Softly: it rests.
        assert!(frag.bounce([5., 0., -3.], [0., 0., 1.]).is_none());
        // Against a wall it never rests, however slowly.
        assert!(frag.bounce([-0.5, 0., 0.], [1., 0., 0.]).is_some());
    }

    /// The answers the client's mirror must give (`thrown.ts`, `field-arms.test.mjs`):
    /// the blast's falloff, bounces and what a blast reaches of a body in the open
    /// and behind a low wall. `GRENADE_CASES=write` rewrites the file after a
    /// deliberate change to the rules.
    #[test]
    fn the_shared_grenade_cases_are_the_rooms_own_answers() {
        let frag = Grenade::of(FRAG).unwrap();
        let mut out = String::from("{\n\t\"harm\": [");
        let harm: Vec<String> = [0., 0.5, 1., 1.7, 3., 4.5, 5.9, 6., 7.]
            .iter()
            .map(|&d: &f32| format!("[{d}, {}]", frag.harm(d)))
            .collect();
        out += &harm.join(", ");
        out += "],\n\t\"bounce\": [";
        let cases: [([f32; 3], [f32; 3]); 5] = [
            ([5., 0., -10.], [0., 0., 1.]),
            ([5., 0., -3.], [0., 0., 1.]),
            ([-6., 2., -1.], [1., 0., 0.]),
            ([3., 4., -8.], [0., 0.6, 0.8]),
            ([0., -9., 2.], [0., 1., 0.]),
        ];
        let f = |v: f32| format!("{:.5}", v);
        let bounce: Vec<String> = cases
            .iter()
            .map(|&(v, n)| {
                let got = frag.bounce(v, n).map_or("null".into(), |o| {
                    format!("[{}, {}, {}]", f(o[0]), f(o[1]), f(o[2]))
                });
                format!(
                    "[[{}, {}, {}], [{}, {}, {}], {got}]",
                    v[0], v[1], v[2], n[0], n[1], n[2]
                )
            })
            .collect();
        out += &bounce.join(", ");
        out += "],\n\t\"exposure\": [";
        // A body standing at the origin facing east; blasts around it. A wall, when there is one, is the
        // plane x = 1 from the ground to 0.9 m: a line crossing it below that is stopped.
        let shape = regions(Stance::Standing, 1.74, 0.);
        let wall = |from: [f32; 3], to: [f32; 3]| {
            if (from[0] - 1.) * (to[0] - 1.) >= 0. {
                return true;
            }
            let k = (1. - from[0]) / (to[0] - from[0]);
            from[2] + (to[2] - from[2]) * k > 0.9
        };
        let blasts: [([f32; 3], bool); 6] = [
            ([3., 0., 0.1], false),
            ([3., 0., 0.1], true),
            ([0., 2., 0.1], false),
            ([5.5, 1., 0.5], false),
            ([1.5, 0., 0.05], true),
            ([0., 0., 3.], false),
        ];
        let exposure: Vec<String> = blasts
            .iter()
            .map(|&(at, walled)| {
                let got = exposure(at, [0.; 3], &shape, frag.radius, |a, b| {
                    !walled || wall(a, b)
                });
                let answer = got.map_or("null".into(), |(d, part)| {
                    format!("[{}, {}]", f(d), part as u8)
                });
                format!("[[{}, {}, {}], {walled}, {answer}]", at[0], at[1], at[2])
            })
            .collect();
        out += &exposure.join(", ");
        out += "]\n}\n";
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../client/tests/grenade-cases.json"
        );
        if std::env::var("GRENADE_CASES").as_deref() == Ok("write") {
            std::fs::write(file, &out).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(file).unwrap_or_default(),
            out,
            "the room's answers changed: GRENADE_CASES=write to accept"
        );
    }
}
