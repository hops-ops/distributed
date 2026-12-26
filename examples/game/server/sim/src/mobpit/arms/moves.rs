//! Armed movement (ARMS-REQ-022): the numbers the room and every client share.
//! The table is `client/src/mobpit/arms/moves.json`, read here and by
//! `client/src/mobpit/arms/moves.ts`. All of them are starting values the owner
//! may change by amending the spec; the spec fixes the slide (about 0.7 s), the
//! landing cost (a quarter of a second), the mount's reach (0.5 m), its halved
//! recoil, the lunge's carry (2 m) and the body it may close on (inside 3 m).
//! The rest were chosen with the task (`tasks/arms-1-movement`).
//!
//! In order: crouch held this long goes prone (ms) · a second press within this
//! long of a hold-mode tap goes prone (ms) · a stance is held at least this long
//! before the next (ms) · a slide lasts this many ticks · a slide starts from no
//! slower than this (cm/s) · a slide's stick starts at this share of full
//! (permille) and gives up to this share of itself by its end (permille) · this
//! many ticks pass between two slides' starts · a stance is held this many ticks
//! before the room takes another · the mount's reach to cover (cm) · the turn it
//! allows either side (degrees) and up or down (degrees) · a lunge closes on a
//! body this near (cm) · and carries the attacker no further than this (cm) · a
//! strike reaches this far from the chest to a body (cm) · and does this many
//! points · no sooner than this after the last (ms) · on a body this far either
//! side of the facing (degrees) · landing from a jump widens the cone for this long (ms).
const TABLE: [i32; 19] = include!("../../../../../client/src/mobpit/arms/moves.json");

pub const PRONE_HOLD_MS: u64 = TABLE[0] as u64;
pub const DOUBLE_TAP_MS: u64 = TABLE[1] as u64;
pub const STANCE_REST_MS: u64 = TABLE[2] as u64;
pub const SLIDE_TICKS: u16 = TABLE[3] as u16;
pub const SLIDE_FROM: f32 = TABLE[4] as f32 / 100.;
pub const SLIDE_STICK: f32 = TABLE[5] as f32 / 1000.;
pub const SLIDE_FADE: f32 = TABLE[6] as f32 / 1000.;
pub const SLIDE_REST: u16 = TABLE[7] as u16;
pub const STANCE_REST: u16 = TABLE[8] as u16;
pub const MOUNT_REACH: f32 = TABLE[9] as f32 / 100.;
pub const MOUNT_YAW: f32 = TABLE[10] as f32 * std::f32::consts::PI / 180.;
pub const MOUNT_PITCH: f32 = TABLE[11] as f32 * std::f32::consts::PI / 180.;
pub const LUNGE_FIND: f32 = TABLE[12] as f32 / 100.;
pub const LUNGE_CARRY: f32 = TABLE[13] as f32 / 100.;
pub const STRIKE_REACH: f32 = TABLE[14] as f32 / 100.;
pub const STRIKE_POINTS: u8 = TABLE[15] as u8;
pub const STRIKE_REST_MS: u64 = TABLE[16] as u64;
pub const STRIKE_ARC: f32 = TABLE[17] as f32 * std::f32::consts::PI / 180.;
pub const LANDING_MS: u64 = TABLE[18] as u64;

fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// The share of a full stick a slide asks for on its `tick`th input (0 the
/// first): `SLIDE_STICK`, eased down by `SLIDE_FADE` of itself over the slide.
/// As `motor.ts` asks for it.
pub fn slide_stick(tick: u16) -> f32 {
    SLIDE_STICK * (1. - SLIDE_FADE * ease(f32::from(tick) / f32::from(SLIDE_TICKS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_the_specs_numbers() {
        assert_eq!(SLIDE_TICKS, 21, "about 0.7 s at 30 ticks");
        assert!((MOUNT_REACH - 0.5).abs() < 1e-6);
        assert!((LUNGE_FIND - 3.).abs() < 1e-6 && (LUNGE_CARRY - 2.).abs() < 1e-6);
        assert_eq!(LANDING_MS, 250);
        assert!(slide_stick(0) > slide_stick(SLIDE_TICKS) && slide_stick(SLIDE_TICKS) > 0.);
        // A slide asks for no more than the slide's own top speed allows.
        assert!(slide_stick(0) <= 1.);
    }
}
