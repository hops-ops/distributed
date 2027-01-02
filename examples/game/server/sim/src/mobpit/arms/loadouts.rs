//! Abstract game slots in Drowned Works order. Slots never encode wardrobe IDs.

pub const SLOTS: [&str; 10] = [
    "fists", "sword", "pistol", "rifle", "assault", "shotgun", "spatula", "hammer", "laser",
    "launcher",
];
/// The beam carbine. It heats instead of emptying, so it carries no rounds.
pub const LASER: u8 = 8;
/// The rocket launcher. What its round meets sets off the warhead, and that is
/// what does the harm (`rooms`' zone/blast.rs).
pub const LAUNCHER: u8 = 9;

/// What the room and the client must agree on, one row per firearm: slot,
/// milliseconds between rounds, pellets, damage near and far, falloff start
/// and end (m), range (m), head and limb percent, milliseconds before a
/// reload seats its rounds, reflections, heat per shot (permille),
/// milliseconds to draw it and to put it away, and its muzzle
/// speed (m/s, 0 for a beam, which arrives at once) and penetration (mm of
/// timber a round can pass through, `ballistics::cost`).
///
/// After the firearms, rows headed 100 and up are the attachments
/// (`Attachment`): the same table, read here and by
/// `client/src/mobpit/arms/attachments.ts`.
const BALLISTICS: [[i32; 17]; 12] =
    include!("../../../../../client/src/mobpit/arms/ballistics.json");
/// How many of the table's rows are firearms; the rest are attachments.
const FIREARMS: usize = 6;

/// Where a round landed on an upright body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Body,
    Head,
    Limb,
}
impl Zone {
    /// From the height of the strike as a fraction of the body.
    pub fn at(fraction: f32) -> Self {
        if fraction > 0.845 {
            Self::Head
        } else if fraction < 0.46 {
            Self::Limb
        } else {
            Self::Body
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ballistics {
    pub slot: u8,
    pub interval_ms: u64,
    pub pellets: u8,
    pub damage: [f32; 2],
    pub falloff: [f32; 2],
    pub range: f32,
    pub head: f32,
    pub limb: f32,
    pub reload_ms: u64,
    pub bounces: u8,
    /// Share of the heat ceiling one shot adds. Zero for cartridge arms.
    pub heat: f32,
    /// How long the weapon takes to come up, and to go down before another rises.
    pub draw_ms: u64,
    pub put_away_ms: u64,
    /// Metres a second a round leaves at (0: a beam, judged at once), and the
    /// millimetres of timber it can pass through.
    pub speed: f32,
    pub penetration: f32,
    /// Rounds the magazine holds (0 for a beam, which heats instead).
    pub magazine: u8,
}
impl Ballistics {
    pub fn of(slot: u8) -> Option<Self> {
        let r = BALLISTICS
            .iter()
            .take(FIREARMS)
            .find(|r| r[0] == i32::from(slot))?;
        Some(Self {
            slot,
            interval_ms: r[1] as u64,
            pellets: r[2] as u8,
            damage: [r[3] as f32, r[4] as f32],
            falloff: [r[5] as f32, r[6] as f32],
            range: r[7] as f32,
            head: r[8] as f32 / 100.,
            limb: r[9] as f32 / 100.,
            reload_ms: r[10] as u64,
            bounces: r[11] as u8,
            heat: r[12] as f32 / 1000.,
            draw_ms: r[13] as u64,
            put_away_ms: r[14] as u64,
            speed: r[15] as f32,
            penetration: r[16] as f32,
            magazine: store(slot).map_or(0, |i| MAGAZINES[i]),
        })
    }
    /// The firearm in `slot` with the parts `parts` names fitted: None when the
    /// slot is no firearm, or the parts are not a fit the table allows (`fitted`). Each part
    /// scales what it changes, in place order, whole milliseconds and rounds rounded half up.
    pub fn with(slot: u8, parts: u8) -> Option<Self> {
        let mut b = Self::of(slot)?;
        for a in fitted(slot, parts)?.into_iter().flatten() {
            let pct = |v: f32, p: i32| v * p as f32 / 100.;
            b.speed = pct(b.speed, a.row[5]);
            b.penetration = pct(b.penetration, a.row[6]);
            b.falloff = b.falloff.map(|d| pct(d, a.row[7]));
            b.draw_ms = percent(b.draw_ms, a.row[13]);
            b.put_away_ms = percent(b.put_away_ms, a.row[13]);
            b.magazine = b
                .magazine
                .saturating_add(percent(u64::from(b.magazine), a.row[14]) as u8);
            b.reload_ms = percent(b.reload_ms, a.row[15]);
        }
        Some(b)
    }
    /// Milliseconds a change of weapon takes before a round may leave the new one:
    /// the old one's put-away, then the new one's draw. Empty hands and blades take none.
    pub fn swap_ms(from: u8, to: u8) -> u64 {
        Self::of(from).map_or(0, |b| b.put_away_ms) + Self::of(to).map_or(0, |b| b.draw_ms)
    }
    pub fn points(&self, distance: f32, zone: Zone) -> u8 {
        let [near, far] = self.falloff;
        let t = if far <= near {
            0.
        } else {
            ((distance - near) / (far - near)).clamp(0., 1.)
        };
        let base = self.damage[0] + (self.damage[1] - self.damage[0]) * t;
        let scale = match zone {
            Zone::Head => self.head,
            Zone::Limb => self.limb,
            Zone::Body => 1.,
        };
        (base * scale).round().clamp(1., 100.) as u8
    }
}
/// `ms` scaled by `pct` per cent, rounded half up.
fn percent(ms: u64, pct: i32) -> u64 {
    (ms * pct.max(0) as u64 + 50) / 100
}

/// Where a part is fitted to a firearm.
pub const OPTIC: u8 = 0;
pub const MUZZLE: u8 = 1;
pub const GRIP: u8 = 2;
pub const MAGAZINE: u8 = 3;
pub const PLACES: u8 = 4;
/// The most parts one firearm carries: three of the four places.
pub const MOST_PARTS: usize = 3;

/// One attachment, a row of the table headed 100 and up: `100 + place × 10 + code`. The
/// row's columns after its id: the firearms that take it (a bit per room slot), then what it
/// changes, each per cent of the weapon's own (100 unchanged) unless said: magnification (×100,
/// 0 the weapon's own), sights-up time, the view round the lens (×100, 0 the weapon's own),
/// muzzle speed, penetration, the distances damage falls off over, the report's level, how far
/// it carries, the flash, recoil, spread from the hip, draw and put-away time, rounds added to
/// the magazine (per cent of its own, rounded half up), reload time and pace with the sights up.
/// The room applies speed, penetration, falloff, draw and put-away, magazine and reload; the
/// rest are how the weapon looks, sounds and handles before the room's verdict, the client's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attachment {
    pub id: u8,
    pub place: u8,
    /// Its number in its place, 1 to 3: what a parts byte holds.
    pub code: u8,
    pub row: [i32; 17],
}
impl Attachment {
    /// Every attachment in the table, in its order.
    pub fn all() -> impl Iterator<Item = Self> {
        BALLISTICS.iter().skip(FIREARMS).map(|r| Self {
            id: r[0] as u8,
            place: ((r[0] - 100) / 10) as u8,
            code: (r[0] % 10) as u8,
            row: *r,
        })
    }
    pub fn of(place: u8, code: u8) -> Option<Self> {
        Self::all().find(|a| a.place == place && a.code == code)
    }
    /// The firearm in `slot` takes it.
    pub fn fits(&self, slot: u8) -> bool {
        slot < 32 && self.row[1] & (1 << slot) != 0
    }
}

/// The parts byte: two bits a place, optic lowest, each 0 for none or a part's code there.
pub fn code(parts: u8, place: u8) -> u8 {
    (parts >> (2 * place)) & 3
}

/// The parts a byte names on the firearm in `slot`, by place; None when it names one the table
/// lacks, one that firearm cannot take, or more than `MOST_PARTS`.
pub fn fitted(slot: u8, parts: u8) -> Option<[Option<Attachment>; PLACES as usize]> {
    let mut out = [None; PLACES as usize];
    for place in 0..PLACES {
        let c = code(parts, place);
        if c != 0 {
            out[usize::from(place)] = Some(Attachment::of(place, c).filter(|a| a.fits(slot))?);
        }
    }
    (out.iter().flatten().count() <= MOST_PARTS).then_some(out)
}

/// What is carried for each calibre (pistol, rifle, carbine, shotgun, rocket)
/// besides its magazine, and that magazine before any part.
pub const STOCK: [u8; 5] = [48, 32, 90, 24, 19];
pub const MAGAZINES: [u8; 5] = [12, 8, 30, 6, 1];

/// Where a firearm's rounds are in those: None for one that carries none.
pub fn store(slot: u8) -> Option<usize> {
    match slot {
        2..=5 => Some(usize::from(slot) - 2),
        LAUNCHER => Some(4),
        _ => None,
    }
}

#[cfg(test)]
mod arms {
    use super::*;

    #[test]
    fn every_firearm_has_ballistics_and_melee_has_none() {
        for slot in 0..SLOTS.len() as u8 {
            assert_eq!(
                Ballistics::of(slot).is_some(),
                matches!(slot, 2..=5 | LASER | LAUNCHER),
                "slot {slot}"
            );
        }
    }

    #[test]
    fn damage_falls_off_with_distance_and_rises_at_the_head() {
        let carbine = Ballistics::of(4).unwrap();
        assert_eq!(carbine.points(5., Zone::Body), 27);
        assert_eq!(carbine.points(500., Zone::Body), 19);
        assert!(carbine.points(42., Zone::Body) < 27 && carbine.points(42., Zone::Body) > 19);
        assert_eq!(carbine.points(5., Zone::Head), 41);
        assert_eq!(Ballistics::of(3).unwrap().points(10., Zone::Head), 100);
        assert_eq!(Zone::at(0.9), Zone::Head);
        assert_eq!(Zone::at(0.6), Zone::Body);
        assert_eq!(Zone::at(0.2), Zone::Limb);
    }

    /// client/tests/attachment-cases.json: what every fit the table allows makes of a firearm, and what it refuses,
    /// as `client/src/mobpit/arms/attachments.ts` computes them. The room must give the same answers.
    #[test]
    fn the_room_and_client_agree_on_every_attachment() {
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../client/tests/attachment-cases.json"
        ))
        .unwrap();
        let fits = cases["fits"].as_array().unwrap();
        assert!(fits.len() > 40, "every fit of every firearm");
        for c in fits {
            let c: Vec<f64> = c
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let (slot, parts) = (c[0] as u8, c[1] as u8);
            let b = Ballistics::with(slot, parts)
                .unwrap_or_else(|| panic!("slot {slot} takes {parts}"));
            assert_eq!(
                [u64::from(b.magazine), b.reload_ms, b.draw_ms, b.put_away_ms],
                [c[2] as u64, c[3] as u64, c[4] as u64, c[5] as u64],
                "slot {slot} parts {parts}: magazine, seat, draw, put-away"
            );
            for (got, want) in [b.speed, b.penetration, b.falloff[0], b.falloff[1]]
                .into_iter()
                .zip(&c[6..10])
            {
                assert!(
                    (f64::from(got) - want).abs() < 1e-3,
                    "slot {slot} parts {parts}: {got} against {want}"
                );
            }
            for (d, want) in [10., 30., 60., 120.].into_iter().zip(&c[10..14]) {
                assert_eq!(
                    f64::from(b.points(d, Zone::Body)),
                    *want,
                    "slot {slot} parts {parts} at {d} m"
                );
            }
        }
        for c in cases["refused"].as_array().unwrap() {
            let (slot, parts) = (c[0].as_u64().unwrap() as u8, c[1].as_u64().unwrap() as u8);
            assert_eq!(
                Ballistics::with(slot, parts),
                None,
                "slot {slot} refuses {parts}"
            );
        }
    }

    #[test]
    fn every_attachment_gives_something_and_costs_something() {
        // Per cent columns where more is better for the bearer; for the others less is better. Magnification and the
        // view round the lens are judged against the firearm's own sights (zoom: more is better; the view: more is narrower).
        const HIGHER: [usize; 5] = [5, 6, 7, 14, 16];
        let zoom = |slot: u8| match slot {
            3 => 420,
            4 => 138,
            _ => 0,
        };
        assert_eq!(Attachment::all().count(), 6);
        for a in Attachment::all() {
            for slot in (0..SLOTS.len() as u8).filter(|&s| a.fits(s)) {
                let (mut gives, mut costs) = (0, 0);
                for col in [3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16] {
                    let v = a.row[col];
                    let neutral = if col == 14 { 0 } else { 100 };
                    if v == neutral {
                        continue;
                    }
                    if HIGHER.contains(&col) == (v > neutral) {
                        gives += 1
                    } else {
                        costs += 1
                    }
                }
                if a.row[2] > 0 {
                    if a.row[2] > zoom(slot) {
                        gives += 1
                    } else {
                        costs += 1
                    }
                }
                if a.row[4] > 0 {
                    costs += 1;
                }
                assert!(
                    gives > 0 && costs > 0,
                    "{} on slot {slot} gives {gives} and costs {costs}",
                    a.id
                );
            }
        }
        // The lance takes nothing: a beam has no muzzle, magazine, rail or grip of its own.
        // Neither does the launcher.
        assert!(Attachment::all().all(|a| !a.fits(LASER) && !a.fits(LAUNCHER)));
    }
}
