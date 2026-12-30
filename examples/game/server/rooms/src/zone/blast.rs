//! Impact charges share the ranged cooldown, and a demolition charge takes
//! longer. Only a direction travels upstream. The room resolves the first obstruction and the affected soil.
use super::*;

/// How much more is in a demolition charge. It reaches as many times further as
/// the cube root of that.
const BOMB: f32 = 40.;

pub(super) struct Charge {
    player: PlayerId,
    from: [f32; 3],
    dir: [f32; 3],
    first_person: bool,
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
            let aim = solids
                .terrain()?
                .height_at([x + dx, y + dy])
                .map_or(z - EYE_HEIGHT, |p| p.0);
            [dx, dy, aim - z - 0.01]
        };
        let hit = solids.raycast(&Ray::new(self.from, dir, 22.).mask(LASER_MASK))?;
        // Each cell owns only its interior, never the simulated overlap.
        (hit.point[0].abs().max(hit.point[1].abs()) <= movement::HALF).then_some(hit.point)
    }
}

impl MobPit {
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
        let Some(at @ [x, y, z]) = charge.impact(ctx.colliders()) else {
            ctx.send(
                charge.player,
                &PitEvent::Activity {
                    message: "Aim at ground in this room".into(),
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
            let pressure = size * (1. - distance / (size * (rooms::earth::RADIUS + 0.7)));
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
        if size > 1. {
            self.city_changed |= self.city_damage.blast(&self.buildings, at, size);
        }
        self.excavate_ground(ctx, at, size - 1., by);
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
        let mut dug = self.movement.excavate(at);
        if wider > 0. {
            for [x, y] in [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]] {
                let on =
                    |v: f32, way: f32| (v + wider * way).clamp(-movement::HALF, movement::HALF);
                dug |= self.movement.excavate([on(at[0], x), on(at[1], y), at[2]]);
            }
        }
        if !dug {
            // Ice can give way over bedrock. Only support changes in that case.
            if self.landscape.shatter(ctx, at, &self.movement) {
                self.refresh_mob_supports();
            }
            return;
        }
        // Both ice and rubble need the old floor until they have compared
        // it to the new one. The collider swap refreshes all supports.
        self.landscape.shatter(ctx, at, &self.movement);
        if let Some(ruin) = &mut self.ruin {
            ruin.undermine(ctx.colliders(), self.movement.ground(), by);
        }
        self.earth = self.movement.cuts().pack();
        self.refresh_ground(ctx);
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
