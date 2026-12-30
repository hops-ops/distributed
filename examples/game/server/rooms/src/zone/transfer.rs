//! Rolling room upgrades can overlap tickets from before environmental
//! movement. Decode complete records only. A legacy state acquires the local
//! current when its first input is simulated, just like a fresh spawn.
use super::{
    melee::Melee, Approach, Doorway, GameRecord, InputCreditState, MeleeHandoff, MoveState,
    PlayerCombat, PlayerHandoff, SeamHandoff,
};
use distributed_game::codec::from_bytes;
use game_sim::mobpit::{living, street};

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

/// Keep every enclosing ticket on its original wire layout. The receiving
/// room always samples its own water on admission, so the context word can
/// carry the signed vehicle state on roads without shifting input credits,
/// combat, wardrobe, fractures or condition by a byte.
#[derive(Clone, Copy, Default, GameRecord)]
pub(super) struct Motion {
    body: LegacyState,
    context: u32,
    travel: u8,
}

impl From<MoveState> for Motion {
    fn from(s: MoveState) -> Self {
        Self {
            body: LegacyState {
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
            },
            context: if s.travel & living::MODE == street::WHEELS {
                s.drive
            } else {
                s.ambient
            },
            travel: s.travel,
        }
    }
}

impl From<Motion> for MoveState {
    fn from(m: Motion) -> Self {
        let driving = m.travel & living::MODE == street::WHEELS;
        Self {
            ambient: if driving { 0 } else { m.context },
            drive: if driving { m.context } else { 0 },
            travel: m.travel,
            ..m.body.into()
        }
    }
}

// Bare motion records with an explicit drive field have no combat suffix.
#[derive(GameRecord)]
struct MotionWithCredits {
    state: MoveState,
    credits: InputCreditState,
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

#[derive(GameRecord)]
struct FittedHandoff {
    fight: MeleeHandoff,
    wardrobe: super::wardrobe::FittedTicket,
}

type Transfer = (
    Option<MoveState>,
    Option<InputCreditState>,
    Option<PlayerCombat>,
    Approach,
    Vec<crate::seams::Fracture>,
    Melee,
);

pub(super) struct Arrival {
    pub transfer: Transfer,
    pub outfit: Option<super::wardrobe::Ticket>,
    pub condition: Option<super::condition::Ticket>,
    pub bond: super::companion::Bond,
    pub locals: u8,
    pub hands: super::arms::Hands,
    pub training: super::training::Ticket,
    pub formation: Option<super::companion::Formation>,
    pub soil: Option<crate::seams::PassageSoil>,
}

pub(super) fn unpack(carried: &[u8]) -> Arrival {
    // from_bytes rejects trailing bytes, so a longer equipment ticket
    // cannot silently lose its final fields to an earlier decoder.
    let mut training = super::training::Ticket::default();
    let mut formation = None;
    let mut soil = None;
    let riding = from_bytes::<super::PassageHandoff>(carried)
        .map(|row| {
            soil = Some(row.soil);
            row.actor
        })
        .or_else(|_| from_bytes::<super::PetHandoff>(carried))
        .map(|row| {
            training = row.training.unwrap_or_default();
            formation = row.formation;
            row.actor
        })
        .or_else(|_| from_bytes::<super::ArmedHandoff>(carried))
        .map(|row| (row.actor.riding, row.actor.locals, row.hands.checked()))
        .or_else(|_| {
            from_bytes::<super::seating::Handoff>(carried)
                .map(|row| (row.riding, row.locals, Default::default()))
        })
        .ok()
        .or_else(|| {
            super::companion::Handoff::read(carried).map(|row| (row, 0, Default::default()))
        });
    if let Some((ticket, locals, hands)) = riding {
        let actor = ticket.actor;
        let mut transfer = from_fight(actor.fight);
        if let Some(s) = transfer.0.as_mut().filter(|s| s.drive != 0) {
            s.dents = actor.dents;
        }
        return Arrival {
            transfer,
            outfit: actor.wardrobe,
            condition: Some(actor.condition),
            bond: ticket.bond.validated(),
            locals,
            hands,
            training,
            formation,
            soil,
        };
    }
    let (transfer, outfit, condition) = unpack_legacy(carried);
    Arrival {
        transfer,
        outfit,
        condition,
        bond: Default::default(),
        locals: 0,
        hands: Default::default(),
        training,
        formation,
        soil,
    }
}

fn unpack_legacy(
    carried: &[u8],
) -> (
    Transfer,
    Option<super::wardrobe::Ticket>,
    Option<super::condition::Ticket>,
) {
    if let Ok(ticket) = from_bytes::<super::VehicleHandoff>(carried) {
        let mut transfer = from_fight(ticket.fight);
        if let Some(s) = transfer.0.as_mut().filter(|s| s.drive != 0) {
            s.dents = ticket.dents;
            return (transfer, ticket.wardrobe, Some(ticket.condition));
        }
    }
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
    if let Ok(ticket) = from_bytes::<FittedHandoff>(carried) {
        return (from_fight(ticket.fight), Some(ticket.wardrobe.into()), None);
    }
    if let Ok(ticket) = from_bytes::<LegacyCharacterHandoff>(carried) {
        return (from_fight(ticket.fight), Some(ticket.wardrobe.into()), None);
    }
    (decode(carried), None, None)
}

fn from_fight(MeleeHandoff { seam: p, melee }: MeleeHandoff) -> Transfer {
    (
        Some(p.player.doorway.state.into()),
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
            Some(p.doorway.state.into()),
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
            Some(p.doorway.state.into()),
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
    let bare = |state, credits| {
        (
            state,
            credits,
            None,
            Approach::default(),
            Vec::new(),
            Melee::default(),
        )
    };
    if let Ok(p) = from_bytes::<Doorway>(carried) {
        return bare(Some(p.state.into()), Some(p.credits));
    }
    if let Ok(p) = from_bytes::<MotionWithCredits>(carried) {
        return bare(Some(p.state), Some(p.credits));
    }
    // A bare modern state and a pre-water doorway can both end in
    // three small integers. A water sample exceeding the credit ceiling
    // cannot be an old balance. Preserve legacy pacing in ambiguous cases.
    let raw = from_bytes::<MoveState>(carried).ok();
    if raw.is_none_or(|s| s.ambient <= super::MAX_CREDITS) {
        if let Ok(p) = from_bytes::<LegacyDoor>(carried) {
            return bare(Some(p.state.into()), Some(p.credits));
        }
    }
    let state = raw
        .or_else(|| from_bytes::<Motion>(carried).ok().map(Into::into))
        .or_else(|| from_bytes::<LegacyState>(carried).ok().map(Into::into));
    bare(state, None)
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
                state: Motion::default(),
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
                        state: state.into(),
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
        let Arrival {
            transfer: (position, credits, combat, _, _, carried),
            outfit,
            condition: wear,
            ..
        } = unpack(&bytes);
        assert_eq!(position, Some(state));
        assert!(credits.is_some());
        assert_eq!(combat.unwrap().hp, 29);
        assert!(carried == melee);
        assert!(wear.is_none());
        // Each gear word now has an independent physique word after it.
        assert_eq!(to_bytes(&outfit.unwrap()), [3, 22, 0, 7, 4, 0, 1, 5, 9, 0]);
        let mut fitted = bytes[..bytes.len() - 7].to_owned();
        fitted.extend([3, 22, 40, 7, 4, 1, 5, 9, 80]);
        assert_eq!(
            to_bytes(&unpack(&fitted).outfit.unwrap()),
            [3, 22, 40, 7, 4, 0, 1, 5, 9, 80]
        );
        bytes.pop();
        assert!(unpack(&bytes).outfit.is_none(), "reject a truncated edit");
    }

    #[test]
    fn a_battered_car_brings_its_panel_damage_and_momentum() {
        let state = MoveState {
            drive: street::Drive::new(121, 0.42, -0.37).0,
            travel: street::WHEELS,
            dents: 0xf010_8001,
            buf: 101,
            cd: 235,
            vx: 8.5,
            vy: 4.1,
            ..Default::default()
        };
        let ticket = super::super::VehicleHandoff {
            fight: MeleeHandoff {
                seam: SeamHandoff {
                    player: PlayerHandoff {
                        doorway: Doorway {
                            state: state.into(),
                            credits: InputCredits::new(4).snapshot(PlayerId(1)),
                        },
                        combat: PlayerCombat::fresh(93, 0.42),
                        approach: Approach::default(),
                    },
                    fractures: vec![],
                },
                melee: Melee::default(),
            },
            dents: state.dents,
            wardrobe: Some(from_bytes(&[3, 22, 40, 7, 4, 3, 1, 5, 9, 80]).unwrap()),
            condition: Default::default(),
        };
        let Arrival {
            transfer: arrival,
            outfit,
            condition: kit,
            ..
        } = unpack(&to_bytes(&ticket));
        assert_eq!(
            to_bytes(&outfit.unwrap()),
            [3, 22, 40, 7, 4, 3, 1, 5, 9, 80]
        );
        assert_eq!(arrival.0, Some(state));
        assert!(kit.is_some());

        let mut bond = super::super::companion::Bond::default();
        // A mounted goat with all three alternate coats saved. Keep the
        // entire roster private while sending only the current look.
        bond.roster = (26 << 3) | 5;
        bond.cooldown = 211;
        let carried = super::super::companion::Handoff {
            actor: ticket,
            bond,
        };
        let Arrival {
            transfer: arrival,
            outfit,
            condition: kit,
            bond: companion,
            locals: seats,
            ..
        } = unpack(&to_bytes(&carried));
        assert_eq!(seats, 0);
        let car = super::super::seating::Handoff {
            riding: carried,
            locals: 10,
        };
        let Arrival {
            transfer: with_riders,
            bond: passenger_pet,
            locals: seats,
            ..
        } = unpack(&to_bytes(&car));
        assert_eq!(
            (with_riders.0, passenger_pet, seats),
            (Some(state), bond, 10)
        );
        let mut hands = super::super::arms::Hands::default();
        hands.grenades = 0;
        let armed = super::super::ArmedHandoff { actor: car, hands };
        let Arrival {
            transfer: mounted,
            bond: mounted_pet,
            locals: seats,
            hands: carried_hands,
            training,
            ..
        } = unpack(&to_bytes(&armed));
        assert_eq!((mounted.0, mounted_pet, seats), (Some(state), bond, 10));
        assert_eq!(mounted_pet.visible(), 5 | (2 << 3));
        assert_eq!(carried_hands, hands);
        assert_eq!(training, Default::default());
        let mut training = training;
        training.bonds.goat.xp = 60;
        training.bonds.goat.charm = mobpit_crawler::training::STAR;
        training.bonds.goat.stamp = 19;
        let good = super::super::PetHandoff {
            actor: armed,
            training: Some(training),
            formation: None,
        };
        let equipped = unpack(&to_bytes(&good));
        assert_eq!(equipped.training, training);
        assert_eq!(equipped.transfer.0, Some(state));
        assert_eq!(equipped.bond, bond);
        assert_eq!(equipped.locals, 10);
        assert_eq!(equipped.hands, hands);
        assert_eq!(companion, bond);
        assert_eq!(arrival.0, Some(state));
        assert_eq!(
            to_bytes(&outfit.unwrap()),
            [3, 22, 40, 7, 4, 3, 1, 5, 9, 80]
        );
        assert!(kit.is_some());
    }

    #[test]
    fn roads_and_water_keep_the_pre_vehicle_doorway_layout() {
        #[derive(GameRecord)]
        struct PreviousDoor {
            motion: LegacyState,
            ambient: u32,
            travel: u8,
            credits: InputCreditState,
        }
        let credits = InputCredits::new(super::super::MAX_CREDITS).snapshot(PlayerId(1));
        let car = street::Drive::new(121, 0.71, -0.48).0 | 1 << 31;
        for (travel, context) in [
            (living::BOAT, 133171766),
            (living::ICE | living::LIFT, 1746),
            (living::FOOT, 0),
            (street::WHEELS | living::USING, car),
        ] {
            let motion = LegacyState {
                x: 1.8,
                y: -19.2,
                vy: 4.4,
                ..Default::default()
            };
            let previous = PreviousDoor {
                motion,
                ambient: context,
                travel,
                credits,
            };
            let state = MoveState {
                travel,
                ambient: if context == car { 0 } else { context },
                drive: if context == car { car } else { 0 },
                ..motion.into()
            };
            let packet = to_bytes(&Doorway {
                state: state.into(),
                credits,
            });
            assert_eq!(packet, to_bytes(&previous));
            let (arrival, budget, ..) = decode(&packet);
            assert_eq!(arrival, Some(state));
            assert_eq!(budget, Some(credits));
        }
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
                state: Motion::default(),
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
