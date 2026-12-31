//! Impact charges share the ranged cooldown, and a demolition charge takes
//! longer. Only a direction travels upstream. The room resolves the first obstruction and the affected soil.
use super::*;
use crate::seams::PassageSoil;
use rooms::earth::RADIUS;

/// How much more is in a demolition charge. It reaches as many times further as
/// the cube root of that.
pub(super) const BOMB: f32 = 40.;

pub(super) struct Charge {
    player: PlayerId,
    from: [f32; 3],
    dir: [f32; 3],
    first_person: bool,
    bore: bool,
    power: f32,
}

impl Charge {
    pub(super) fn new(player: PlayerId, state: MoveState, input: PitInput) -> Self {
        Self {
            player,
            from: [state.x, state.y, state.z + EYE_HEIGHT],
            dir: PitInput {
                pitch: if input.aims() { input.pitch } else { 0. },
                ..input
            }
            .aim_dir(),
            first_person: input.aims(),
            bore: input.bore(),
            power: if input.bomb() { BOMB } else { 1. },
        }
    }

    fn impact(&self, solids: &Colliders) -> Option<[f32; 3]> {
        let [x, y, z] = self.from;
        let dir = if self.first_person {
            self.dir
        } else {
            // Orbit controls have no crosshair. Target the actual floor
            // five metres ahead, even when the last hit lowered it.
            let [dx, dy] = [self.dir[0] * 5., self.dir[1] * 5.];
            let ahead = [x + dx, y + dy];
            let aim = solids
                .ground_below(ahead, z - EYE_HEIGHT + 0.4, rooms::LAYER_SOIL)
                .map(|p| p.height)
                .or_else(|| solids.terrain()?.height_at(ahead).map(|p| p.0))
                .unwrap_or(z - EYE_HEIGHT);
            [dx, dy, aim - z - 0.01]
        };
        let hit = solids.raycast(&Ray::new(self.from, dir, 22.).mask(LASER_MASK))?;
        // Each cell owns only its interior, never the simulated overlap. The face of a
        // wall on the other side is right at the line.
        (hit.point[0].abs().max(hit.point[1].abs()) <= movement::HALF + 0.01).then_some(hit.point)
    }
}

impl MobPit {
    pub(super) fn passage_to(&self, step: (i32, i32)) -> Option<PassageSoil> {
        let (x, y) = self.room.room;
        Some(PassageSoil {
            x,
            y,
            seed: self.room.seed,
            depths: self.movement.cuts().passage(step)?,
        })
    }

    // An inbound connection can flood other parts of the shared bed,
    // possibly even another side. Forward only newly learned samples.
    fn publish_passages(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        prior: &rooms::earth::Excavation,
        received: &[PassageSoil],
    ) {
        for (_, step) in rooms::DOORWAYS {
            let Some(soil) = self.passage_to(step) else {
                continue;
            };
            let to = (soil.x + step.0, soil.y + step.1);
            if received
                .iter()
                .any(|s| (s.x, s.y) == to && s.depths == soil.depths)
                || prior.passage(step).is_some_and(|old| old == soil.depths)
            {
                continue;
            }
            self.landscape
                .send_seam(ctx, room_zone(to), PitMessage::Passage(soil));
        }
    }

    pub(super) fn receive_passage(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        from: &str,
        soil: PassageSoil,
    ) {
        if parse_room(from) == Some((soil.x, soil.y)) {
            self.merge_passages(ctx, vec![soil]);
        }
    }

    pub(super) fn merge_passages(&mut self, ctx: &mut Ctx<'_, Self>, updates: Vec<PassageSoil>) {
        if updates.is_empty() {
            return;
        }
        let prior = self.movement.cuts().clone();
        let mut changed = false;
        for soil in &updates {
            if soil.seed != self.room.seed {
                continue;
            }
            if let Some(step) = soil.step(self.room.room) {
                changed |= self.movement.join_passage(step, &soil.depths);
            }
        }
        if changed {
            // A state transfer is not a second explosion. Damage, effects
            // and timed ice fractures belong to the original detonation.
            self.earth = self.movement.cuts().pack();
            self.recut_water();
            self.refresh_ground(ctx);
            self.publish_passages(ctx, &prior, &updates);
        }
    }

    pub(super) fn recut_water(&mut self) {
        self.runoff.recut_at(
            &mut self.movement,
            |p| self.landscape.regional_level(p),
            self.landscape.survey_time(),
        );
    }

    pub(super) fn refresh_ground(&mut self, ctx: &mut Ctx<'_, Self>) {
        ctx.set_colliders(self.movement.colliders());
        self.landscape.dry = self.movement.dry_cuts().clone();
        for mob in &mut self.mobs {
            mob.contact = None;
        }
        self.refresh_mob_supports();
        self.refresh_companion_supports(ctx.colliders());
    }

    pub(super) fn detonate(&mut self, ctx: &mut Ctx<'_, Self>, charge: Charge) {
        let mut bore = None;
        let impact = if charge.bore {
            let [x, y, z] = charge.from;
            bore = self.movement.plan_bore(
                [x, y, z - EYE_HEIGHT],
                charge.dir,
                charge.first_person,
                ctx.colliders(),
            );
            bore.as_ref().map(|b| b.at)
        } else {
            charge.impact(ctx.colliders())
        };
        let Some(at @ [x, y, z]) = impact else {
            ctx.send(
                charge.player,
                &PitEvent::Activity {
                    message: if charge.bore {
                        "Stand on dry soil and aim into a bank"
                    } else {
                        "Aim at ground in this room"
                    }
                    .into(),
                },
            );
            return;
        };
        let size = charge.power.cbrt();
        ctx.broadcast(&PitEvent::Blast { x, y, z, size });
        let by = Killer::Here(charge.player);
        // Use pre-impact positions and cover, before the bed drops away.
        for i in 0..self.mobs.len() {
            let mob = &self.mobs[i];
            if mob.state == MobState::Dead {
                continue;
            }
            let delta = [
                mob.x - x,
                mob.y - y,
                mob.support.z + mob_height(mob.tier) * 0.5 - z,
            ];
            let distance = delta.iter().map(|d| d * d).sum::<f32>().sqrt();
            let pressure = size * (1. - distance / (size * (RADIUS + 0.7)));
            if pressure <= 0. {
                continue;
            }
            let ray = Ray::new(at, delta, distance).mask(LASER_MASK);
            let cover = Ray::new(ray.at(0.05), delta, distance - 0.05).mask(LASER_MASK);
            if ctx.colliders().raycast(&cover).is_none() {
                self.hurt_mob(
                    ctx,
                    by.clone(),
                    i,
                    (pressure * 2. * RANGED_DAMAGE as f32).ceil() as i32,
                );
            }
        }
        if let Some(ruin) = &mut self.ruin {
            ruin.blast(by.clone(), at, charge.power);
        }
        self.blast_next_door(ctx, charge.player, at, charge.power);
        if let Some(bore) = bore {
            let prior = self.movement.cuts().clone();
            self.movement.set_cuts(bore.cuts);
            self.finish_excavation(ctx, at, RADIUS, by, &prior);
        } else {
            if size > 1. {
                self.city_changed |= self.city_damage.blast(&self.buildings, at, size);
            }
            self.excavate_ground(ctx, at, size - 1., by);
        }
    }

    /// Apply the ground impulse of a room-resolved explosion. Call after
    /// testing damage against pre-blast cover. The weapon owns its own
    /// transient report, so a grenade can reuse this without a second hit.
    /// Its crater is so much `wider` than one (m).
    pub(super) fn excavate_ground(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        at: [f32; 3],
        wider: f32,
        by: Killer,
    ) {
        // Training has fixed floors and cover for both sides of a match.
        if rooms::arms::yard::practice(self.room.room) {
            return;
        }
        // Even an intact foundation or the body of a parked car can
        // absorb a direct hit without allowing a terrain cut.
        self.hit_street(ctx, at, 3);
        let prior = self.movement.cuts().clone();
        let radius = RADIUS + wider;
        if !self.movement.excavate_radius(at, radius) {
            // Ice can give way over bedrock. Only support changes in that case.
            if self.landscape.shatter(ctx, at, radius, &self.movement) {
                self.refresh_mob_supports();
            }
            return;
        }
        self.finish_excavation(ctx, at, radius, by, &prior);
    }

    fn finish_excavation(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        at: [f32; 3],
        radius: f32,
        by: Killer,
        prior: &rooms::earth::Excavation,
    ) {
        self.recut_water();
        // Both ice and rubble need the old floor until they have compared
        // it to the new one. The collider swap refreshes all supports.
        self.landscape.shatter(ctx, at, radius, &self.movement);
        if let Some(ruin) = &mut self.ruin {
            ruin.undermine(ctx.colliders(), self.movement.ground(), by);
        }
        self.earth = self.movement.cuts().pack();
        self.refresh_ground(ctx);
        self.publish_passages(ctx, prior, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use std::sync::Arc;

    #[test]
    fn pillar_stops_the_charge_before_the_ground_behind_it() {
        // A crystal stands in its middle, where nobody ever builds.
        let solids = rooms::room_colliders(rooms::DEFAULT_SEED, (0, -6));
        let radius = 1.5;
        let charge = Charge {
            player: PlayerId(1),
            from: [-5., 0., EYE_HEIGHT],
            dir: [1., 0., -0.18],
            first_person: true,
            bore: false,
            power: 1.,
        };
        let [x, _, z] = charge.impact(&solids).unwrap();
        assert!((x + radius).abs() < 0.001 && z > 0.5, "{x} {z}");
    }

    #[test]
    fn a_live_grenade_cuts_field_soil_after_its_fuse_but_smoke_and_practice_leave_it_intact() {
        let (x, y) = rooms::arms::yard::ROOM;
        let yard = format!("pit.{x}.{y}");
        for (zone, action, cuts) in [
            ("pit.0.0", 5, true),
            ("pit.0.0", 6, false),
            (&yard, 5, false),
        ] {
            let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
            let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
            let mut room = ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                config,
            );
            let claims = TicketClaims::new("thrower", zone, u64::MAX, "pin", Role::Player);
            let client = room.join(&claims, 0, "").unwrap().client;
            let player = *room.zone().players.keys().next().unwrap();
            room.zone_mut().place_player(player, 7., 0.);
            // Release a sticky or smoke canister straight into the floor.
            let throw = PitInput {
                buttons: PitInput::AIM | (2 * PitInput::SEED_ONE),
                shot: (3 << 12) | action,
                pitch: -1.5,
                ..Default::default()
            };
            room.push_input(client, 1, 1, &throw.to_payload());
            for tick in 1..=100 {
                clock.advance(Duration::from_micros(33_334));
                room.advance();
                room.drain_outbound();
                if tick == 1 {
                    let hands = room.zone().players[&player].hands;
                    assert_eq!(hands.grenades + hands.smoke, 2);
                    assert!(room.zone().earth.is_empty());
                }
            }
            assert_eq!(
                !room.zone().earth.is_empty(),
                cuts,
                "{zone} action {action}"
            );
        }
    }

    #[test]
    fn directed_charge_keeps_the_roof_through_sleep_and_a_regular_charge_breaks_it() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.4.0";
        let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
        let host = || {
            ZoneHost::<MobPit>::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        };
        let mut room = host();
        let claims = TicketClaims::new("miner", zone, u64::MAX, "bore", Role::Player);
        let client = room.join(&claims, 0, "").unwrap().client;
        let player = *room.zone().players.keys().next().unwrap();
        room.zone_mut().place_player(player, 4.5, 4.5);
        let launch = |room: &mut ZoneHost<MobPit>, seq, mode| {
            let cmd = PitInput {
                buttons: PitInput::FIRE | PitInput::BED_TWO | mode,
                yaw: std::f32::consts::PI,
                ..Default::default()
            };
            assert!(cmd.controls().charge() && cmd.firearm().is_none());
            room.push_input(client, seq, seq, &cmd.to_payload());
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            room.drain_outbound();
        };
        launch(&mut room, 1, PitInput::BED_ONE);
        let pos = [-1., 4.5];
        let roof = |room: &ZoneHost<MobPit>| {
            room.zone()
                .movement
                .ground()
                .ground_at(pos, rooms::LAYER_SOIL)
        };
        assert!(roof(&room).is_some());
        let mut restored = host();
        restored.restore(&room.hibernate_state().unwrap(), "");
        assert_eq!(restored.zone().earth, room.zone().earth);
        assert_eq!(roof(&restored), roof(&room));
        for _ in 0..FIRE_COOLDOWN {
            clock.advance(Duration::from_micros(33_334));
            room.advance();
        }
        launch(&mut room, 2, 0);
        assert!(roof(&room).is_none());
        assert_ne!(room.zone().earth, restored.zone().earth);
    }

    #[test]
    fn a_sleeping_room_remembers_a_middle_floor_and_loads_a_single_level_save() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.4.0";
        let host = || {
            ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
            )
        };
        let join = |room: &mut ZoneHost<MobPit>, name: &str| {
            let claims = TicketClaims::new(name, zone, u64::MAX, name, Role::Player);
            let distributed_game::Viewer::Player(player) =
                room.join(&claims, 0, "").unwrap().viewer
            else {
                panic!("player")
            };
            player
        };
        let mut room = host();
        let player = join(&mut room, "wayfarer");
        let pit = room.zone_mut();
        let walk = &mut pit.movement;
        let (cx, cy) = (0., 4.);
        let mut drill = |x: f32, y: f32, dir: [f32; 3]| {
            let z = walk.ground().ground_at([x, y], GROUND_MASK).unwrap().height;
            let route = walk
                .plan_bore([x, y, z], dir, dir[2] < 0., &walk.colliders())
                .unwrap();
            walk.set_cuts(route.cuts);
        };
        // A pitched drive from the east passes beneath a level one
        // from the north and both still have their own ceilings.
        for x in [15., 9., 3.] {
            drill(x, cy, [-1., 0., -0.5]);
        }
        for y in [13., 7.] {
            drill(cx, y, [0., -1., 0.]);
        }
        let bed = walk.terrain();
        let roofs: Vec<_> = walk.cuts().roofs_at(&bed.heights, [cx, cy]).collect();
        assert_eq!(roofs.len(), 2, "{roofs:?}");
        let mid = roofs[1].top;
        let lower = bed.surface(cx, cy).unwrap().0;
        pit.earth = walk.cuts().pack();
        pit.recut_water();
        pit.place_player(player, cx, cy);
        pit.players.get_mut(&player).unwrap().state.z = mid;
        let bytes = room.hibernate_state().unwrap();
        for (hint, level) in [
            (None, mid),
            (Some(true), lower),
            (Some(false), roofs[0].top),
        ] {
            let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            if let Some(old) = hint {
                json["parked"][0]["underground"] = old.into();
            }
            let mut next = host();
            next.restore(&serde_json::to_vec(&json).unwrap(), "");
            let returned = join(&mut next, "wayfarer");
            let state = next.zone().players[&returned].state;
            assert!(
                (state.z - level).abs() < 0.02,
                "{hint:?} restored at {state:?} instead of {level}"
            );
        }
    }

    #[test]
    fn a_sleeping_room_remembers_who_was_under_the_road() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.4.0";
        let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
        let host = || {
            ZoneHost::<MobPit>::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        };
        let join = |room: &mut ZoneHost<MobPit>, name: &str| {
            let claims = TicketClaims::new(name, zone, u64::MAX, name, Role::Player);
            let joined = room.join(&claims, 0, "").unwrap();
            let distributed_game::Viewer::Player(id) = joined.viewer else {
                panic!()
            };
            (id, joined.client)
        };
        let mut room = host();
        let (miner, client) = join(&mut room, "miner");
        let (hiker, _) = join(&mut room, "hiker");
        room.zone_mut().place_player(miner, 4.5, 4.5);
        let shot = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO | PitInput::BED_ONE,
            yaw: std::f32::consts::PI,
            ..Default::default()
        };
        room.push_input(client, 1, 1, &shot.to_payload());
        clock.advance(Duration::from_micros(33_334));
        room.advance();
        let pit = room.zone_mut();
        pit.place_player(hiker, -1.5, 4.5);
        pit.place_player(miner, -1.5, 4.5);
        let below = floor_from(pit.movement.ground(), [-1.5, 4.5], -3.);
        assert!(below < -2.5 && pit.players[&hiker].state.z.abs() < 0.01);
        pit.players.get_mut(&miner).unwrap().state.z = below;
        pit.mobs[0].support.z = below;
        pit.place_mob(1, -2., 4.5);
        assert!(pit.mobs[0].support.z < -2.5);
        let bytes = room.hibernate_state().unwrap();
        let mut restored = host();
        restored.restore(&bytes, "");
        for (name, level) in [("hiker", 0.), ("miner", below)] {
            let (id, _) = join(&mut restored, name);
            let p = restored.zone().players[&id].state;
            assert!((p.x + 1.5).hypot(p.y - 4.5) < 0.001);
            assert!(
                (p.z - level).abs() < 0.01,
                "{name} rejoined at {} instead of {level}",
                p.z
            );
        }
        assert!(restored.zone().mobs[0].support.z < -2.5);

        // Someone opens the road while both players are away. A saved
        // level selects a current support, never a stale world height.
        let mut opened = host();
        opened.restore(&bytes, "");
        let (digger, client) = join(&mut opened, "digger");
        opened.zone_mut().place_player(digger, 4.5, 4.5);
        let blast = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO,
            ..shot
        };
        opened.push_input(client, 1, 1, &blast.to_payload());
        clock.advance(Duration::from_micros(33_334));
        opened.advance();
        let bed = floor_at(opened.zone().movement.ground(), -1.5, 4.5);
        assert!(bed < -2.5);
        for name in ["hiker", "miner"] {
            let (id, _) = join(&mut opened, name);
            let p = opened.zone().players[&id].state;
            assert!(
                (p.z - bed).abs() < 0.01,
                "{name} stood on the missing road at {}",
                p.z
            );
        }
    }

    #[test]
    fn a_demolition_charge_digs_wider_hurts_further_and_takes_longer() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.0.0";
        let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
        let after = |more: u16| {
            let mut room = ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                config,
            );
            let claims = TicketClaims::new("miner", zone, u64::MAX, "charge", Role::Player);
            let client = room.join(&claims, 0, "").unwrap().client;
            let player = *room.zone().players.keys().next().unwrap();
            room.zone_mut().place_player(player, 7., -5.);
            // Out of reach of the small one.
            room.zone_mut().place_mob(1, 7., 5.);
            room.zone_mut().mobs[0].hp = 100;
            let charge = PitInput {
                buttons: PitInput::FIRE | PitInput::BED_TWO | more,
                yaw: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            };
            room.push_input(client, 1, 1, &charge.to_payload());
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            let pit = room.zone();
            let dug = |r: f32| {
                let at = [7. + r, 0.];
                pit.movement
                    .ground()
                    .terrain()
                    .unwrap()
                    .height_at(at)
                    .unwrap()
                    .0
            };
            (
                pit.mobs[0].hp,
                pit.players[&player].fire_cd,
                dug(0.) - dug(3.5),
            )
        };
        let (small, bomb) = (after(0), after(PitInput::NO_COMP));
        assert!(small.0 == 100 && bomb.0 < 90, "{small:?} {bomb:?}");
        assert_eq!((small.1, bomb.1), (FIRE_COOLDOWN, BOMB_COOLDOWN));
        // The large crater reaches where the ground beside a small one stands.
        assert!(bomb.2 > small.2 + 0.2, "{small:?} {bomb:?}");
    }

    #[test]
    fn a_drawdown_replicates_without_recutting_the_floor_and_wakes_at_the_last_level() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.0.0";
        let host = || {
            let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
            ZoneHost::<MobPit>::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        };
        let mut room = host();
        let claims = TicketClaims::new("shore", zone, u64::MAX, "charge", Role::Player);
        let client = room.join(&claims, 0, "").unwrap().client;
        let player = *room.zone().players.keys().next().unwrap();
        room.zone_mut().place_player(player, 11.5, -13.);
        let charge = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO,
            yaw: -std::f32::consts::FRAC_PI_2,
            ..Default::default()
        };
        room.push_input(client, 1, 1, &charge.to_payload());
        let step = |room: &mut ZoneHost<MobPit>| {
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            room.drain_outbound();
            Project::<PitView>::view(room.zone()).unwrap()
        };
        let start = step(&mut room);
        assert!(!start.earth.is_empty() && !start.pools.is_empty());
        for _ in 0..8 {
            step(&mut room);
        }
        let later = step(&mut room);
        assert_eq!(start.earth, later.earth);
        assert_ne!(start.pools, later.pools);
        let mut next = host();
        next.restore(&room.hibernate_state().unwrap(), "");
        let resumed = Project::<PitView>::view(next.zone()).unwrap();
        assert_eq!(later.pools, resumed.pools);
        assert_eq!(
            next.zone().movement.dry_cuts().pools(),
            room.zone().movement.dry_cuts().pools()
        );
    }

    #[test]
    fn charge_obeys_cooldown_lowers_support_and_survives_hibernation() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.0.0";
        let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
        let host = || {
            ZoneHost::<MobPit>::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        };
        let mut room = host();
        let claims = TicketClaims::new("miner", zone, u64::MAX, "charge", Role::Player);
        let client = room.join(&claims, 0, "").unwrap().client;
        let player = *room.zone().players.keys().next().unwrap();
        room.zone_mut().place_player(player, 7., -5.);
        room.zone_mut().place_mob(1, 7., 0.);
        room.zone_mut().mobs[0].hp = 100;
        let before = room.zone().mobs[0].support.z;
        let charge = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO,
            yaw: std::f32::consts::FRAC_PI_2,
            ..Default::default()
        };
        let launch = |room: &mut ZoneHost<MobPit>, seq| {
            room.push_input(client, seq, seq, &charge.to_payload());
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            room.drain_outbound();
        };
        launch(&mut room, 1);
        let pit = room.zone();
        let report = Project::<PitView>::view(pit).unwrap().earth;
        assert!(!report.is_empty());
        assert!(pit.mobs[0].hp < 100);
        assert!(pit.mobs[0].support.z < before - 0.2);
        launch(&mut room, 2);
        assert_eq!(room.zone().earth, report, "cooldown rejected the duplicate");
        let saved = room.hibernate_state().unwrap();
        let mut restored = host();
        restored.restore(&saved, "");
        assert_eq!(restored.zone().earth, report);
        assert_eq!(
            restored.zone().movement.terrain(),
            room.zone().movement.terrain()
        );
        let mut old: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        old.as_object_mut().unwrap().remove("earth");
        let mut legacy = host();
        legacy.restore(&serde_json::to_vec(&old).unwrap(), "");
        assert!(legacy.zone().restored && legacy.zone().earth.is_empty());
    }
}
