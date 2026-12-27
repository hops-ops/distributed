//! Rolling room upgrades can overlap tickets from before environmental
//! movement. Decode complete records only. A legacy state acquires the local
//! current when its first input is simulated, just like a fresh spawn.
use super::{
    melee::Melee, Approach, Doorway, GameRecord, InputCreditState, MeleeHandoff, MoveState,
    PlayerCombat, PlayerHandoff, SeamHandoff,
};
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

#[derive(GameRecord)]
struct PriorPlayer {
    doorway: Doorway,
    combat: PlayerCombat,
}

#[derive(GameRecord)]
struct LegacyCharacterHandoff {
    fight: MeleeHandoff,
    wardrobe: super::wardrobe::LegacyTicket,
}

type Transfer = (
    Option<MoveState>,
    Option<InputCreditState>,
    Option<PlayerCombat>,
    Approach,
    Vec<crate::seams::Fracture>,
    Melee,
);

pub(super) fn unpack(
    carried: &[u8],
) -> (
    Transfer,
    Option<super::wardrobe::Ticket>,
    Option<super::condition::Ticket>,
    super::companion::Bond,
    super::arms::Hands,
) {
    let equipped = from_bytes::<super::ArmedHandoff>(carried)
        .ok()
        .map(|t| (t.actor, t.hands.checked()))
        .or_else(|| super::companion::Handoff::read(carried).map(|t| (t, Default::default())));
    if let Some((ticket, hands)) = equipped {
        let actor = ticket.actor;
        return (
            from_fight(actor.fight),
            actor.wardrobe,
            Some(actor.condition),
            ticket.bond.validated(),
            hands,
        );
    }
    let (transfer, outfit, condition) = unpack_legacy(carried);
    (
        transfer,
        outfit,
        condition,
        Default::default(),
        Default::default(),
    )
}

fn unpack_legacy(
    carried: &[u8],
) -> (
    Transfer,
    Option<super::wardrobe::Ticket>,
    Option<super::condition::Ticket>,
) {
    if let Ok(ticket) = from_bytes::<super::ConditionHandoff>(carried) {
        return (
            from_fight(ticket.actor.fight),
            Some(ticket.actor.wardrobe),
            Some(ticket.condition),
        );
    }
    if let Ok(ticket) = from_bytes::<super::CharacterHandoff>(carried) {
        return (from_fight(ticket.fight), Some(ticket.wardrobe), None);
    }
    if let Ok(ticket) = from_bytes::<LegacyCharacterHandoff>(carried) {
        return (from_fight(ticket.fight), Some(ticket.wardrobe.into()), None);
    }
    (decode(carried), None, None)
}

fn from_fight(MeleeHandoff { seam: p, melee }: MeleeHandoff) -> Transfer {
    (
        Some(p.player.doorway.state),
        Some(p.player.doorway.credits),
        Some(p.player.combat.validated()),
        Approach {
            alert: p.player.approach.alert.min(super::ALERT_TICKS),
            ..p.player.approach
        },
        p.fractures,
        melee.validated(),
    )
}

fn decode(carried: &[u8]) -> Transfer {
    if let Ok(fight) = from_bytes::<MeleeHandoff>(carried).or_else(|_| {
        from_bytes::<SeamHandoff>(carried).map(|seam| MeleeHandoff {
            seam,
            melee: Melee::default(),
        })
    }) {
        return from_fight(fight);
    }
    if let Ok(p) = from_bytes::<PlayerHandoff>(carried) {
        return (
            Some(p.doorway.state),
            Some(p.doorway.credits),
            Some(p.combat.validated()),
            Approach {
                alert: p.approach.alert.min(super::ALERT_TICKS),
                ..p.approach
            },
            Vec::new(),
            Melee::default(),
        );
    }
    if let Ok(p) = from_bytes::<PriorPlayer>(carried) {
        return (
            Some(p.doorway.state),
            Some(p.doorway.credits),
            Some(p.combat.validated()),
            Approach::default(),
            Vec::new(),
            Melee::default(),
        );
    }
    if let Ok(p) = from_bytes::<LegacyPlayer>(carried) {
        return (
            Some(p.doorway.state.into()),
            Some(p.doorway.credits),
            Some(p.combat.validated()),
            Approach::default(),
            Vec::new(),
            Melee::default(),
        );
    }
    if let Ok(p) = from_bytes::<Doorway>(carried) {
        return (
            Some(p.state),
            Some(p.credits),
            None,
            Approach::default(),
            Vec::new(),
            Melee::default(),
        );
    }
    if let Ok(p) = from_bytes::<LegacyDoor>(carried) {
        return (
            Some(p.state.into()),
            Some(p.credits),
            None,
            Approach::default(),
            Vec::new(),
            Melee::default(),
        );
    }
    let state = from_bytes::<MoveState>(carried)
        .ok()
        .or_else(|| from_bytes::<LegacyState>(carried).ok().map(Into::into));
    (
        state,
        None,
        None,
        Approach::default(),
        Vec::new(),
        Melee::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{codec::to_bytes, InputCredits, PlayerId};
    #[test]
    fn quiet_exploration_cannot_cancel_aggro_by_crossing_a_gate() {
        let mut approach = Approach {
            exploring: true,
            ..Default::default()
        };
        assert!(!approach.attracts());
        approach.provoke();
        for _ in 0..23 {
            approach.step();
        }
        let payload = PlayerHandoff {
            doorway: Doorway {
                state: MoveState::default(),
                credits: InputCredits::new(4).snapshot(PlayerId(1)),
            },
            combat: PlayerCombat::fresh(34, 0.3),
            approach,
        };
        let mut arrived = decode(&to_bytes(&payload)).3;
        for _ in 23..super::super::ALERT_TICKS {
            assert!(arrived.attracts());
            arrived.step();
        }
        assert!(!arrived.attracts());
        assert!(Approach::default().attracts());
    }

    #[test]
    fn original_equipment_crosses_with_a_pending_edit_and_neutral_proportions() {
        let state = MoveState {
            x: -19.4,
            vx: 4.,
            ..Default::default()
        };
        let mut melee = Melee::default();
        melee.strike();
        let mut bytes = to_bytes(&MeleeHandoff {
            seam: SeamHandoff {
                player: PlayerHandoff {
                    doorway: Doorway {
                        state,
                        credits: InputCredits::new(4).snapshot(PlayerId(1)),
                    },
                    combat: PlayerCombat::fresh(29, 0.7),
                    approach: Approach::default(),
                },
                fractures: vec![],
            },
            melee,
        });
        // Original wire suffix, all single-byte values. Current look, gear,
        // revision, kills, then the pending flag and requested look and gear.
        bytes.extend([3, 22, 7, 4, 1, 5, 9]);
        let ((position, credits, combat, _, _, carried), outfit, wear, _, _) = unpack(&bytes);
        assert_eq!(position, Some(state));
        assert!(credits.is_some());
        assert_eq!(combat.unwrap().hp, 29);
        assert!(carried == melee);
        assert!(wear.is_none());
        // Each gear word now has an independent physique word after it.
        assert_eq!(to_bytes(&outfit.unwrap()), [3, 22, 0, 7, 4, 1, 5, 9, 0]);
        bytes.pop();
        assert!(unpack(&bytes).1.is_none(), "reject a truncated edit");
    }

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
        let (s, credit, hp, _, _, _) = decode(&to_bytes(&payload));
        assert_eq!(s.unwrap(), MoveState::from(state));
        assert!(credit.is_some());
        assert_eq!(hp.unwrap().hp, 29);
        assert_eq!(decode(&to_bytes(&state)).0.unwrap(), MoveState::from(state));
        assert!(decode(&to_bytes(&payload.doorway)).1.is_some());
    }
    #[test]
    fn seam_doorway_carries_only_when_present_and_decodes_legacy() {
        let player = PlayerHandoff {
            doorway: Doorway {
                state: MoveState::default(),
                credits: InputCredits::new(4).snapshot(PlayerId(1)),
            },
            combat: PlayerCombat::fresh(40, 0.4),
            approach: Approach::default(),
        };
        let normal = to_bytes(&player);
        assert!(decode(&normal).4.is_empty());
        let fracture = crate::seams::Fracture {
            plate: crate::seams::Plate {
                x: -14,
                y: -18,
                cell: 0,
            },
            until: 120,
        };
        let seam = SeamHandoff {
            player,
            fractures: vec![fracture],
        };
        let signed = to_bytes(&seam);
        assert!(signed.len() > normal.len());
        let (state, credit, combat, _, fractures, _) = decode(&signed);
        assert_eq!(state.unwrap(), MoveState::default());
        assert!(credit.is_some());
        assert_eq!(combat.unwrap().hp, 40);
        assert_eq!(fractures, vec![fracture]);

        // A fighter crossing a cracked seam keeps both payloads. The
        // transition cannot grant another parry or erase the combo.
        let mut melee = Melee::default();
        melee.strike();
        melee.command(
            crate::PitInput {
                buttons: crate::PitInput::BED_ONE,
                ..Default::default()
            },
            MoveState::default(),
            MoveState::default(),
            true,
        );
        melee.advance(2);
        let (_, _, _, _, ice, carried) = decode(&to_bytes(&MeleeHandoff { seam, melee }));
        assert_eq!(ice, fractures);
        assert!(carried == melee);
    }
}
