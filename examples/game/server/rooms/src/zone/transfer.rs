//! Rolling room upgrades can overlap tickets from before environmental
//! movement. Decode complete records only. A legacy state acquires the local
//! current when its first input is simulated, just like a fresh spawn.
use super::{Doorway, GameRecord, InputCreditState, MoveState, PlayerCombat, PlayerHandoff};
use distributed_game::codec::from_bytes;

#[derive(Clone, Copy, Default, GameRecord)]
struct LegacyState {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    dash: u8,
    cd: u8,
    z: f32,
    vz: f32,
    air: u8,
    buf: u8,
    held: bool,
}
impl From<LegacyState> for MoveState {
    fn from(s: LegacyState) -> Self {
        Self {
            x: s.x,
            y: s.y,
            vx: s.vx,
            vy: s.vy,
            dash: s.dash,
            cd: s.cd,
            z: s.z,
            vz: s.vz,
            air: s.air,
            buf: s.buf,
            held: s.held,
            ..Default::default()
        }
    }
}

#[derive(GameRecord)]
struct LegacyDoor {
    state: LegacyState,
    credits: InputCreditState,
}
#[derive(GameRecord)]
struct LegacyPlayer {
    doorway: LegacyDoor,
    combat: PlayerCombat,
}

pub(super) fn decode(
    carried: &[u8],
) -> (
    Option<MoveState>,
    Option<InputCreditState>,
    Option<PlayerCombat>,
) {
    if let Ok(p) = from_bytes::<PlayerHandoff>(carried) {
        return (
            Some(p.doorway.state),
            Some(p.doorway.credits),
            Some(p.combat.validated()),
        );
    }
    if let Ok(p) = from_bytes::<LegacyPlayer>(carried) {
        return (
            Some(p.doorway.state.into()),
            Some(p.doorway.credits),
            Some(p.combat.validated()),
        );
    }
    if let Ok(p) = from_bytes::<Doorway>(carried) {
        return (Some(p.state), Some(p.credits), None);
    }
    if let Ok(p) = from_bytes::<LegacyDoor>(carried) {
        return (Some(p.state.into()), Some(p.credits), None);
    }
    let state = from_bytes::<MoveState>(carried)
        .ok()
        .or_else(|| from_bytes::<LegacyState>(carried).ok().map(Into::into));
    (state, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{codec::to_bytes, InputCredits, PlayerId};
    #[test]
    fn old_wire_motion_rehydrates_without_losing_credits_or_hit_points() {
        let state = LegacyState {
            x: -19.4,
            y: 1.1,
            vx: 4.,
            z: -0.6,
            held: true,
            ..Default::default()
        };
        let credits = InputCredits::new(4).snapshot(PlayerId(1));
        let payload = LegacyPlayer {
            doorway: LegacyDoor { state, credits },
            combat: PlayerCombat::fresh(29, 0.7),
        };
        let (s, credit, hp) = decode(&to_bytes(&payload));
        assert_eq!(s.unwrap(), MoveState::from(state));
        assert!(credit.is_some());
        assert_eq!(hp.unwrap().hp, 29);
        assert_eq!(decode(&to_bytes(&state)).0.unwrap(), MoveState::from(state));
        assert!(decode(&to_bytes(&payload.doorway)).1.is_some());
    }
}
