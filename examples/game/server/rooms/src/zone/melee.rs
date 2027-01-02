//! Resolve defenses on the same room tick that a telegraph expires.
//! Even if several commands are consumed together, defense lifetimes and
//! attack cooldowns advance once per tick. Lost input cannot freeze them.
use super::{rooms::living, GameRecord, MoveState, PitInput, ATTACK_ARC_COS, ATTACK_DAMAGE};

const CHAIN_TICKS: u8 = 24;
const GUARD_KEEPALIVE: u8 = 3;
const PARRY_TICKS: u8 = 5;
const PARRY_COOLDOWN: u8 = 18;
const DODGE_TICKS: u8 = 4;
const FEEDBACK_TICKS: u8 = 8;
pub(super) const STAGGER_TICKS: u16 = 12;

// Values carried by PlayerView::defense().
const GUARD: u8 = 1;
const READY: u8 = 2;
const BLOCKED: u8 = 3;
const PARRIED: u8 = 4;
const EVADED: u8 = 5;

#[derive(Clone, Copy, Default, GameRecord, PartialEq, Eq)]
pub(super) struct Melee {
    pub combo: u8,
    chain: u8,
    guard: u8,
    guard_held: bool,
    parry: u8,
    lockout: u8,
    dodge: u8,
    impact: u8,
    flash: u8,
}

pub(super) struct Contact {
    pub damage: i32,
    pub blocked: bool,
    pub parried: bool,
}

impl Melee {
    pub fn advance(&mut self, elapsed: u8) {
        self.chain = self.chain.saturating_sub(elapsed);
        if self.chain == 0 {
            self.combo = 0;
        }
        self.guard = self.guard.saturating_sub(elapsed);
        self.lockout = self.lockout.saturating_sub(elapsed);
        self.parry = if self.guard == 0 {
            0
        } else {
            self.parry.saturating_sub(elapsed)
        };
        self.dodge = self.dodge.saturating_sub(elapsed);
        self.flash = self.flash.saturating_sub(elapsed);
        if self.flash == 0 {
            self.impact = 0;
        }
    }

    /// Called only when the existing swing cooldown admits a strike.
    pub fn strike(&mut self) -> i32 {
        self.chain = CHAIN_TICKS;
        self.combo = self.combo % 3 + 1;
        ATTACK_DAMAGE + [0, 2, 6][self.combo as usize - 1]
    }

    pub fn command(
        &mut self,
        input: PitInput,
        before: MoveState,
        after: MoveState,
        hands_free: bool,
    ) {
        let grounded = |s: MoveState| s.travel & living::MODE == living::FOOT && s.air == 0;
        // Only a dash that actually started during the predicted step
        // counts. Holding the button through cooldown buys no extra time.
        if !grounded(after) || after.dash == 0 {
            self.dodge = 0;
        } else if before.dash == 0 && grounded(before) {
            self.dodge = DODGE_TICKS;
        }

        // Resuming a held guard after a swing, landing, or packet loss
        // is a block. A fresh parry needs a fresh press.
        let pressed = input.guard() && !self.guard_held;
        self.guard_held = input.guard();
        if !self.guard_held
            || !grounded(after)
            || before.dash > 0
            || after.dash > 0
            || !hands_free
            || input.buttons
                & (PitInput::ATTACK
                    | PitInput::FIRE
                    | PitInput::JUMP
                    | PitInput::INTERACT
                    | PitInput::DIVE)
                != 0
        {
            self.guard = 0;
            self.parry = 0;
            return;
        }
        if pressed && self.lockout == 0 {
            self.parry = PARRY_TICKS;
            self.lockout = PARRY_COOLDOWN;
        }
        self.guard = GUARD_KEEPALIVE;
    }

    /// Other raiders and hazards test the same facing, cover and slip
    /// shown in a focused bout. Repeated snapshots of a raised guard
    /// cannot recharge its spent parry.
    pub fn paired_defense(&mut self, f: &game_sim::mobpit::sparring::Fighter) {
        use game_sim::mobpit::sparring::Action;
        let raised = f.action == Action::Cover;
        self.parry = if raised && !self.guard_held {
            f.parry
        } else {
            self.parry.min(f.parry)
        };
        self.guard_held = raised;
        self.guard = if raised { GUARD_KEEPALIVE } else { 0 };
        self.dodge = u8::from(f.action == Action::Slip && f.age < 7);
    }

    pub fn defend(&mut self, face: f32, [dx, dy]: [f32; 2], damage: i32) -> Contact {
        let result = if self.dodge > 0 {
            EVADED
        } else if self.guard == 0
            || dx * face.cos() + dy * face.sin() < dx.hypot(dy) * ATTACK_ARC_COS
        {
            return Contact {
                damage,
                blocked: false,
                parried: false,
            };
        } else if self.parry > 0 {
            // One deflection per press. Another attacker in the same
            // tick can still be blocked, and rear attacks still land.
            self.parry = 0;
            PARRIED
        } else {
            BLOCKED
        };
        if result != BLOCKED || self.impact != PARRIED {
            self.impact = result;
            self.flash = FEEDBACK_TICKS;
        }
        Contact {
            damage: if result == BLOCKED {
                (damage + 3) / 4
            } else {
                0
            },
            parried: result == PARRIED,
            blocked: result == BLOCKED,
        }
    }

    pub fn defense(&self) -> u8 {
        if self.flash > 0 {
            self.impact
        } else if self.parry > 0 {
            READY
        } else if self.guard > 0 {
            GUARD
        } else {
            0
        }
    }

    pub fn validated(self) -> Self {
        let chain = self.chain.min(CHAIN_TICKS);
        let guard = self.guard.min(GUARD_KEEPALIVE);
        let impact = self.impact;
        Self {
            combo: if chain == 0 { 0 } else { self.combo.min(3) },
            chain,
            guard,
            guard_held: self.guard_held,
            parry: if guard == 0 {
                0
            } else {
                self.parry.min(PARRY_TICKS)
            },
            lockout: self.lockout.min(PARRY_COOLDOWN),
            dodge: self.dodge.min(DODGE_TICKS),
            impact,
            flash: if matches!(impact, BLOCKED | PARRIED | EVADED) {
                self.flash.min(FEEDBACK_TICKS)
            } else {
                0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zone::{
        MobPit, MobState, PlayerView, RoomConfig, PLAYER_HP, RECOVER_TICKS, SWING_COOLDOWN,
        SWING_FRAMES,
    };
    use distributed_game::{
        ClientId, GameInput, HostConfig, ManualClock, PlayerId, Role, TicketClaims, ZoneHost,
    };
    use std::{sync::Arc, time::Duration};

    const HOLD: u16 = PitInput::AIM | PitInput::BED_ONE;

    #[test]
    fn a_second_raider_sees_a_directional_guard_and_one_parry() {
        use game_sim::mobpit::sparring::{Bout, Mode, EVADE, GUARD as COVER};
        let mut b = Bout::armed(Mode::Practice);
        let mut melee = Melee::default();
        b.step([COVER, 0]);
        melee.paired_defense(&b.players[0]);
        assert_eq!(melee.defend(0., [-1., 0.], 12).damage, 12);
        assert!(melee.defend(0., [1., 0.], 12).parried);
        b.step([COVER, 0]);
        melee.paired_defense(&b.players[0]);
        assert!(melee.defend(0., [1., 0.], 12).blocked);
        b.step([EVADE, 0]);
        melee.paired_defense(&b.players[0]);
        assert_eq!(melee.defend(0., [-1., 0.], 12).damage, 0);
    }

    #[test]
    fn parry_needs_a_fresh_press_and_guard_needs_fresh_commands() {
        let mut melee = Melee::default();
        let mut step = |buttons, elapsed| {
            melee.advance(elapsed);
            let input = PitInput {
                buttons,
                ..Default::default()
            };
            melee.command(input, MoveState::default(), MoveState::default(), true);
            melee.defense()
        };
        assert_eq!(step(HOLD, 1), READY);
        assert_eq!(step(0, 1), 0);
        assert_eq!(step(HOLD, 1), GUARD);
        assert_eq!(step(HOLD, PARRY_COOLDOWN), GUARD);
        assert_eq!(step(0, 1), 0);
        assert_eq!(step(HOLD, 1), READY);
        assert_eq!(step(HOLD | PitInput::ATTACK, 1), 0);
        assert_eq!(step(HOLD, PARRY_COOLDOWN), GUARD);
        melee.advance(GUARD_KEEPALIVE);
        assert_eq!(melee.defense(), 0);
        assert_eq!(melee.defend(0., [1., 0.], 9).damage, 9);
    }

    #[test]
    fn one_parry_does_not_cover_the_back_or_deflect_a_second_hit() {
        let mut melee = Melee::default();
        let input = PitInput {
            buttons: HOLD,
            ..Default::default()
        };
        melee.command(input, MoveState::default(), MoveState::default(), true);
        assert_eq!(melee.defend(0., [-1., 0.], 9).damage, 9);
        assert!(melee.defend(0., [1., 0.], 9).parried);
        assert_eq!(melee.defend(0., [1., 0.], 9).damage, 3);
        assert_eq!(melee.defense(), PARRIED);
        melee.advance(FEEDBACK_TICKS);
        assert_eq!(melee.defense(), 0);
    }

    #[test]
    fn dodge_expires_even_if_dash_inputs_stop_and_air_dashes_do_not_evade() {
        let input = PitInput {
            buttons: PitInput::DASH,
            mx: 127,
            ..Default::default()
        };
        let mut melee = Melee::default();
        let grounded = MoveState::default();
        let dashing = MoveState {
            dash: game_sim::arena::DASH_FRAMES - 1,
            ..grounded
        };
        melee.command(input, grounded, dashing, true);
        melee.advance(DODGE_TICKS - 1);
        assert_eq!(melee.defend(0., [-1., 0.], 16).damage, 0);
        melee.advance(1);
        assert_eq!(melee.defend(0., [-1., 0.], 16).damage, 16);
        let airborne = MoveState { air: 1, ..grounded };
        melee.command(input, airborne, MoveState { air: 1, ..dashing }, true);
        assert_eq!(melee.defend(0., [1., 0.], 16).damage, 16);
    }

    struct Fight {
        clock: ManualClock,
        room: ZoneHost<MobPit>,
        client: ClientId,
        player: PlayerId,
    }

    impl Fight {
        fn new(windup: u16) -> Self {
            Self::in_zone("pit.0.0", windup)
        }

        fn in_zone(zone: &str, windup: u16) -> Self {
            let clock = ManualClock::new();
            let mut room = ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap(),
            );
            let claims = TicketClaims::new("fighter", zone, u64::MAX, "fight", Role::Player);
            let client = room.join(&claims, 0, "").unwrap().client;
            let player = *room.zone().players.keys().next().unwrap();
            let (x, y) = room.zone().player_position(player).unwrap();
            room.zone_mut().place_mob(1, x + 1.1, y);
            let mob = &mut room.zone_mut().mobs[0];
            mob.tier = 2;
            mob.hp = 60;
            mob.state = MobState::Windup;
            mob.timer = windup;
            for m in room.zone_mut().mobs.iter_mut().skip(1) {
                m.state = MobState::Dead;
                m.respawn_at = u64::MAX;
            }
            Self {
                clock,
                room,
                client,
                player,
            }
        }

        fn tick(&mut self, input: PitInput) -> PlayerView {
            let seq = self.room.tick() as u32 + 1;
            self.room
                .push_input(self.client, seq, seq, &input.to_payload());
            self.clock.advance(Duration::from_micros(33_334));
            self.room.advance();
            self.room.drain_outbound();
            self.room.zone().player_view(self.player).unwrap()
        }
    }

    #[test]
    fn a_tunnel_roof_separates_the_hunt_and_stops_a_slam_already_in_flight() {
        let mut fight = Fight::in_zone("pit.4.0", crate::zone::WINDUP_TICKS);
        let player = fight.player;
        let pit = fight.room.zone_mut();
        pit.place_player(player, 4.5, 4.5);
        pit.place_mob(1, 10., 10.);
        fight.tick(PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO | PitInput::BED_ONE,
            yaw: std::f32::consts::PI,
            ..Default::default()
        });
        let pit = fight.room.zone_mut();
        pit.place_player(player, -1., 4.5);
        let state = &mut pit.players.get_mut(&player).unwrap().state;
        assert!(state.z.abs() < 0.01);
        state.z = -2.8;
        pit.mobs[0].support.z = 0.;
        pit.place_mob(1, -1.5, 4.5);
        pit.mobs[0].target = Some(player);
        pit.mobs[0].state = MobState::Chase;
        for _ in 0..8 {
            fight.tick(PitInput::default());
            let pit = fight.room.zone();
            assert!(pit.players[&player].state.z < -2.5);
            assert!(pit.mobs[0].support.z.abs() < 0.05);
            assert!(
                pit.mobs[0].state != MobState::Windup,
                "wound up through solid rock"
            );
        }
        // Just inside the entrance, both the range and vertical reach
        // checks pass. The remaining lip intercepts the descending blow.
        let pit = fight.room.zone_mut();
        pit.place_player(player, 0.5, 4.5);
        let feet = pit.players[&player].state.z;
        assert!((-2.1..-1.9).contains(&feet), "ramp height {feet}");
        pit.place_mob(1, -1.8, 4.5);
        let mob = &mut pit.mobs[0];
        assert!(mob.within_slam_height(feet));
        mob.state = MobState::Windup;
        mob.timer = 1;
        let hp = fight.tick(PitInput::default()).hp;
        assert_eq!(i32::from(hp), PLAYER_HP);

        // Walking back onto the same surface restores contact.
        let pit = fight.room.zone_mut();
        pit.place_player(player, -1., 4.5);
        pit.mobs[0].target = Some(player);
        pit.mobs[0].state = MobState::Chase;
        fight.tick(PitInput::default());
        assert!(fight.room.zone().mobs[0].state == MobState::Windup);
        fight.room.zone_mut().mobs[0].timer = 1;
        assert!(fight.tick(PitInput::default()).hp < hp);
    }

    #[test]
    fn held_attack_chains_on_authority_cooldowns_and_resets_after_a_pause() {
        let mut fight = Fight::new(crate::zone::WINDUP_TICKS);
        let mut health = 60;
        for i in 0..=3 * SWING_COOLDOWN {
            let player = fight.tick(PitInput {
                buttons: PitInput::ATTACK,
                ..Default::default()
            });
            let combo = (i / SWING_COOLDOWN) % 3 + 1;
            if i % SWING_COOLDOWN == 0 {
                health -= [10, 12, 16][combo as usize - 1];
            }
            assert_eq!(player.combo(), combo);
            assert_eq!(
                player.swing,
                SWING_FRAMES.saturating_sub(i % SWING_COOLDOWN)
            );
            assert_eq!(fight.room.zone().mobs[0].hp, health);
        }
        for _ in 1..CHAIN_TICKS {
            assert_eq!(fight.tick(PitInput::default()).combo(), 1);
        }
        assert_eq!(fight.tick(PitInput::default()).combo(), 0);
    }

    #[test]
    fn confirmed_gear_changes_real_strikes_and_blocks_without_protecting_the_back() {
        use crate::zone::PitMessage;
        use distributed_game::ZoneInbound;
        use game_sim::vesper::{self, ARMS, FEET, SHIELD, SHOULDERS, SWORD};

        let gear = [SWORD, SHIELD, ARMS, SHOULDERS]
            .into_iter()
            .fold(FEET.set(vesper::EVERYDAY, 2), |word, slot| {
                slot.set(word, 1)
            });
        let equipped = |windup| {
            let mut fight = Fight::new(windup);
            fight.room.deliver(ZoneInbound::Message(PitMessage::Loaded {
                principal: "fighter".into(),
                xp: 50,
                level: 2,
                kills: 5,
                revision: 1,
                look: vesper::starter("Lyra"),
                gear,
                physique: 0,
                companion: 0,
                companion_stamp: 0,
                companion_ready_ms: 0,
                bonds: Default::default(),
                wear_version: 0,
                marked_ms: 0,
                marks: 0,
                cloth: 0,
                armor: 0,
                loot: 0,
                pieces: Default::default(),
            }));
            fight
        };
        let mut fight = equipped(crate::zone::WINDUP_TICKS);
        let player = fight.tick(PitInput {
            buttons: PitInput::ATTACK,
            ..Default::default()
        });
        assert_eq!(player.gear, gear);
        assert_eq!(fight.room.zone().mobs[0].hp, 60 - 15);
        for (yaw, loss) in [(0., 0), (std::f32::consts::PI, 13)] {
            let mut fight = equipped(6);
            let guard = PitInput {
                buttons: HOLD,
                yaw,
                ..Default::default()
            };
            for _ in 0..5 {
                fight.tick(guard);
            }
            let view = fight.tick(guard);
            assert_eq!(view.hp, (PLAYER_HP - loss) as u8);
            assert_eq!(view.defense() == BLOCKED, loss == 0);
            assert_eq!(view.condition & 0xffff == 0, loss == 0);
            if loss == 0 {
                assert_ne!(view.wear >> 28, 0, "shield took the impact");
                assert_eq!(view.wear & 15, 0, "T-shirt was protected");
            } else {
                assert_ne!(view.condition & 0xff00, 0, "blow from behind");
                assert_ne!(view.wear & 15, 0, "outer cloth was struck");
            }
        }
    }

    #[test]
    fn real_slam_checks_timing_facing_and_ground_dash_and_staggers_only_on_parry() {
        for (timer, buttons, yaw, strafe, loss, result) in [
            (1, 0, 0., 0, 16, 0),
            (5, HOLD, 0., 0, 0, PARRIED),
            (6, HOLD, 0., 0, 4, BLOCKED),
            (1, HOLD, std::f32::consts::PI, 0, 16, READY),
            (1, PitInput::DASH, 0., 0, 16, 0),
            (1, PitInput::DASH | PitInput::AIM, 0., 127, 0, EVADED),
        ] {
            let mut fight = Fight::new(timer);
            let input = PitInput {
                buttons,
                yaw,
                my: strafe,
                ..Default::default()
            };
            for _ in 1..timer {
                assert_eq!(fight.tick(input).defense(), READY);
            }
            let player = fight.tick(input);
            assert_eq!(
                player.hp,
                (PLAYER_HP - loss) as u8,
                "{input:?} timer {timer}"
            );
            assert_eq!(player.defense(), result, "{input:?} timer {timer}");
            assert_eq!(
                player.condition & 0xffff == 0,
                loss == 0,
                "only HP loss leaves bruises"
            );
            let stagger = if result == PARRIED { STAGGER_TICKS } else { 0 };
            assert_eq!(fight.room.zone().mobs[0].timer, RECOVER_TICKS + stagger);
        }
    }
}
