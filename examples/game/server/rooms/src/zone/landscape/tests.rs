use super::*;

const START: u32 = 1_798_011_322;

fn patch(x: i32, y: i32, second: u32) -> Landscape {
    let context = PitRoomContext {
        seed: rooms::DEFAULT_SEED,
        x,
        y,
    };
    let movement = RoomMovement::new(context);
    Landscape::new(
        context,
        movement.layout(),
        &movement,
        u64::from(second) * 1000,
    )
}

fn standing([x, y]: [f32; 2]) -> MoveState {
    MoveState {
        x,
        y,
        ..Default::default()
    }
}

#[test]
fn flame_harm_only_reaches_dry_nearby_grounded_travellers() {
    let mut land = patch(-16, 16, START);
    let time = f64::from(land.second);
    let fuel = land
        .fuel_sites
        .sites
        .iter()
        .copied()
        .find(|site| {
            let p = living::world(&land.context, site.point);
            let vortex = Front::at(land.context.seed, p, time).vortex;
            (p[0] - vortex[0]).hypot(p[1] - vortex[1]) > 12.
                && land
                    .fuel_sites
                    .exposed(site.point, site.elevation, land.field, 1.)
        })
        .expect("dry fuel away from a vortex");
    assert!(land.woods.kindle(fuel.point, 1.));
    let state = MoveState {
        z: fuel.elevation,
        ..standing(fuel.point)
    };
    assert_eq!(land.harm(state), 4);
    for travel in [living::SWIM, living::DIVE, living::BOAT, living::ICE] {
        assert_eq!(land.harm(MoveState { travel, ..state }), 0);
    }
    assert_eq!(
        land.harm(MoveState {
            z: fuel.elevation + 4.,
            ..state
        }),
        0
    );
    let dry = land.field;
    land.field = WaterField([fuel.elevation + 0.05; 4]);
    assert_eq!(land.harm(state), 0);
    land.field = dry;
    let mut hp = PLAYER_HP;
    assert_eq!(
        land.action(state, &mut hp),
        Some("Fire doused · wet ground")
    );
    assert_eq!(land.harm(state), 0);
    assert_eq!(land.action(state, &mut hp), None);
}

fn reopen(land: &Landscape, gap: u32) -> Landscape {
    let body = serde_json::to_vec(&land.snapshot()).unwrap();
    let mut restored = patch(land.context.x, land.context.y, land.second + gap);
    restored.restore(serde_json::from_slice(&body).unwrap());
    restored
}

#[test]
fn repeated_room_wakes_keep_fractional_fuel_and_legacy_snapshot_compatibility() {
    let mut land = patch(5, -17, START);
    let idle = serde_json::to_value(land.snapshot()).unwrap();
    assert!(idle.get("precise_fire").is_none() && idle.get("wet_history").is_none());
    let (index, site) = land
        .fuel_sites
        .sites
        .iter()
        .enumerate()
        .find(|(i, s)| !s.tree && land.woods.front.fuel[*i] > 0.05)
        .unwrap();
    let point = site.point;
    let fuel = land.woods.front.fuel[index];
    land.history_due = false;
    land.woods
        .restore_precise(&[(index as u8, 0., 4. / 7.)], 0.);
    let original = land.woods.visible.clone();
    let saved = serde_json::to_value(land.snapshot()).unwrap();
    assert!(saved.get("precise_fire").is_some());
    let mut legacy = saved.clone();
    for field in ["precise_fire", "fire_checkpoint", "fire_ms"] {
        legacy.as_object_mut().unwrap().remove(field);
    }
    let mut old = patch(5, -17, START);
    old.restore(serde_json::from_value(legacy).unwrap());
    assert_eq!(old.woods.visible, original);
    for _ in 0..10 {
        land = reopen(&land, 5);
    }
    let sample = land.woods.front.sample(point[0].into(), point[1].into());
    let expected = 4. / 7. - 50. * 0.004;
    assert!((sample.char / fuel - expected).abs() < 0.00002);
    assert!((sample.char + sample.fuel - fuel).abs() < 0.00002);
}

#[test]
fn shared_harvest_is_single_use_and_regrows_while_the_room_sleeps() {
    for (x, y, i) in [(-12, 18, 0), (-12, 18, 1), (-12, 18, 2), (-16, 16, 3)] {
        let mut land = patch(x, y, START);
        let p = if i == 3 {
            land.sites.tree.unwrap()
        } else {
            land.sites.garden.unwrap().plot(i)
        };
        let span = if i == 3 {
            living::FRUIT_TIME
        } else {
            living::REGROW[i]
        };
        let actor = standing(p);
        let mut hp = 64;
        if i < 3 {
            assert!(!land.exposed(actor, false));
            assert!(land.exposed(actor, true));
        }
        assert_eq!(land.crops(), u32::MAX);
        assert!(land.action(actor, &mut hp).is_some());
        assert_eq!(hp, 82);
        assert_eq!(land.crops().to_le_bytes()[i], 0);
        let mut other = 64;
        assert_eq!(land.action(actor, &mut other), Some("Still growing"));
        assert_eq!(other, 64);
        let mut before = reopen(&land, span - 1);
        assert_eq!(before.action(actor, &mut hp), Some("Still growing"));
        let mut ready = reopen(&land, span);
        assert_eq!(ready.crops(), u32::MAX);
        assert!(ready.action(actor, &mut hp).is_some());
        assert_eq!(hp, 100);
    }
}

#[test]
fn planting_is_a_single_use_shared_harvest_window() {
    let mut land = patch(-12, 18, START);
    let garden = land.sites.garden.unwrap();
    let actor = standing(garden.plot(1));
    let mut hp = 64;
    let read = |land: &Landscape| living::unpack_plantings(land.plantings())[1];
    assert_eq!(read(&land), living::Planting::default());
    assert_eq!(land.sow(actor, 1, 4), "Harvest before sowing");
    assert!(land.action(actor, &mut hp).is_some());
    assert_eq!(hp, 82);
    assert_eq!(read(&land).remaining, living::SOW_WINDOW);
    let harvest = land.harvest;
    for (state, plot, seed) in [
        (actor, 1, 0),
        (actor, 1, living::SEED_COUNT + 1),
        (actor, 3, 4),
        (actor, 0, 4),
        (standing([19., 19.]), 1, 4),
        (
            MoveState {
                travel: living::BOAT,
                ..actor
            },
            1,
            4,
        ),
        (
            MoveState {
                travel: living::SWIM,
                ..actor
            },
            1,
            4,
        ),
        (MoveState { air: 2, ..actor }, 1, 4),
    ] {
        assert_ne!(land.sow(state, plot, seed), "Seed planted");
        assert_eq!(land.harvest, harvest);
        assert_eq!(read(&land).remaining, living::SOW_WINDOW);
    }
    // A guest can take the once-only opportunity. A second request in the
    // same authority tick must neither change the variety nor restart growth.
    let mut guest = reopen(&land, 14);
    assert_eq!(read(&guest).remaining, 1);
    assert_eq!(guest.sow(actor, 1, living::SEED_COUNT), "Seed planted");
    assert_eq!(
        read(&guest),
        living::Planting {
            seed: living::SEED_COUNT,
            remaining: 0,
            sown: true
        }
    );
    let end = guest.harvest[1];
    assert_eq!(end, guest.second + living::REGROW[1]);
    assert_eq!(guest.crops().to_le_bytes()[1], 0);
    assert_eq!(guest.sow(actor, 1, 2), "Harvest before sowing");
    assert_eq!(guest.harvest[1], end);
    assert_eq!(read(&guest).seed, living::SEED_COUNT);
    assert!(living::unpack_plantings(guest.plantings())
        .iter()
        .enumerate()
        .all(|(i, p)| i == 1 || *p == living::Planting::default()));

    let mut ready = reopen(&guest, living::REGROW[1]);
    assert_eq!(
        read(&ready),
        living::Planting {
            seed: living::SEED_COUNT,
            remaining: 0,
            sown: false
        }
    );
    assert!(ready.action(actor, &mut hp).is_some());
    assert_eq!(ready.sow(actor, 1, living::SEED_COUNT), "Seed planted");
    let mut again = reopen(&ready, living::REGROW[1]);
    assert!(again.action(actor, &mut hp).is_some());
    assert_eq!(again.sow(actor, 1, 2), "Seed planted");
    assert_eq!(read(&again).seed, 2);
}

#[test]
fn expired_or_ignored_sowing_keeps_species_and_original_growth_across_sleep() {
    let mut land = patch(-12, 18, START);
    let actor = standing(land.sites.garden.unwrap().plot(0));
    let mut hp = 64;
    assert!(serde_json::to_value(land.snapshot())
        .unwrap()
        .get("plantings")
        .is_none());
    assert!(land.action(actor, &mut hp).is_some());
    let end = land.harvest[0];
    let current = serde_json::to_value(land.snapshot()).unwrap();
    let mut legacy = current.clone();
    legacy.as_object_mut().unwrap().remove("plantings");
    let mut cold = patch(-12, 18, START + 1);
    cold.restore(serde_json::from_value(legacy).unwrap());
    assert_eq!(cold.plantings(), 0);
    assert_eq!(cold.harvest[0], end);
    assert_eq!(cold.sow(actor, 0, 8), "Harvest before sowing");
    let mut expired = reopen(&land, u32::from(living::SOW_WINDOW));
    assert_eq!(expired.plantings(), 0);
    assert_eq!(expired.sow(actor, 0, 8), "Harvest before sowing");
    assert_eq!(expired.harvest[0], end);
    assert!(expired.growth(0) < 1.);

    assert_eq!(land.sow(actor, 0, 7), "Seed planted");
    let mut ready = reopen(&land, living::REGROW[0]);
    assert!(ready.action(actor, &mut hp).is_some());
    let end = ready.harvest[0];
    let mut expired = reopen(&ready, u32::from(living::SOW_WINDOW));
    assert_eq!(
        living::unpack_plantings(expired.plantings())[0],
        living::Planting {
            seed: 7,
            remaining: 0,
            sown: false
        }
    );
    assert_eq!(expired.sow(actor, 0, 8), "Harvest before sowing");
    assert_eq!(expired.harvest[0], end);

    let mut orchard = patch(-16, 16, START);
    let fruit = standing(orchard.sites.tree.unwrap());
    assert!(orchard.action(fruit, &mut hp).is_some());
    assert_eq!(orchard.plantings(), 0);
}

#[test]
fn fire_revokes_sowing_without_creating_a_window_or_losing_the_species() {
    let mut land = patch(-12, 18, START);
    let garden = land.sites.garden.unwrap();
    let point = garden.plot(2);
    let actor = standing(point);
    let index = Scar::index(living::uv(point));
    let mut hp = 64;
    let read = |land: &Landscape| living::unpack_plantings(land.plantings())[2];
    assert!(land.action(actor, &mut hp).is_some());
    assert_eq!(land.sow(actor, 2, 14), "Seed planted");
    assert!(read(&land).sown);

    // A burning bed is extinguished through normal dousing, then reopened.
    // Preserve first-growth anatomy even after the young plant was lost.
    land.woods.front.heat[index] = 0.8;
    land.woods.encode();
    assert!(Scar::at(&land.woods.visible, living::uv(point)).harvest_blocked());
    land.douse(point, 5.8);
    assert_eq!(
        read(&land),
        living::Planting {
            seed: 14,
            remaining: 0,
            sown: true
        }
    );
    let young = reopen(&land, 2);
    assert_eq!(read(&young), read(&land));
    assert!(young.growth(2) < 1.);
    let mut recovered = reopen(&land, living::REGROW[2] + 180);
    assert_eq!(
        read(&recovered),
        living::Planting {
            seed: 14,
            remaining: 0,
            sown: false
        }
    );
    assert_eq!(recovered.sow(actor, 2, 4), "Harvest before sowing");
    assert!(recovered.action(actor, &mut hp).is_some());
    assert_eq!(read(&recovered).remaining, living::SOW_WINDOW);

    recovered.woods.front.heat[index] = 0.8;
    recovered.woods.encode();
    assert_eq!(recovered.sow(actor, 2, 4), "Plot recovering from fire");
    assert_eq!(read(&recovered).remaining, 0);
    recovered.douse(point, 5.8);
    assert_eq!(read(&recovered).seed, 14);
    assert_ne!(recovered.sow(actor, 2, 4), "Seed planted");
}

#[test]
fn newly_sown_first_growth_survives_hot_recovery_until_the_harvest_gate_opens() {
    let mut land = patch(-12, 18, START);
    let point = land.sites.garden.unwrap().plot(0);
    let index = Scar::index(living::uv(point));
    let actor = standing(point);
    let read = |land: &Landscape| living::unpack_plantings(land.plantings())[0];
    assert!(land.action(actor, &mut 64).is_some());
    assert_eq!(land.sow(actor, 0, 16), "Seed planted");
    let initial = land.woods.front.fuel[index];
    land.woods.front.char[index] = initial * 0.8;
    land.woods.front.fuel[index] *= 0.2;
    land.woods.front.heat[index] = 0.6;
    land.woods.encode();
    land.refresh_plantings();
    assert!(read(&land).sown);

    // A returning visitor may arrive after the timer ends, while the
    // published fire gate still makes the crop unavailable.
    land.second = land.harvest[0];
    land.woods.front.heat[index] = 0.;
    land.woods.encode();
    land.refresh_plantings();
    assert!(Scar::at(&land.woods.visible, living::uv(point)).harvest_blocked());
    assert!(read(&land).sown);
    assert_eq!(read(&land).remaining, 0);
    let restored = reopen(&land, 0);
    assert_eq!(read(&restored), read(&land));

    land.woods.front.char[index] = initial * 0.1;
    land.woods.front.fuel[index] = initial * 0.9;
    land.woods.encode();
    land.refresh_plantings();
    assert!(!Scar::at(&land.woods.visible, living::uv(point)).harvest_blocked());
    assert_eq!(
        read(&land),
        living::Planting {
            seed: 16,
            remaining: 0,
            sown: false
        }
    );
}

#[test]
fn winter_harvest_and_the_published_scar_gate_match_player_prompts() {
    let winter = (START..START + 1536)
        .find(|&second| living::year(rooms::DEFAULT_SEED, f64::from(second)) >= 0.75)
        .unwrap();
    for (x, y, i) in [(-12, 18, 0), (-12, 18, 1), (-12, 18, 2), (-16, 16, 3)] {
        let mut land = patch(x, y, winter);
        let p = if i == 3 {
            land.sites.tree.unwrap()
        } else {
            land.sites.garden.unwrap().plot(i)
        };
        let index = Scar::index(living::uv(p));
        let actor = standing(p);
        let mut hp = 64;
        let initial = land.woods.front.fuel[index];
        // A weak residual heat can round into the published recovery band;
        // use that same band for the action, irrespective of raw fuel mass.
        land.woods.front.heat[index] = 0.08;
        land.woods.encode();
        assert!(Scar::at(&land.woods.visible, living::uv(p)).harvest_blocked());
        assert_eq!(land.action(actor, &mut hp), Some("Still growing"));
        assert_eq!(land.crops().to_le_bytes()[i], 255);
        assert_eq!(hp, 64);

        land.woods.front.heat[index] = 0.;
        land.woods.front.char[index] = initial * (3. / 7.);
        land.woods.encode();
        assert!(Scar::at(&land.woods.visible, living::uv(p)).harvest_blocked());
        assert_eq!(land.action(actor, &mut hp), Some("Still growing"));

        land.woods.front.char[index] = initial * (2. / 7.);
        land.woods.encode();
        assert!(!Scar::at(&land.woods.visible, living::uv(p)).harvest_blocked());
        assert!(land.action(actor, &mut hp).is_some());
        assert_eq!(hp, 82);
        assert_eq!(land.crops().to_le_bytes()[i], 0);
    }
}

#[test]
fn steel_cannot_skip_phase_boundaries_and_only_launches_once() {
    let mut land = patch(4, -17, START);
    // Beside the furnace.
    let [x, y] = land.sites.smithy.expect("a workshop");
    let at = standing([x + 1.5, y]);
    assert!(land.sites.workshop([at.x, at.y]));
    assert!(!land.exposed(at, false));
    assert!(land.exposed(at, true));
    let mut hp = 75;
    assert_eq!(
        land.action(at, &mut hp),
        Some("Furnace lit · melting steel")
    );
    assert_eq!(land.action(at, &mut hp), Some("Wait for the steel to melt"));
    for _ in 0..80 {
        land.heat(0.25);
        if land.forge.liquid >= 0.5 {
            break;
        }
    }
    assert!(land.forge.heat > 0.75 && land.forge.liquid >= 0.5);
    let mut land = reopen(&land, 1);
    assert_eq!(
        land.action(at, &mut hp),
        Some("Pouring steel · cooling the billet")
    );
    assert_eq!(land.smith(), "The billet is still liquid");
    for _ in 0..80 {
        land.heat(0.25);
        if land.forge.liquid < 0.19 {
            break;
        }
    }
    while land.forge.elapsed < Workshop::POUR_SECONDS {
        assert_eq!(land.smith(), "Finishing the pour");
        land.heat(0.25);
    }
    assert_eq!(land.smith(), "Forging fins · hammering the billet");
    land.heat(1.);
    assert_eq!(land.smith(), "The hammer is still falling");
    while land.forge.elapsed < Workshop::FORGE_SECONDS {
        assert_eq!(land.smith(), "The hammer is still falling");
        land.heat(0.25);
    }
    assert!(land.forge.liquid < 0.2);
    assert_eq!(land.smith(), "Welding seams · joining the fins");
    land.heat(1.);
    assert_eq!(land.smith(), "Finishing the weld");
    while land.forge.elapsed < Workshop::WELD_SECONDS {
        assert_eq!(land.smith(), "Finishing the weld");
        land.heat(0.25);
    }
    assert!(land.forge.liquid < 0.2);
    assert_eq!(land.smith(), "Rocket launched");
    assert_eq!(land.smith(), "Launch pad cooling");
    assert_eq!(reopen(&land, 10).forge.stage, 0);
    assert_eq!(hp, 75);
    land.heat(10.);
    land.smith();
    land.heat(78.);
    assert_eq!(reopen(&land, 3).forge.stage, 0);
}

#[test]
fn shock_opens_only_nearby_ice_even_when_the_bed_does_not_move() {
    let mut land = patch(-9, -16, START);
    let room = RoomMovement::new(land.context);
    let p = [4.5, 4.5];
    let ground = room.ground();
    let bottom = floor_at(ground, p[0], p[1]);
    assert_eq!(
        land.mob_support(ground, p, 1.5, &mut None).travel,
        living::ICE
    );
    let affected = |z, radius| land.blast_plates([p[0], p[1], z], radius, ground, &room);
    let radius = rooms::earth::RADIUS;
    assert_eq!(affected(4., radius), 0);
    let bits = affected(bottom, radius);
    let i = living::ice_cell(p);
    assert_ne!(bits & (1 << i), 0);
    let across = 1 << living::ice_cell([-0.5, 4.5]);
    assert_eq!(bits & across, 0);
    let wide = affected(bottom, radius + 2.4);
    assert_eq!(wide & bits, bits);
    assert_ne!(wide & across, 0);
    land.open_plate(i, START + CRACK_SECONDS);
    assert_eq!(
        land.mob_support(ground, p, 1.5, &mut None).travel,
        living::SWIM
    );
    land.advance_to(u64::from(START + CRACK_SECONDS) * 1000);
    assert_eq!(
        land.mob_support(ground, p, 1.5, &mut None).travel,
        living::ICE
    );
}

#[test]
fn a_drawn_down_pool_refreezes_for_players_and_mobs_without_resuming_the_current() {
    let mut land = patch(-9, -16, START);
    let room = RoomMovement::new(land.context);
    let p = [4.5, 4.5];
    let terrain = room.terrain();
    let i = ((p[0] - terrain.min_x) / terrain.cell) as u16
        + terrain.nx * ((p[1] - terrain.min_y) / terrain.cell) as u16;
    let [lo, hi] = i.to_le_bytes();
    let level = land.regional_level(p) - 0.12;
    let [a, b] = ((level * 1000.).round() as i16).to_le_bytes();
    land.dry
        .set_pools(rooms::earth::Pools::unpack(&[lo, hi, 1, a, b]).unwrap());
    let actor = MoveState {
        z: level,
        travel: living::ICE,
        ..standing(p)
    };
    land.open_plate(living::ice_cell(p), START + CRACK_SECONDS);
    for (elapsed, solid) in [(0, false), (CRACK_SECONDS, true)] {
        land.advance_to(u64::from(START + elapsed) * 1000);
        let water = WaterContact::decode(land.ambient(actor));
        assert!((water.level - level).abs() < 0.001);
        assert_eq!(water.velocity, [0.; 2]);
        assert_eq!(water.solid, solid);
        let mob = land.mob_support(room.ground(), p, 1.5, &mut None);
        assert_eq!(mob.travel == living::ICE, solid);
    }
}

#[test]
fn skating_load_breaks_ice_once_and_the_open_lead_survives_a_restart() {
    let mut land = patch(-9, -16, START);
    let p = [4.5, 4.5];
    let mut actor = MoveState {
        z: -0.45,
        travel: living::ICE,
        ..standing(p)
    };
    assert!(WaterContact::decode(land.ambient(actor)).solid);
    assert!(!land.tread(actor, PitInput::default()));
    let loaded = land.loads[living::ice_cell(p)];
    let mut land = reopen(&land, 0);
    assert_eq!(land.loads[living::ice_cell(p)], loaded);
    let rush = PitInput {
        buttons: PitInput::DASH,
        ..Default::default()
    };
    assert!(land.tread(actor, rush));
    assert!(!land.tread(actor, rush));
    assert_eq!(land.cracks.count_ones(), 1);
    assert!(!WaterContact::decode(land.ambient(actor)).solid);
    let mut tired = reopen(&land, CRACK_SECONDS - 1);
    assert_eq!(tired.cracks, land.cracks);
    tired.advance_to(u64::from(START + CRACK_SECONDS) * 1000);
    assert_eq!(tired.cracks, 0);
    assert!(WaterContact::decode(tired.ambient(actor)).solid);
    for mode in [living::SWIM, living::DIVE, living::BOAT] {
        actor.travel = mode;
        assert!(!land.exposed(actor, false));
        assert!(land.exposed(actor, true));
        assert!(!land.tread(actor, rush));
    }
}

#[test]
fn a_snowbound_orchard_resists_lightning_and_laser_after_the_showers_end() {
    let mut land = patch(-16, 16, START);
    let p = land.sites.tree.unwrap();
    let c = land.context;
    let at = living::world(&c, p);
    let weather = living::fuel_weather(&c, p, f64::from(START));
    assert_eq!(Front::at(c.seed, at, f64::from(START)).rain, 0.);
    assert_eq!(
        weather.ignition_block(0.09, 0.09),
        Some(distributed_game_world::ecology::woodland::FuelBlock::SnowCover)
    );
    let room = RoomMovement::new(c);
    let [x, y] = p;
    let z = floor_at(room.ground(), x, y) + 1.4;
    land.laser([x - 4., y, z], [x + 2., y, z], &room);
    assert!(land.woods.visible.is_empty());
    let strike = living::orchard_strikes(&c, p, START + 3 * 192)[1].unwrap();
    assert!(strike > START);
    let mut fresh = patch(c.x, c.y, strike - 1);
    fresh.history_due = false;
    fresh.advance_to(u64::from(strike) * 1000);
    assert_eq!(fresh.strike, strike);
    assert!(fresh.woods.visible.is_empty());
    assert!(reopen(&fresh, 10).woods.visible.is_empty());
}

#[test]
fn a_dry_strike_burns_an_orchard_before_the_showers_arrive() {
    let mut land = patch(-88, -94, START);
    let p = land.sites.tree.unwrap();
    land.advance_to(land.last_ms);
    let initial_strike = land.strike;
    let mut found = false;
    let mut peak_rain = 0.0_f32;
    let mut after = 0;
    for _ in 0..(192 * 4 * 10) {
        land.advance_to(land.last_ms + 250);
        if !found && land.strike > initial_strike {
            found = true;
            assert!(land.woods.front.sample(p[0].into(), p[1].into()).heat > 0.45);
            assert_eq!(land.crops().to_le_bytes()[3], 0);
            let saved = reopen(&land, 0);
            assert_eq!(saved.strike, land.strike);
            assert_eq!(saved.woods.visible, land.woods.visible);
        }
        if found {
            peak_rain = peak_rain.max(
                Front::at(
                    land.context.seed,
                    living::world(&land.context, p),
                    land.last_ms as f64 * 0.001,
                )
                .rain,
            );
            after += 1;
            if after >= 4 * 72 {
                break;
            }
        }
    }
    assert!(found && peak_rain > 0.1, "strike={found} rain={peak_rain}");
    // Rain varies across the band. A partly sheltered woodland may keep
    // burning until the remaining fuel is spent; a cold reload still ages it.
    let future = reopen(&land, 600);
    assert_eq!(future.woods.front.sample(p[0].into(), p[1].into()).heat, 0.);
    if future.strike == land.strike {
        assert!(future.woods.visible.is_empty());
        assert_eq!(future.crops().to_le_bytes()[3], 255);
    }
}

#[test]
fn a_doused_scar_does_not_keep_an_empty_room_ticking() {
    let mut land = patch(-88, -94, START);
    let tree = land.sites.tree.unwrap();
    assert!(land.ignite(tree, EMBER_LIMIT));
    assert_eq!(land.seam_work(), Some("seam fire"));
    for _ in 0..16 {
        land.advance_to(land.last_ms + SURVEY_MS);
    }
    land.douse(tree, DOUSE_RADIUS);
    assert!(land.fire_until > land.second);
    assert!(!land.woods.visible.is_empty(), "the charred ground remains");
    assert!(land.woods.front.embers.is_empty());
    assert!(!(0..GRID * GRID).any(|i| land.woods.has_flame(i)));
    assert_eq!(land.seam_work(), None);
}

#[test]
fn laser_respects_the_resolved_segment_and_quenching_persists_across_sleep() {
    let mut land = patch(-88, -94, START);
    let room = RoomMovement::new(land.context);
    let [x, y] = land.sites.tree.unwrap();
    let z = floor_at(room.ground(), x, y) + 1.4;
    let origin = [x - 4., y, z];
    land.laser(origin, [x - 2., y, z], &room);
    assert!(land.woods.visible.is_empty());
    land.laser(origin, [x + 2., y, z], &room);
    let actor = standing([x - 1.2, y]);
    let mut hp = 70;
    assert_eq!(
        land.action(actor, &mut hp),
        Some("Fire doused · wet ground")
    );
    let mut land = reopen(&land, 1);
    assert!(!land.ignite([x, y], EMBER_LIMIT));
    assert_eq!(land.woods.front.sample(x.into(), y.into()).heat, 0.);
    assert_eq!(hp, 70);
    let mut dried = reopen(&land, 90);
    assert!(dried.ignite([x, y], EMBER_LIMIT));
}

#[test]
fn embers_move_one_lane_downwind_with_bounded_relays() {
    let mut source = patch(4, -17, START);
    let mut target = patch(5, -17, START);
    let pos = (0..GRID)
        .find_map(|lane| {
            let y = (lane as f32 + 0.5) * ROOM_SIZE / GRID as f32 - movement::HALF;
            let fuel = |room: &Landscape, x: f64| {
                let cell = room.woods.front.sample(x, y.into());
                cell.fuel > 0.
                    && cell.elevation > f64::from(room.field.at(living::uv([x as f32, y])))
            };
            (fuel(&source, 18.) && fuel(&target, -18.)).then_some([18., y])
        })
        .expect("dry fuel on both sides");
    assert!(source.ignite(pos, EMBER_LIMIT));
    source.woods.step(0.25, source.weather.wind, 0., |_| -0.48);
    let (to, PitMessage::Ember { lane, hops, sent }) = source.windborne().unwrap() else {
        panic!("wrong message")
    };
    assert_eq!(to, room_zone((5, -17)));
    assert_eq!(hops, EMBER_LIMIT - 1);
    assert!(source.windborne().is_none());
    let sender = |x| ZoneSender {
        zone: room_zone((4 + x, -17)),
        principal: None,
    };
    target.receive(&sender(-1), lane, hops, sent);
    target.receive(&sender(0), lane, hops, sent - 13);
    target.receive(&sender(0), lane, EMBER_LIMIT, sent);
    target.receive(&sender(0), u8::MAX, hops, sent);
    assert!(target.woods.visible.is_empty());
    target.receive(&sender(0), lane, hops, sent);
    assert!(target.woods.front.sample(-18., pos[1].into()).heat > 0.);
    assert_eq!(target.hops, 1);
    let mut last = patch(5, -17, START);
    last.receive(&sender(0), lane, 0, sent);
    last.woods.step(0.25, [-9., 0.], 0., |_| -0.48);
    assert!(last.windborne().is_none());
}

#[test]
fn a_fracture_in_the_shared_apron_survives_handoff_without_breaking_the_next_plate() {
    let mut west = patch(-15, -18, START);
    let mut east = patch(-14, -18, START);
    let on_ice = |x| MoveState {
        x,
        y: -19.,
        z: -0.3,
        travel: living::ICE,
        ..Default::default()
    };
    let before = on_ice(20.25);
    let after = on_ice(-19.75);
    let standing = west.ambient(before);
    assert!(WaterContact::decode(standing).solid);
    assert_eq!(standing, east.ambient(after));
    // A player in the outgoing zone dashes a quarter metre into an
    // adjoining ice plate, before ownership switches at 0.5 m.
    let dash = PitInput {
        buttons: PitInput::DASH,
        ..Default::default()
    };
    assert!(west.tread(before, dash));
    assert_eq!(west.cracks, 0);
    assert!(!west.fractured([19.75, -19.]));
    let notices = west.fracture_notices([before.x, before.y]);
    assert_eq!(notices.len(), 3, "one corner overlaps three other surveys");
    let (_, PitMessage::IceFracture { x, y, cell, until }) = notices
        .into_iter()
        .find(|(z, _)| z == "pit.-14.-18")
        .unwrap()
    else {
        panic!("owner must receive the break")
    };
    let from = |zone| ZoneSender {
        zone: room_zone(zone),
        principal: None,
    };
    east.receive_fracture(&from((-16, -18)), x, y, cell, until);
    east.receive_fracture(&from((-15, -18)), x, y, 63, until);
    assert_eq!(
        east.cracks, 0,
        "reject notifications outside the sender's survey"
    );
    let sender = from((-15, -18));
    east.receive_fracture(&sender, x, y, cell, until);
    assert_eq!(east.cracks, 1);
    assert_eq!(east.ambient(after), west.ambient(before));
    assert!(!WaterContact::decode(east.ambient(after)).solid);
    for gap in [1, CRACK_SECONDS - 1, CRACK_SECONDS] {
        let local = reopen(&west, gap);
        let mut owner = reopen(&east, gap);
        owner.receive_fracture(&sender, x, y, cell, until);
        assert_eq!(local.ambient(before), owner.ambient(after));
        assert_eq!(local.fractured([before.x, before.y]), gap < CRACK_SECONDS);
        assert_eq!(owner.fractured([after.x, after.y]), gap < CRACK_SECONDS);
    }
}

#[test]
fn cold_destination_merges_carried_and_durable_fractures_once() {
    let mut west = patch(-15, -18, START);
    let mut east = patch(-14, -18, START + 1);
    let owner = east.context;
    let plate = Plate::at(owner, [-19.75, -19.]);
    let slot = plate.slot((west.context.x, west.context.y)).unwrap();
    west.open_plate(slot, START + CRACK_SECONDS);
    let carry = west.carried_fractures((-14, -18));
    assert_eq!(
        carry,
        vec![Fracture {
            plate,
            until: START + CRACK_SECONDS
        }]
    );
    // The zone message was refused before the destination woke.
    east.apply_carried_fractures("pit.-15.-18", carry.clone());
    assert_eq!(east.cracks, 1);
    east.apply_seams(carry.clone(), Vec::new());
    assert_eq!(east.thaw[0], START + CRACK_SECONDS);
    let mut other = patch(-14, -18, START + 2);
    // Another player enters without the signed transfer.
    other.apply_seams(carry.clone(), Vec::new());
    assert_eq!(other.cracks, 1);
    let mut expired = patch(-14, -18, START + CRACK_SECONDS);
    expired.apply_seams(carry, Vec::new());
    assert_eq!(expired.cracks, 0);
}

fn west_edge(lane: u8) -> [f32; 2] {
    [-20., f32::from(lane) * 4. - 18.]
}

fn west_landing(land: &Landscape, lane: u8) -> Option<living::FuelSample> {
    land.fuel_sites.sample_at([-18., west_edge(lane)[1]])
}

fn dry_west_landing(land: &Landscape, lane: u8, second: u32) -> Option<living::FuelSample> {
    let fuel = west_landing(land, lane)?;
    let time = f64::from(second);
    let c = &land.context;
    let air = living::fuel_weather(c, west_edge(lane), time);
    let weather = living::fuel_weather_at_altitude(c, fuel.point, time, fuel.altitude);
    let wetness = land.woods.moisture_since(fuel.point, &[], 0.);
    (air.rain <= 0.36
        && fuel.dry_at(living::water_field(c, time))
        && land.woods.can_kindle(fuel.point, weather, wetness))
    .then_some(fuel)
}

#[test]
fn delivered_ember_remembers_its_identity_after_sleep_and_dousing() {
    let mut target = patch(5, -17, START);
    let (lane, fuel) = (0..GRID as u8)
        .find_map(|lane| dry_west_landing(&target, lane, START).map(|fuel| (lane, fuel)))
        .expect("a dry supported landing");
    let e = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent: START,
    };
    target.apply_seams(Vec::new(), vec![e]);
    assert!(!target.woods.visible.is_empty());
    assert!(target.woods.release_at(fuel.point) > 0.);
    target.douse(fuel.point, 5.);
    let mut restored = reopen(&target, 1);
    let before = restored.woods.visible.clone();
    restored.apply_seams(Vec::new(), vec![e]);
    assert_eq!(restored.woods.visible, before);
    assert_eq!(restored.seen_embers, vec![e]);
}

#[test]
fn an_ember_on_blocked_ground_cannot_move_to_the_coarse_cell_anchor() {
    let (room, lane, anchor) = [(5, -17), (-12, 18), (-88, -94), (2, -7)]
        .into_iter()
        .find_map(|room| {
            let probe = patch(room.0, room.1, START + 50);
            (0..GRID as u8).find_map(|lane| {
                let passage =
                    living::fuel_weather(&probe.context, west_edge(lane), f64::from(probe.second));
                if west_landing(&probe, lane).is_some() || passage.rain > 0.36 {
                    return None;
                }
                let anchor = probe.fuel_sites.at([-18., west_edge(lane)[1]]).point;
                let site = probe.fuel_sites.sample_at(anchor)?;
                let weather = living::fuel_weather_at_altitude(
                    &probe.context,
                    anchor,
                    f64::from(probe.second),
                    site.altitude,
                );
                let moisture = probe.woods.moisture_since(anchor, &[], 0.);
                (site.dry_at(probe.field) && probe.woods.can_kindle(anchor, weather, moisture))
                    .then_some((room, lane, anchor))
            })
        })
        .expect("invalid landing beside dry fuel in its cell");
    let event = Ember {
        x: room.0 - 1,
        y: room.1,
        lane,
        hops: 1,
        sent: START + 50,
    };
    for delay in [0, 30] {
        let mut land = patch(room.0, room.1, event.sent + delay);
        land.apply_seams(Vec::new(), vec![event]);
        assert!(land.woods.visible.is_empty());
        assert_eq!(land.woods.site_scar(anchor), Scar::default());
        assert_eq!(land.hops, 0);
        if delay == 0 {
            assert!(land.ignite(anchor, 0), "the alternate anchor really burns");
        }
    }
}

#[test]
fn a_cold_ember_reconstructs_a_bounded_scar_without_late_relay() {
    let arrival = START + 30;
    let mut target = patch(5, -17, arrival);
    let (sent, lane, fuel) = (START..=START + 10)
        .find_map(|sent| {
            (0..GRID as u8).find_map(|lane| {
                dry_west_landing(&target, lane, sent).map(|fuel| (sent, lane, fuel))
            })
        })
        .expect("dry fuel at packet departure");
    let e = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent,
    };
    target.apply_seams(Vec::new(), vec![e]);
    let scar = target.woods.site_scar(fuel.point);
    assert!(scar.char > 0.1);
    assert_eq!(scar.heat, 0.);
    assert!(!target.woods.has_flame(fuel.index));
    assert_eq!(target.hops, 0);
    assert!(target.seam_work().is_none());
    let previous = target.woods.visible.clone();
    target.apply_seams(Vec::new(), vec![e]);
    assert_eq!(target.woods.visible, previous);
    let mut healed = patch(5, -17, sent + EMBER_MEMORY);
    healed.apply_seams(Vec::new(), vec![e]);
    assert!(healed.woods.visible.is_empty());
}

#[test]
fn delayed_ember_uses_manual_wetness_at_its_actual_arrival_epoch() {
    let survey = patch(5, -17, START);
    let (sent, lane, point) = (START + 3..START + 192 * 2)
        .find_map(|sent| {
            (0..GRID as u8).find_map(|lane| {
                dry_west_landing(&survey, lane, sent).map(|fuel| (sent, lane, fuel.point))
            })
        })
        .expect("real dry ingress for historical ember");
    let event = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent,
    };
    let at = |land: &Landscape| land.woods.site_scar(point);
    let mut dry = patch(5, -17, sent + 35);
    dry.apply_seams(Vec::new(), vec![event]);
    assert!(at(&dry).char > 0.05);

    // The room is doused, goes dormant, and receives an ember only after
    // its private wetness has drained. It must remember the actual ingress.
    let mut wet = patch(5, -17, sent - 2);
    wet.history_due = false;
    wet.douse(point, 5.8);
    let index = Scar::index(living::uv(point)) as u8;
    assert!(wet
        .wet_history
        .iter()
        .any(|r| r.index == index && r.contains(sent)));
    let mut restored = reopen(&wet, 37);
    let restored_fuel = restored
        .woods
        .front
        .sample(point[0].into(), point[1].into());
    assert!(restored_fuel.moisture < distributed_game_world::ecology::woodland::SATURATION);
    restored.apply_seams(Vec::new(), vec![event]);
    assert_eq!(at(&restored).heat, 0.);
    assert_eq!(at(&restored).char, 0.);
    assert_eq!(restored.seen_embers, vec![event]);

    // An ember before the later dousing can leave a small cooled scar, but
    // must never reconstruct a flame or full uninterrupted burn afterward.
    let mut quenched = patch(5, -17, sent + 3);
    quenched.history_due = false;
    quenched.douse(point, 5.8);
    let mut after = reopen(&quenched, 21);
    after.apply_seams(Vec::new(), vec![event]);
    let scar = at(&after);
    assert!((scar.char - (3. * 0.12 - 24. * 0.004)).abs() < 1. / 63.);
    assert_eq!(scar.heat, 0.);
    assert_eq!(after.hops, 0);
    assert!(after.seam_work().is_none());
}

#[test]
fn a_doused_neighbour_in_the_same_cell_neither_blocks_nor_shortens_a_delayed_ember() {
    let survey = patch(5, -17, START);
    let (sent, lane, landing, beside) = (START + 3..START + 192)
        .find_map(|sent| {
            (0..GRID as u8).find_map(|lane| {
                let landing = dry_west_landing(&survey, lane, sent)?;
                let neighbour = (0..16)
                    .filter(|&site| site != landing.local)
                    .find_map(|site| survey.fuel_sites.sample(landing.index, site))?;
                Some((sent, lane, landing, neighbour))
            })
        })
        .expect("two supported metres in one dry ingress cell");
    let event = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent,
    };
    for doused_at in [sent - 2, sent + 3] {
        let mut wet = patch(5, -17, doused_at);
        wet.history_due = false;
        wet.douse(beside.point, 0.35);
        assert!(wet.wet_history.iter().any(|r| r.covers(beside)));
        assert!(!wet.wet_history.iter().any(|r| r.covers(landing)));
        let mut restored = reopen(&wet, sent + 24 - doused_at);
        assert_eq!(restored.wet_history, wet.wet_history);
        restored.apply_seams(Vec::new(), vec![event]);
        let scar = restored.woods.site_scar(landing.point);
        assert!((scar.char - (1. - 24. * 0.004)).abs() < 1. / 63.);
        assert_eq!(scar.heat, 0.);
        assert_eq!(restored.woods.site_scar(beside.point), Scar::default());
    }
}

#[test]
fn a_shared_wet_interval_preserves_launch_times_for_its_separate_metres() {
    let legacy: WetInterval = serde_json::from_str(r#"{ "index":3, "from":100, "until":112 }"#)
        .expect("legacy wet history");
    assert_eq!(legacy.mask, u16::MAX);
    let mut history = vec![legacy];
    remember_wet_sites(&mut history, 3, 0b011, 106, 12);
    remember_wet_sites(&mut history, 3, 0b110, 115, 15);
    let wet = |history: &[WetInterval], second| {
        history
            .iter()
            .filter(|entry| entry.index == 3 && entry.contains(second))
            .fold(0, |mask, entry| mask | entry.mask)
    };
    assert_eq!(wet(&history, 111), u16::MAX);
    assert_eq!(wet(&history, 114), 0b011);
    assert_eq!(wet(&history, 116), 0b111);
    assert_eq!(wet(&history, 124), 0b110);
    assert_eq!(wet(&history, 130), 0);
    assert_eq!(history.len(), 4);

    // A delivery can extend an existing window backward even when the
    // windows that touch it were recorded in a different order.
    remember_wet_sites(&mut history, 3, 0b100, 110, 5);
    assert_eq!(wet(&history, 114), 0b111);
    assert_eq!(wet(&history, 124), 0b110);
}

#[test]
fn dousing_intervals_merge_repeated_input_and_expire_with_durable_embers() {
    let mut history = Vec::new();
    for second in 100..110 {
        remember_wet(&mut history, 3, second, 12);
    }
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].index, history[0].from, history[0].until),
        (3, 100, 121)
    );
    remember_wet(&mut history, 3, 125, 12);
    assert_eq!(history.len(), 2);
    let mut land = patch(5, -17, 137 + EMBER_MEMORY);
    land.wet_history = history;
    land.prune_seams();
    assert!(land.wet_history.is_empty());
}

#[test]
fn ignition_uses_the_tree_fuel_weather_instead_of_the_room_centre() {
    let start = START - START % 192;
    let survey = patch(-12, 14, start);
    let ctx = survey.context;
    let point = survey.sites.tree.unwrap();
    let base = living::fuel_moisture(rooms::pit_room(&ctx).biome);
    let permissible = |point, time| {
        living::fuel_weather(&ctx, point, time)
            .ignition_block(base, base)
            .is_none()
    };
    let site = survey.woods.front.sample(point[0].into(), point[1].into());
    for allowed in [true, false] {
        let phase = (0..192)
            .find(|phase| {
                let time = f64::from(start + phase);
                permissible(point, time) == allowed
                    && permissible([0.; 2], time) != allowed
                    && site.elevation
                        >= f64::from(living::water_field(&ctx, time).at(living::uv(point)))
            })
            .expect("fuel weather differs between tree and room centre");
        let mut land = patch(-12, 14, start + phase);
        let actual = land.sites.tree.unwrap();
        assert_eq!(permissible(actual, f64::from(land.second)), allowed);
        assert_ne!(permissible([0.; 2], f64::from(land.second)), allowed);
        assert_eq!(land.ignite(actual, EMBER_LIMIT), allowed);
    }
}

#[test]
fn relay_and_cold_arrival_share_weather_at_the_contact() {
    let base = START - START % 192;
    // Choose a real fuel cell whose contact is wet when the destination
    // centre is dry. A forged or delayed message cannot cross that rainband.
    let source = patch(-12, 14, base + 19);
    let target = patch(-11, 14, base + 19);
    let candidate = (0..GRID)
        .find_map(|lane| {
            let y = (lane as f32 + 0.5) * ROOM_SIZE / GRID as f32 - ROOM_SIZE * 0.5;
            let edge = |land: &Landscape, x| {
                Front::at(
                    land.context.seed,
                    living::world(&land.context, [x, y]),
                    f64::from(land.second),
                )
                .rain
            };
            let a = source.woods.front.sample(18., y.into());
            let b = target.woods.front.sample(-18., y.into());
            let wet = edge(&source, 20.);
            (wet > 0.60
                && a.fuel > 0.005
                && b.fuel > 0.005
                && b.elevation >= f64::from(target.field.at(living::uv([-18., y]))))
            .then_some((lane as u8, y, wet, edge(&target, -20.)))
        })
        .expect("rainband at a common fuel cell");
    let (lane, y, a, b) = candidate;
    assert_eq!(a, b);
    assert!(target.weather.rain < 0.36);
    let mut source = source;
    assert!(source.woods.kindle([18., y], 1.));
    source.hops = EMBER_LIMIT;
    source.woods.step(0.25, [9., 0.], 0., |_| -2.);
    assert!(source.windborne().is_none());
    let ember = Ember {
        x: -12,
        y: 14,
        lane,
        hops: 1,
        sent: base + 19,
    };
    for delay in [0, 30] {
        let mut target = patch(-11, 14, base + 19 + delay);
        target.apply_seams(Vec::new(), vec![ember]);
        assert!(target.woods.visible.is_empty());
    }
}

// Deterministic dry leading-edge event at an actual surveyed orchard. Find
// it from the shared front schedule, independently of room lifecycle.
fn upcoming_dry_strike() -> (u32, [f32; 2]) {
    let survey = patch(-88, -94, START);
    let tree = survey.sites.tree.unwrap();
    let c = survey.context;
    let point = living::world(&c, tree);
    let support = survey.fuel_sites.sample_at(tree).expect("orchard support");
    let moisture = survey.woods.moisture_since(tree, &[], 0.);
    let event = (START..START + 192 * 10)
        .find(|&s| {
            let f = Front::at(c.seed, point, f64::from(s));
            (19. ..=20.).contains(&f.peak_in())
                && support.dry_at(living::water_field(&c, f64::from(s)))
                && living::fuel_weather_at_altitude(&c, tree, f64::from(s), support.altitude)
                    .ignition_block(moisture, moisture)
                    .is_none()
                && grid::mix(c.seed ^ f.id, 14017, c.x, c.y) % 5 < 2
        })
        .expect("a dry scheduled strike");
    (event, tree)
}

#[test]
fn a_live_strike_during_a_short_stall_uses_the_same_water_and_fire_steps() {
    let (event, tree) = upcoming_dry_strike();
    let strike = u64::from(event) * 1000;
    let before = || {
        let mut land = patch(-88, -94, event - 1);
        land.history_due = false;
        land.advance_to(strike - 250);
        land
    };
    let mut steady = before();
    let mut stalled = before();
    for offset in [0, 250, 500, 750] {
        steady.advance_to(strike + offset);
    }
    stalled.advance_to(strike + 750);
    assert_eq!(stalled.strike, event);
    assert!(
        steady
            .woods
            .front
            .sample(tree[0].into(), tree[1].into())
            .heat
            > 0.45
    );
    assert_eq!(stalled.woods.front.heat, steady.woods.front.heat);
    assert_eq!(stalled.woods.front.fuel, steady.woods.front.fuel);
    assert_eq!(stalled.woods.front.char, steady.woods.front.char);
    assert_eq!(stalled.fruit, steady.fruit);
}

#[test]
fn a_missed_lightning_strike_leaves_local_char_without_phantom_harm_or_relays() {
    let (event, tree) = upcoming_dry_strike();
    let before = || {
        let mut land = patch(-88, -94, event - 1);
        land.history_due = false;
        land
    };
    let mut land = before();
    land.advance_to(u64::from(event) * 1000);
    assert_eq!(land.strike, event);
    assert!(land.woods.front.sample(tree[0].into(), tree[1].into()).heat > 0.45);
    let mut cold = patch(-88, -94, event + 10);
    cold.advance_to(cold.last_ms);
    let mut lagged = before();
    assert!(lagged.advance_to(u64::from(event + 10) * 1000).is_none());
    let restored = reopen(&before(), 11);
    for mut resumed in [cold, lagged, restored] {
        assert_eq!(resumed.strike, event);
        let scar = resumed.woods.site_scar(tree);
        assert!(scar.char > 0.1);
        assert_eq!(resumed.woods.release_at(tree), 0.);
        assert_eq!(resumed.harm(standing(tree)), 0);
        assert_eq!(resumed.hops, 0);
        assert!(resumed.seam_work().is_none());
        let scar = resumed.woods.visible.clone();
        let mut reopened = reopen(&resumed, 0);
        assert_eq!(reopened.strike, event);
        assert_eq!(reopened.woods.visible, scar);
        assert!(reopened.windborne().is_none());
        assert!(resumed.windborne().is_none());
    }
}

#[test]
fn a_missed_orchard_strike_respects_only_the_water_at_its_own_metre() {
    let (event, tree) = upcoming_dry_strike();
    let survey = patch(-88, -94, event - 1);
    let support = survey.fuel_sites.sample_at(tree).unwrap();
    let beside = (0..16)
        .filter(|&j| j != support.local)
        .find_map(|j| survey.fuel_sites.sample(support.index, j))
        .expect("orchard and adjoining support share a cell");
    for (point, quenched) in [(beside.point, false), (support.point, true)] {
        let mut before = patch(-88, -94, event - 1);
        before.history_due = false;
        before.douse(point, 0.35);
        assert_eq!(
            before
                .wet_history
                .iter()
                .any(|cut| cut.covers(support) && cut.contains(event)),
            quenched
        );
        let resumed = reopen(&before, 11);
        assert_eq!(resumed.strike, event);
        assert_eq!(resumed.woods.release_at(tree), 0.);
        assert_eq!(resumed.woods.site_scar(tree).char > 0.1, !quenched);
        assert_eq!(resumed.growth(3) < 1., !quenched);
        assert_eq!(resumed.woods.site_scar(beside.point), Scar::default());
    }
}

#[test]
fn a_missed_strike_respects_saved_wet_fuel_and_cannot_restore_doused_flames() {
    let (event, tree) = upcoming_dry_strike();
    let mut before = patch(-88, -94, event - 1);
    before.history_due = false;
    before.woods.douse(tree, 5.8);
    let dormant = reopen(&before, 11);
    assert_eq!(dormant.strike, event);
    assert!(dormant.woods.visible.is_empty());
    // The same event cannot be re-ignited by a subsequent reload.
    let mut active = patch(-88, -94, event - 1);
    active.history_due = false;
    // Douse on the actual strike tick before the next spread step.
    let strike_ms = u64::from(event) * 1000;
    active.advance_to(strike_ms - 250);
    active.advance_to(strike_ms);
    assert_eq!(active.strike, event);
    assert!(
        active
            .woods
            .front
            .sample(tree[0].into(), tree[1].into())
            .heat
            > 0.45
    );
    active.douse(tree, 5.8);
    assert_eq!(reopen(&active, 0).woods.visible, active.woods.visible);
    let restored = reopen(&active, 1);
    // A distant ember outside the bucket may cool over the elapsed
    // second. The dormant room must match the same elapsed in memory.
    active.woods.age_existing(1.);
    assert_eq!(restored.strike, event);
    assert_eq!(
        restored
            .woods
            .front
            .sample(tree[0].into(), tree[1].into())
            .heat,
        0.
    );
    assert_eq!(restored.woods.visible, active.woods.visible);
}

#[test]
fn vortex_harm_uses_the_world_point_and_shared_radius() {
    let surveyed = Front::at(rooms::DEFAULT_SEED, [0.; 2], f64::from(START));
    // Place the player relative to the actual moving core, wherever the
    // front happens to be in signed world space.
    for (distance, expected) in [
        (0., 5),
        (living::VORTEX_HARM_RADIUS - 0.1, 5),
        (living::VORTEX_HARM_RADIUS + 0.1, 0),
    ] {
        let world = [surveyed.vortex[0] + distance, surveyed.vortex[1]];
        let [rx, ry] = world.map(|v| (v / f64::from(ROOM_SIZE)).round() as i32);
        let local = [
            world[0] - f64::from(rx) * f64::from(ROOM_SIZE),
            world[1] - f64::from(ry) * f64::from(ROOM_SIZE),
        ]
        .map(|v| v as f32);
        let land = patch(rx, ry, START);
        assert_eq!(land.harm(standing(local)), expected);
    }
}

#[test]
fn frozen_support_is_shared_by_mobs_and_slam_clearance_and_updates_after_fracture() {
    use distributed_game::collide::Heightfield;
    // Use the same cold site as the pressure/fracture fixture, over a bed
    // where a ground-relative clearance check would mistake ice for a jump.
    let mut land = patch(-9, -16, START);
    let point = [4.5, 4.5];
    let ground = Colliders::new().with_terrain(
        Heightfield::new([4., 4.], 1., 2, 2, |_, _| -3.),
        LAYER_FLOOR,
    );
    let mut contact = None;
    let solid = land.mob_support(&ground, point, 1.5, &mut contact);
    assert_eq!(solid.travel, living::ICE);
    let mut player = MoveState {
        z: solid.z,
        travel: living::ICE,
        ..standing(point)
    };
    assert!(player.z - floor_at(&ground, point[0], point[1]) > SLAM_CLEARANCE);
    assert!(land.low_for_slam(&ground, player));
    player.travel = living::FOOT;
    player.z += SLAM_CLEARANCE + 0.1;
    assert!(!land.low_for_slam(&ground, player));

    let slot = living::ice_cell(point);
    land.open_plate(slot, START + CRACK_SECONDS);
    let broken = land.mob_support(&ground, point, 1.5, &mut contact);
    assert_eq!(broken.travel, living::SWIM);
    assert!(broken.z < solid.z - 0.7);
    player.z = solid.z;
    assert!(!land.low_for_slam(&ground, player));
    let restored = reopen(&land, 0);
    assert_eq!(restored.mob_support(&ground, point, 1.5, &mut None), broken);
    // The cached physical survey may remain, but the current cover and
    // fracture state are evaluated from the owner's clock on every support.
    land.advance_to(u64::from(START + CRACK_SECONDS) * 1000);
    assert_eq!(
        land.mob_support(&ground, point, 1.5, &mut contact).travel,
        living::ICE
    );
}

#[test]
fn a_pristine_tree_retains_recent_rain_without_running_a_dormant_room() {
    use distributed_game_world::ecology::woodland::FuelBlock;
    let survey = patch(-12, 14, START);
    let point = survey.sites.tree.unwrap();
    let c = survey.context;
    let support = survey
        .fuel_sites
        .sample_at(point)
        .expect("orchard fuel support");
    let base = survey
        .woods
        .front
        .sample(point[0].into(), point[1].into())
        .moisture;
    let weather =
        |second| living::fuel_weather_at_altitude(&c, point, f64::from(second), support.altitude);
    let soaked = (START..START + 192)
        .find(|&second| {
            let sample = weather(second);
            sample.rain < 0.015
                && sample.ignition_block(base, base) == Some(FuelBlock::WetFuel)
                && support.dry_at(living::water_field(&c, f64::from(second)))
        })
        .expect("dry air above a recently wetted tree");
    let dry = (soaked + 1..soaked + 100)
        .find(|&second| weather(second).ignition_block(base, base).is_none())
        .expect("fuel dries between fronts");
    let mut wet = patch(c.x, c.y, soaked);
    let room = RoomMovement::new(c);
    let [x, y] = point;
    let z = floor_at(room.ground(), x, y) + 1.4;
    let laser = |land: &mut Landscape| land.laser([x - 4., y, z], [x + 2., y, z], &room);
    laser(&mut wet);
    assert!(wet.woods.visible.is_empty());
    assert!(
        wet.woods.wet_cells().is_empty(),
        "a rejected ignition needs no stored weather"
    );
    let mut restored = reopen(&wet, dry - soaked);
    let mut untouched = patch(c.x, c.y, dry);
    for land in [&mut restored, &mut untouched] {
        laser(land);
        assert!(land.woods.release_at(point) > 0.);
    }
}

#[test]
fn an_old_ember_cannot_ignite_previously_soaked_fuel_after_it_drains() {
    use distributed_game_world::ecology::woodland::FuelBlock;
    let survey = patch(5, -17, START);
    let c = survey.context;
    let (sent, lane) = (START..START + 192)
        .find_map(|sent| {
            let time = f64::from(sent);
            let field = living::water_field(&c, time);
            (0..GRID as u8).find_map(|lane| {
                let support = west_landing(&survey, lane)?;
                let point = support.point;
                let base = survey.woods.moisture_since(point, &[], 0.);
                let at = |time| living::fuel_weather_at_altitude(&c, point, time, support.altitude);
                let fuel = at(time);
                let crossing = living::fuel_weather(&c, west_edge(lane), time);
                (crossing.rain <= 0.36
                    && fuel.rain < 0.015
                    && fuel.ignition_block(base, base) == Some(FuelBlock::WetFuel)
                    && at(time + 65.).ignition_block(base, base).is_none()
                    && support.dry_at(field))
                .then_some((sent, lane))
            })
        })
        .expect("a wet seam fuel bed under dry air");
    let event = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent,
    };
    for gap in [0, 65] {
        let mut land = patch(c.x, c.y, sent + gap);
        land.apply_seams(Vec::new(), vec![event]);
        assert!(land.woods.visible.is_empty());
        assert!(land.woods.wet_cells().is_empty());
        assert_eq!(land.seen_embers, vec![event]);
    }
}

#[test]
fn active_fuel_weather_remains_bounded_at_thirty_hertz() {
    use std::time::Instant;
    for (x, y, cold) in [(-88, -94, false), (-9, -16, true)] {
        let survey = patch(x, y, START);
        let c = survey.context;
        let (start, point) = (START..START + 1536)
            .step_by(12)
            .find_map(|second| {
                let time = f64::from(second);
                let field = living::water_field(&c, time);
                survey.fuel_sites.sites.iter().find_map(|fuel| {
                    let (point, altitude) = (fuel.point, fuel.altitude);
                    let site = survey.woods.front.sample(point[0].into(), point[1].into());
                    let chill = living::cold_at_altitude(c.seed, altitude, time);
                    if (cold && chill < 0.65)
                        || (!cold && chill > 0.05)
                        || site.elevation < f64::from(field.at(living::uv(point)))
                    {
                        return None;
                    }
                    let weather = living::fuel_weather_at_altitude(&c, point, time, altitude);
                    survey
                        .woods
                        .can_kindle(point, weather, site.moisture)
                        .then_some((second, point))
                })
            })
            .expect("real exposed fuel in each climate");
        let mut idle = patch(x, y, start);
        let mut active = patch(x, y, start);
        for land in [&mut idle, &mut active] {
            land.history_due = false;
        }
        assert!(active.ignite(point, EMBER_LIMIT));
        let mut timings = [Vec::with_capacity(300), Vec::with_capacity(300)];
        for i in 1..=300 {
            let ms = u64::from(start) * 1000 + i * 1000 / 30;
            for (land, elapsed) in [&mut idle, &mut active].into_iter().zip(&mut timings) {
                let begin = Instant::now();
                land.advance_to(ms);
                elapsed.push(begin.elapsed());
            }
        }
        assert!(active.woods.front.stats.fuel_consumed > 0. || !active.woods.visible.is_empty());
        for (label, elapsed) in ["unignited", "active"].into_iter().zip(timings.iter_mut()) {
            elapsed.sort_unstable();
            eprintln!("pit.{x}.{y} {label} 300 native landscape advances: p50 {:.3}ms p95 {:.3}ms p99 {:.3}ms", elapsed[150].as_secs_f64() * 1000., elapsed[285].as_secs_f64() * 1000., elapsed[297].as_secs_f64() * 1000.);
        }
    }
}

fn harvest_ember() -> (Ember, [f32; 2]) {
    let land = patch(5, -17, START);
    let (lane, fuel) = (0..GRID as u8)
        .find_map(|lane| dry_west_landing(&land, lane, START).map(|fuel| (lane, fuel)))
        .expect("a dry supported ember landing");
    (
        Ember {
            x: 4,
            y: -17,
            lane,
            hops: 1,
            sent: START,
        },
        fuel.point,
    )
}

fn ember_harvest_room(second: u32, point: [f32; 2], plot: usize) -> Landscape {
    let mut land = patch(5, -17, second);
    land.history_due = false;
    land.sites.tree = (plot == 3).then_some(point);
    land.sites.garden = (plot < 3).then_some(living::GardenSite {
        center: point,
        east_west: false,
        seed: land.context.seed,
    });
    land
}

fn reopen_ember_harvest(land: &Landscape, gap: u32, point: [f32; 2], plot: usize) -> Landscape {
    let body = serde_json::to_vec(&land.snapshot()).unwrap();
    let mut resumed = ember_harvest_room(land.second + gap, point, plot);
    resumed.restore(serde_json::from_slice(&body).unwrap());
    resumed
}

#[test]
fn accepted_delayed_boundary_embers_reset_only_the_affected_harvest() {
    let (event, point) = harvest_ember();
    // Place each crop fixture at the exact surveyed landing in turn. The
    // garden also has another plot on the same coarse cell's dry bank.
    for plot in [1, 3] {
        let span = if plot == 3 {
            living::FRUIT_TIME
        } else {
            living::REGROW[plot]
        };
        let room = |second| ember_harvest_room(second, point, plot);
        let mut live = room(START);
        if let Some(garden) = live.sites.garden {
            let adjacent = living::uv(garden.plot(0));
            let landing = living::uv(point);
            assert_eq!(Scar::index(adjacent), Scar::index(landing));
            assert_ne!(Scar::site(adjacent), Scar::site(landing));
        }
        assert!(!live.woods.site_scar(point).harvest_blocked());
        live.apply_seams(Vec::new(), vec![event]);
        assert!(live.woods.site_scar(point).heat > 0.45);
        live.advance_to(u64::from(START + 1) * 1000);
        assert!(live.growth(plot) < 1.);

        let mut quenched = room(START + 2);
        quenched.douse(point, 5.8);
        let mut delayed = reopen_ember_harvest(&quenched, EMBER_FLIGHT + 1, point, plot);
        assert_eq!(delayed.growth(plot), 1.);
        delayed.apply_seams(Vec::new(), vec![event]);
        let cooled = delayed.woods.site_scar(point);
        assert!(cooled.char > 0. && !cooled.harvest_blocked());
        assert_eq!(cooled.heat, 0.);
        assert!(delayed.growth(plot) < 1.);
        assert_eq!(delayed.fruit, if plot == 3 { START + span } else { 0 });
        for (i, &deadline) in delayed.harvest.iter().enumerate() {
            assert_eq!(deadline, if i == plot { START + span } else { 0 });
        }
        assert_eq!(
            delayed.action(standing(point), &mut 64),
            Some("Still growing")
        );

        let deadlines = (delayed.harvest, delayed.fruit);
        delayed.apply_seams(Vec::new(), vec![event]);
        assert_eq!((delayed.harvest, delayed.fruit), deadlines);

        // Preserve a later crop cycle and its sowing state on old mail.
        let mut newer = reopen_ember_harvest(&quenched, EMBER_FLIGHT + 1, point, plot);
        assert!(newer.action(standing(point), &mut 64).is_some());
        if plot < 3 {
            assert_eq!(newer.sow(standing(point), plot, 14), "Seed planted");
        }
        let before = (newer.harvest, newer.fruit, newer.plantings);
        newer.apply_seams(Vec::new(), vec![event]);
        assert_eq!((newer.harvest, newer.fruit, newer.plantings), before);

        // A dousing interval already in force protects the mature crop.
        let mut protected = room(START - 1);
        protected.douse(point, 5.8);
        let mut protected = reopen_ember_harvest(&protected, EMBER_FLIGHT + 4, point, plot);
        protected.apply_seams(Vec::new(), vec![event]);
        assert_eq!((protected.harvest, protected.fruit), ([0; 3], 0));
    }
}

#[test]
fn a_delayed_ember_closes_only_the_older_sowing_window() {
    let (event, point) = harvest_ember();
    let plot = 1;
    let mut land = ember_harvest_room(START - 1, point, plot);
    assert!(land.action(standing(point), &mut 64).is_some());
    let mut quenched = reopen_ember_harvest(&land, 3, point, plot);
    quenched.douse(point, 5.8);
    let mut delayed = reopen_ember_harvest(&quenched, EMBER_FLIGHT - 1, point, plot);
    assert!(delayed.plantings[plot].until > delayed.second);
    delayed.apply_seams(Vec::new(), vec![event]);
    assert_eq!(delayed.plantings[plot].until, 0);
    assert_eq!(delayed.harvest[plot], START + living::REGROW[plot]);

    let mut newer = reopen_ember_harvest(&quenched, EMBER_FLIGHT - 1, point, plot);
    newer.harvest[plot] = 0;
    assert!(newer.action(standing(point), &mut 64).is_some());
    let before = newer.plantings[plot];
    newer.apply_seams(Vec::new(), vec![event]);
    assert_eq!(newer.plantings[plot], before);
}

fn fire_host(
    room: (i32, i32),
    clock: &distributed_game::ManualClock,
) -> distributed_game::ZoneHost<MobPit> {
    use distributed_game::{HostConfig, ZoneHost};
    use std::sync::Arc;

    let zone = room_zone(room);
    ZoneHost::new(
        &zone,
        HostConfig::default(),
        Arc::new(clock.clone()),
        RoomConfig::for_zone(&zone, rooms::DEFAULT_SEED).unwrap(),
    )
}

fn observe_fire(
    host: &mut distributed_game::ZoneHost<MobPit>,
    name: &str,
) -> distributed_game::ClientId {
    use distributed_game::{Role, TicketClaims};
    let claims = TicketClaims::new(name, host.zone_id(), u64::MAX, name, Role::Observer);
    host.join(&claims, 0, "").unwrap().client
}

fn read_fire_view(
    host: &mut distributed_game::ZoneHost<MobPit>,
    clients: &mut [(
        distributed_game::ClientId,
        distributed_game::protocol::ClientMirror,
    )],
) -> usize {
    use distributed_game::{protocol::ServerMessage, Outbound};
    let mut bytes = 0;
    for outbound in host.drain_outbound() {
        if let Outbound::Frame { client, frame } = outbound {
            if let Some((_, mirror)) = clients.iter_mut().find(|(id, _)| *id == client) {
                if matches!(mirror.apply(&frame).unwrap(), ServerMessage::Delta(_)) {
                    bytes += frame.len();
                }
            }
        }
    }
    bytes
}

fn published_patch(
    mirror: &distributed_game::protocol::ClientMirror,
    point: [f32; 2],
) -> Option<distributed_game_world::ecology::woodland::FirePatch> {
    use distributed_game::schema::FieldValue;
    use distributed_game_world::ecology::woodland::FirePatch;

    let id = FIRE_PATCH_ENTITY_BASE + Scar::index(living::uv(point)) as u32;
    let [FieldValue::Str(data)] = mirror.entities.get(&id)?.fields.as_slice() else {
        return None;
    };
    FirePatch::decode(data)
}

#[test]
fn native_room_contact_and_douse_share_only_the_facing_ground() {
    use distributed_game::{protocol::ClientMirror, ManualClock, ZoneEnvelope};

    let clock = ManualClock::new().with_unix_origin_ms(u64::from(START + 50) * 1000);
    let mut source = fire_host((2, -7), &clock);
    let mut target = fire_host((3, -7), &clock);
    let mut protected = fire_host((3, -7), &clock);
    let a = observe_fire(&mut source, "west");
    let b = observe_fire(&mut target, "east");
    observe_fire(&mut protected, "wet");
    let mut a_view = [(a, ClientMirror::new())];
    let mut b_view = [(b, ClientMirror::new())];
    read_fire_view(&mut source, &mut a_view);
    read_fire_view(&mut target, &mut b_view);
    source.zone_mut().landscape.history_due = false;
    target.zone_mut().landscape.history_due = false;
    protected.zone_mut().landscape.history_due = false;

    // Choose supported faces of the actual signed-room survey. The source
    // starts at the bank itself with no airborne budget or durable fact.
    let mut reached = Vec::new();
    for lane in 0..ROOM_SIZE as u8 {
        let y = f32::from(lane) - ROOM_SIZE * 0.5 + 0.5;
        let p = [19.5, y];
        let q = [-19.5, y];
        let dest = &target.zone().landscape;
        if !dest
            .fuel_sites
            .sample_at(q)
            .is_some_and(|site| site.dry_at(dest.field))
        {
            continue;
        }
        let start = &mut source.zone_mut().landscape;
        if start.ignite(p, 0) {
            reached.push((p, q));
        }
    }
    assert!(!reached.is_empty(), "two faces share open, dry fuel");
    for &(_, point) in &reached {
        protected.zone_mut().landscape.douse(point, DOUSE_RADIUS);
    }

    let mut previous: Option<ZoneEnvelope> = None;
    let mut crossed = None;
    let mut wire_total = 0;
    let mut contact_peak = 0;
    for survey in 0..32 {
        clock.advance(Duration::from_millis(SURVEY_MS));
        source.advance();
        target.advance();
        protected.advance();
        wire_total += read_fire_view(&mut target, &mut b_view);
        read_fire_view(&mut source, &mut a_view);
        protected.drain_outbound();
        for envelope in source.take_zone_messages() {
            if envelope.to != target.zone_id() {
                continue;
            }
            let message = PitMessage::decode_event(envelope.type_id, &envelope.payload)
                .unwrap()
                .unwrap();
            assert!(matches!(message, PitMessage::FireContact(_)));
            assert!(envelope.payload.len() < 1024, "one bounded contact face");
            contact_peak = contact_peak.max(envelope.payload.len());
            if survey % 4 == 1 {
                previous = Some(envelope);
                continue;
            }
            target.deliver_zone(envelope.clone()).unwrap();
            protected.deliver_zone(envelope).unwrap();
            if let Some(mut old) = previous.take() {
                old.id.push_str("/late");
                target.deliver_zone(old.clone()).unwrap();
                protected.deliver_zone(old).unwrap();
            }
        }
        target.take_zone_messages();
        protected.take_zone_messages();
        let dry = &target.zone().landscape;
        let wet = &protected.zone().landscape;
        assert!(reached.iter().all(|&(_, q)| wet.woods.release_at(q) == 0.));
        crossed = reached.iter().copied().find(|&(_, q)| {
            dry.woods.release_at(q) > 0.42
                && published_patch(&b_view[0].1, q)
                    .is_some_and(|patch| patch.sites.iter().any(|site| site.release > 0.42))
        });
        if crossed.is_some() {
            break;
        }
    }
    let (p, q) = crossed.expect("dry neighbouring room pays for its own advancing flame");
    assert!(wire_total > 0);
    assert_eq!(target.zone().landscape.hops, 0);

    // A late observer receives a current create, without ignition replay.
    let late = observe_fire(&mut target, "late");
    let mut late_view = [(late, ClientMirror::new())];
    target.patch_now();
    let late_bytes = read_fire_view(&mut target, &mut late_view);
    let first = published_patch(&b_view[0].1, q).expect("original observer state");
    let newest = published_patch(&late_view[0].1, q).expect("late baseline includes active fuel");
    assert!(newest.tick >= first.tick);
    assert_eq!(newest.generation, first.generation);
    assert!(late_bytes > 0 && late_bytes < 4096);
    eprintln!(
        "native contact peak {contact_peak} B, east observer deltas {wire_total} B before crossing, late baseline {late_bytes} B"
    );

    // Water originates in the western authority and also lands across
    // the edge. The western room need not still be alight on this lane.
    let dousing = reached
        .iter()
        .map(|&(point, _)| point)
        .find(|&point| {
            (p[1] - point[1]).abs() < 4.
                && source
                    .zone()
                    .landscape
                    .woods
                    .can_douse(living::uv(point), living::DOUSE_REACH / ROOM_SIZE)
        })
        .expect("active fire within reach west of the seam");
    // The exact prompt agrees with the source observer's decoded fire.
    use distributed_game::schema::FieldValue;
    use distributed_game_world::ecology::woodland::FireView;
    let mirror = &a_view[0].1;
    let schema = MobPit::schema();
    let pit = &mirror.entities[&PIT_ENTITY.get()];
    let mut fields = schema.get(pit.kind).unwrap().fields.iter();
    let place = fields.position(|f| f.name == "fireline").unwrap();
    let FieldValue::Str(stamp) = &pit.fields[place] else {
        panic!("fire membership stamp");
    };
    let rows: Vec<_> = mirror
        .entities
        .values()
        .filter(|e| e.kind == 5)
        .filter_map(|e| match e.fields.first() {
            Some(FieldValue::Str(row)) => Some(row.clone()),
            _ => None,
        })
        .collect();
    let mut published = FireView::default();
    assert!(published.observe(stamp, &rows));
    assert!(published.can_douse(living::uv(dousing), living::DOUSE_REACH / ROOM_SIZE));

    // Light two supported sites on the eastern side of the disk's rim,
    // belonging to the same coarse cell. The boundary message must cut
    // the wetted flame and leave the dry side burning.
    let delivered = [dousing[0] - ROOM_SIZE, dousing[1]];
    let landing = &mut target.zone_mut().landscape;
    let distance = |p: [f32; 2]| (p[0] - delivered[0]).hypot(p[1] - delivered[1]);
    let (cut, spared) = (0..100)
        .find_map(|cell| {
            let dry = |site: living::FuelSample| {
                site.dry_at(landing.field)
                    && landing.woods.can_kindle(
                        site.point,
                        living::fuel_weather_at_altitude(
                            &landing.context,
                            site.point,
                            landing.last_ms as f64 * 0.001,
                            site.altitude,
                        ),
                        landing.woods.moisture_since(site.point, &[], 0.),
                    )
            };
            let candidates: Vec<_> = (0..16)
                .filter_map(|j| landing.fuel_sites.sample(cell, j))
                .filter(|site| dry(*site))
                .collect();
            let inside = candidates
                .iter()
                .find(|site| distance(site.point) < DOUSE_RADIUS)?;
            let outside = candidates
                .iter()
                .find(|site| distance(site.point) > DOUSE_RADIUS)?;
            Some((inside.point, outside.point))
        })
        .expect("supported fuels on both sides of the disk in one patch");
    assert!(landing.ignite(cut, 0));
    assert!(landing.ignite(spared, 0));
    assert!(landing.woods.release_at(cut) > 0. && landing.woods.release_at(spared) > 0.);
    let mut hp = PLAYER_HP;
    assert_eq!(
        source
            .zone_mut()
            .landscape
            .action(standing(dousing), &mut hp),
        Some("Fire doused · wet ground")
    );
    clock.advance(Duration::from_millis(40));
    source.advance();
    for envelope in source.take_zone_messages() {
        if envelope.to == target.zone_id() {
            target.deliver_zone(envelope).unwrap();
        }
    }
    assert_eq!(target.zone().landscape.woods.release_at(q), 0.);
    assert_eq!(target.zone().landscape.woods.release_at(cut), 0.);
    assert!(target.zone().landscape.woods.release_at(spared) > 0.);
    assert!(target.take_zone_messages().into_iter().all(|e| {
        !matches!(
            PitMessage::decode_event(e.type_id, &e.payload).unwrap(),
            Some(PitMessage::FireDouse { .. })
        )
    }));
}

#[test]
fn a_quarter_second_checkpoint_keeps_live_release_and_manual_wetness() {
    let mut live = patch(-88, -94, START);
    live.history_due = false;
    let point = (0..100)
        .flat_map(|cell| (0..16).map(move |site| (cell, site)))
        .find_map(|(cell, site)| {
            let p = live.fuel_sites.sample(cell, site)?.point;
            live.ignite(p, 0).then_some(p)
        })
        .expect("dry exposed fuel");
    // Land in a non-integral second so a coarse save clock is detectably wrong.
    live.advance_to(live.last_ms + 250);
    let release = live.woods.release_at(point);
    assert!(release > 0.);
    let wet_point = [if point[0] > 0. { -15. } else { 15. }, point[1]];
    live.douse(wet_point, DOUSE_RADIUS);
    let saved_ms = live.last_ms;
    let body = serde_json::to_vec(&live.snapshot()).unwrap();
    let saved: Saved = serde_json::from_slice(&body).unwrap();
    assert_eq!(saved.fire_ms, Some(saved_ms));
    assert!(!saved.fire_checkpoint.is_empty());

    let mut fresh = patch(-88, -94, START);
    fresh.advance_to(saved_ms);
    fresh.restore(saved);
    assert_eq!(fresh.woods.release_at(point), release);
    assert_eq!(fresh.woods.front.fuel, live.woods.front.fuel);
    assert_eq!(fresh.woods.front.moisture, live.woods.front.moisture);
    assert_eq!(fresh.wet_history.len(), live.wet_history.len());

    let mut fire = distributed_game_world::ecology::woodland::FireView::default();
    for offset in [0, 2250, 2500] {
        live.advance_to(saved_ms + offset);
        let rows: Vec<_> = live
            .woods
            .fire_patches()
            .iter()
            .map(|row| row.data.clone())
            .collect();
        assert!(fire.observe(live.woods.fireline(), &rows));
        assert!(fire.tick <= (saved_ms + offset) / SURVEY_MS);
    }

    let mut sleeping = patch(-88, -94, START + 38);
    sleeping.restore(serde_json::from_slice(&body).unwrap());
    assert_eq!(sleeping.woods.release_at(point), 0.);
    assert!(sleeping.windborne().is_none());
}

#[test]
fn a_laser_on_paving_or_bare_ground_cannot_ignite_other_fuel_in_its_cell() {
    use rooms::roads::{settlement_recipes, RoadNetwork};

    let mut land = patch(-12, 18, START + 50);
    let layout = rooms::pit_room(&land.context);
    let movement = RoomMovement::new(land.context);
    let terrain = movement.terrain();
    let recipes = settlement_recipes(&land.context, &layout, &terrain);
    let roads = RoadNetwork::for_room(&layout, &terrain, &recipes, &land.sites);
    let laser = |land: &mut Landscape, point @ [x, y]: [f32; 2]| {
        let z = movement
            .ground()
            .ground_at(point, GROUND_MASK)
            .unwrap()
            .height;
        land.laser([x, y, z + 2.], [x, y, z], &movement);
    };
    for (point, paved) in [([-0.5, -17.5], true), ([-9.5, -15.5], false)] {
        let on_road = [-0.25, 0.25].into_iter().any(|dx| {
            [-0.25, 0.25]
                .into_iter()
                .any(|dy| roads.covers([point[0] + dx, point[1] + dy]))
        });
        assert_eq!(on_road, paved);
        assert!(land.fuel_sites.sample_at(point).is_none());
        let fuel = land.fuel_sites.at(point).point;
        assert_eq!(
            Scar::index(living::uv(fuel)),
            Scar::index(living::uv(point))
        );
        assert!(land.fuel_sites.sample_at(fuel).unwrap().dry_at(land.field));
        laser(&mut land, point);
        assert_eq!(land.woods.release_at(point), 0.);
        assert_eq!(land.woods.release_at(fuel), 0.);
        laser(&mut land, fuel);
        assert!(land.woods.release_at(fuel) > 0.42);
    }
}

#[test]
fn orchard_and_plot_response_follows_their_own_fuel_support() {
    let mut land = patch(-12, 18, START + 50);
    land.history_due = false;
    let tree = land.sites.tree.unwrap();
    let plot = land.sites.garden.unwrap().plot(0);
    let actor = standing(plot);
    let mut hp = 64;
    assert_eq!(
        land.action(actor, &mut hp),
        Some("Harvest gathered · health restored")
    );
    for (plant, neighbour) in [(tree, [-11.5, -11.5]), (plot, [4.5, 4.5])] {
        assert_eq!(
            Scar::index(living::uv(plant)),
            Scar::index(living::uv(neighbour))
        );
        assert!(land.ignite(neighbour, 0));
        assert!(Scar::at(&land.woods.visible, living::uv(plant)).harvest_blocked());
        assert!(!land.woods.site_scar(plant).harvest_blocked());
    }
    land.advance_to(land.last_ms + SURVEY_MS);
    assert_eq!(land.fruit, 0);
    assert_eq!(land.sow(actor, 0, 4), "Seed planted");

    assert!(land.ignite(tree, 0));
    assert!(land.ignite(plot, 0));
    for plant in [tree, plot] {
        assert!(land.woods.site_scar(plant).harvest_blocked());
    }
    assert_eq!(land.sow(actor, 0, 4), "Plot recovering from fire");
    land.advance_to(land.last_ms + SURVEY_MS);
    assert!(land.fruit > land.second);
}
