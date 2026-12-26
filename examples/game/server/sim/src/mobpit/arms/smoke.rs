//! Smoke (ARMS-REQ-015): the one shape of a smoke cloud, which the room and
//! every client place alike. The numbers are the cloud's row of
//! `client/src/mobpit/arms/grenades.json` (the row headed 101), read here and
//! by `client/src/mobpit/arms/smoke.ts`; `client/tests/smoke-cases.json` holds
//! answers both sides must give alike.
//!
//! **The shape.** A sphere centred `lift` above where the canister burst. Its
//! drawn radius grows from nothing at the burst, easing out, to half of
//! `across` at `grow_ms`, holds there for `hold_ms`, and is gone at once at
//! the end: `drawn(age)`. What blocks sight is the same sphere `margin`
//! smaller (`blocking(age)`): drawn opaque by every client at every setting,
//! with the soft dressing reaching beyond it, so a line sight calls blocked
//! is always hidden on screen too, and the dressing may hide a little more.
//!
//! **What it blocks.** A segment from outside the blocking sphere to outside
//! it is blocked when it passes through the sphere. A segment with an end
//! inside is blocked when it leaves the sphere or runs inside it farther
//! than `inside`: from within the smoke a fighter sees no farther than that,
//! and nobody sees them from outside. Rounds and blasts are never asked: they
//! pass through unchanged.
use super::grenades::TABLE;

/// The cloud's row: 101, the growth (ms), the hold after it (ms), the
/// drawn diameter when grown (cm), the centre's height above the burst (cm),
/// the margin between the drawn and the blocking sphere (cm), how far one
/// sees from inside (cm), the most live clouds of one fighter's and of one
/// room's (the oldest ends first).
const ROW: [i32; 12] = TABLE[4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloud {
    pub grow_ms: u64,
    pub hold_ms: u64,
    /// The drawn radius once grown (m).
    pub radius: f32,
    /// The centre stands this far above the burst (m).
    pub lift: f32,
    /// The blocking sphere is this much smaller than the drawn one (m).
    pub margin: f32,
    /// From inside the blocking sphere one sees no farther than this (m).
    pub inside: f32,
    pub per_fighter: usize,
    pub per_room: usize,
}

pub const CLOUD: Cloud = Cloud {
    grow_ms: ROW[1] as u64,
    hold_ms: ROW[2] as u64,
    radius: ROW[3] as f32 / 200.,
    lift: ROW[4] as f32 / 100.,
    margin: ROW[5] as f32 / 100.,
    inside: ROW[6] as f32 / 100.,
    per_fighter: ROW[7] as usize,
    per_room: ROW[8] as usize,
};

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Cloud {
    /// How long a cloud lives from its burst (ms): its growth, then its hold.
    pub fn life_ms(&self) -> u64 {
        self.grow_ms + self.hold_ms
    }

    /// The drawn radius `age_ms` after the burst: from nothing, easing out
    /// (1 − (1 − k)²), to `radius` at `grow_ms`; nothing before the burst or
    /// from the end of its life.
    pub fn drawn(&self, age_ms: f32) -> f32 {
        if !(0.0..self.life_ms() as f32).contains(&age_ms) {
            return 0.;
        }
        let k = (age_ms / self.grow_ms as f32).min(1.);
        self.radius * (1. - (1. - k) * (1. - k))
    }

    /// The radius that blocks sight then: the drawn one less the margin.
    pub fn blocking(&self, age_ms: f32) -> f32 {
        (self.drawn(age_ms) - self.margin).max(0.)
    }

    /// The centre of a cloud whose canister burst at `burst`.
    pub fn centre(&self, burst: [f32; 3]) -> [f32; 3] {
        [burst[0], burst[1], burst[2] + self.lift]
    }

    /// Whether a cloud centred at `centre`, `age_ms` old, hides `to` from `from` (both ways alike).
    pub fn blocks(&self, centre: [f32; 3], age_ms: f32, from: [f32; 3], to: [f32; 3]) -> bool {
        let r = self.blocking(age_ms);
        if r <= 0. || !r.is_finite() {
            return false;
        }
        let r2 = r * r;
        let (a, b) = (sub(from, centre), sub(to, centre));
        let d = sub(to, from);
        let (a_in, b_in) = (dot(a, a) < r2, dot(b, b) < r2);
        if a_in && b_in {
            return dot(d, d) > self.inside * self.inside;
        }
        if a_in || b_in {
            return true;
        }
        let n = dot(d, d);
        let k = if n > 1e-12 {
            (-dot(a, d) / n).clamp(0., 1.)
        } else {
            0.
        };
        let near = [a[0] + d[0] * k, a[1] + d[1] * k, a[2] + d[2] * k];
        dot(near, near) < r2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_grows_to_five_metres_within_a_second_and_a_half_and_holds_for_twelve() {
        assert_eq!(
            (CLOUD.grow_ms, CLOUD.hold_ms, CLOUD.life_ms()),
            (1500, 12_000, 13_500)
        );
        assert_eq!(CLOUD.drawn(0.), 0.);
        assert!(
            CLOUD.drawn(750.) > 1.8 && CLOUD.drawn(750.) < 2.,
            "three quarters grown at half time: {}",
            CLOUD.drawn(750.)
        );
        assert_eq!(
            (CLOUD.drawn(1500.) * 2., CLOUD.drawn(13_499.) * 2.),
            (5., 5.),
            "five metres across from 1.5 s to the end"
        );
        assert_eq!(
            (CLOUD.drawn(13_500.), CLOUD.drawn(-1.)),
            (0., 0.),
            "gone at once at its end"
        );
        let mut last = 0.;
        for ms in (0..1500).step_by(10) {
            let r = CLOUD.drawn(ms as f32);
            assert!(r >= last, "never shrinks while it grows");
            last = r;
        }
        assert_eq!(CLOUD.blocking(1500.), 2.5 - CLOUD.margin);
        assert_eq!(CLOUD.blocking(20.), 0., "a wisp blocks nothing");
    }

    #[test]
    fn a_line_through_a_cloud_is_blocked_and_one_past_it_is_not() {
        let c = [0., 0., 1.];
        let full = 5000.;
        // Through the middle, and through the blocking sphere near its edge.
        assert!(CLOUD.blocks(c, full, [-10., 0., 1.6], [10., 0., 1.6]));
        assert!(CLOUD.blocks(c, full, [-10., 2.2, 1.], [10., 2.2, 1.]));
        // Past it, inside only the drawn margin, and short of it.
        assert!(!CLOUD.blocks(c, full, [-10., 2.3, 1.], [10., 2.3, 1.]));
        assert!(!CLOUD.blocks(c, full, [-10., 0., 1.], [-3., 0., 1.]));
        // Before it has grown, and after its end.
        assert!(!CLOUD.blocks(c, 10., [-10., 0., 1.], [10., 0., 1.]));
        assert!(!CLOUD.blocks(c, 13_500., [-10., 0., 1.], [10., 0., 1.]));
        // From inside: out of it, blocked both ways; within it, blocked beyond `inside`.
        assert!(
            CLOUD.blocks(c, full, [0., 0., 1.], [10., 0., 1.])
                && CLOUD.blocks(c, full, [10., 0., 1.], [0., 0., 1.])
        );
        assert!(!CLOUD.blocks(c, full, [0., 0., 1.], [0.9, 0., 1.]));
        assert!(CLOUD.blocks(c, full, [0., 0., 1.], [1.1, 0., 1.]));
    }

    /// The answers the client's mirror must give (`smoke.ts`, `client/tests/smoke.test.mjs`): the drawn and
    /// blocking radius by age, and segments blocked or not at several ages, from outside and from inside.
    /// `SMOKE_CASES=write` rewrites the file after a deliberate change to the rules.
    #[test]
    fn the_shared_smoke_cases_are_the_rooms_own_answers() {
        let f = |v: f32| format!("{:.5}", v);
        let mut out = String::from("{\n\t\"radius\": [");
        let ages = [
            -5., 0., 100., 375., 750., 1125., 1499., 1500., 6000., 13_499., 13_500., 20_000.,
        ];
        let radius: Vec<String> = ages
            .iter()
            .map(|&a: &f32| format!("[{a}, {}, {}]", f(CLOUD.drawn(a)), f(CLOUD.blocking(a))))
            .collect();
        out += &radius.join(", ");
        out += "],\n\t\"blocks\": [";
        let c = [3., -2., 0.5];
        let segments: [([f32; 3], [f32; 3]); 10] = [
            ([-8., -2., 1.6], [14., -2., 1.6]),
            ([-8., 0.1, 1.5], [14., 0.1, 1.5]),
            ([-8., 0.4, 1.5], [14., 0.4, 1.5]),
            ([3., -12., 1.7], [3., 9., 0.2]),
            ([-8., -2., 1.5], [0.2, -2., 1.5]),
            ([3., -2., 1.6], [12., -2., 1.6]),
            ([3., -2., 1.6], [3.7, -2.4, 1.4]),
            ([3., -2., 1.6], [4.2, -2., 1.6]),
            ([3.5, -1.5, 5.], [3.5, -1.5, 7.]),
            ([-1., -2., 1.4], [7., -2., 1.4]),
        ];
        let blocks: Vec<String> = [300., 900., 1500., 8000., 13_600.]
            .iter()
            .flat_map(|&age| {
                segments.iter().map(move |&(a, b)| {
                    format!(
                        "[{age}, [{}, {}, {}], [{}, {}, {}], {}]",
                        a[0],
                        a[1],
                        a[2],
                        b[0],
                        b[1],
                        b[2],
                        CLOUD.blocks(CLOUD.centre(c), age, a, b)
                    )
                })
            })
            .collect();
        out += &blocks.join(",\n\t\t");
        out += &format!("],\n\t\"burst\": [{}, {}, {}]\n}}\n", c[0], c[1], c[2]);
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../client/tests/smoke-cases.json"
        );
        if std::env::var("SMOKE_CASES").as_deref() == Ok("write") {
            std::fs::write(file, &out).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(file).unwrap_or_default(),
            out,
            "the room's answers changed: SMOKE_CASES=write to accept"
        );
    }
}
