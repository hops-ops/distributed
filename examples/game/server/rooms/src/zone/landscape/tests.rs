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
        &pit_room(&context),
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

fn reopen(land: &Landscape, gap: u32) -> Landscape {
    let body = serde_json::to_vec(&land.snapshot()).unwrap();
    let mut restored = patch(land.context.x, land.context.y, land.second + gap);
    restored.restore(serde_json::from_slice(&body).unwrap());
    restored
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
fn steel_cannot_skip_phase_boundaries_and_only_launches_once() {
    let mut land = patch(4, -17, START);
    let at = standing([4.5, 4.5]);
    assert!(land.sites.workshop([4.5, 4.5]));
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
        assert!(!land.exposed(actor, true));
        assert!(!land.tread(actor, rush));
    }
}

#[test]
fn a_dry_strike_burns_an_orchard_before_the_showers_arrive() {
    let mut land = patch(-16, 16, START);
    let p = land.sites.tree.unwrap();
    let mut found = false;
    let mut peak_rain = 0.0_f32;
    let mut after = 0;
    for _ in 0..(192 * 4 * 10) {
        land.advance_to(land.last_ms + 250);
        if !found && land.strike > 0 {
            found = true;
            assert!(land.woods.front.sample(p[0].into(), p[1].into()).heat > 0.45);
            assert_eq!(land.crops().to_le_bytes()[3], 0);
            let saved = reopen(&land, 0);
            assert_eq!(saved.strike, land.strike);
            assert_eq!(saved.woods.visible, land.woods.visible);
        }
        if found {
            peak_rain = peak_rain.max(land.weather.rain);
            after += 1;
            if after >= 4 * 72 {
                break;
            }
        }
    }
    assert!(found && peak_rain > 0.1, "strike={found} rain={peak_rain}");
    assert_eq!(land.woods.front.stats.burning, 0);
    let future = reopen(&land, 600);
    assert!(future.woods.visible.is_empty());
    assert_eq!(future.crops().to_le_bytes()[3], 255);
}

#[test]
fn laser_respects_the_resolved_segment_and_quenching_persists_across_sleep() {
    let mut land = patch(-16, 16, START);
    land.weather.rain = 0.;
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
    land.weather.rain = 0.;
    assert!(!land.ignite([x, y], EMBER_LIMIT));
    assert_eq!(land.woods.front.sample(x.into(), y.into()).heat, 0.);
    assert_eq!(hp, 70);
    let mut dried = reopen(&land, 90);
    dried.weather.rain = 0.;
    assert!(dried.ignite([x, y], EMBER_LIMIT));
}

#[test]
fn embers_move_one_lane_downwind_with_bounded_relays() {
    let mut source = patch(4, -17, START);
    let mut target = patch(5, -17, START);
    source.weather.rain = 0.;
    target.weather.rain = 0.;
    source.weather.wind = [9., 0.];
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
    last.weather.rain = 0.;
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
    let notices = west.fracture_notices(before);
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

#[test]
fn delivered_ember_remembers_its_identity_after_sleep_and_dousing() {
    let mut target = patch(5, -17, START);
    target.weather.rain = 0.;
    let lane = (0..GRID)
        .find(|lane| {
            let y = (*lane as f32 + 0.5) * ROOM_SIZE / GRID as f32 - movement::HALF;
            let cell = target.woods.front.sample(-18., y.into());
            cell.fuel > 0. && cell.elevation > f64::from(target.field.at(living::uv([-18., y])))
        })
        .unwrap() as u8;
    let e = Ember {
        x: 4,
        y: -17,
        lane,
        hops: 1,
        sent: START,
    };
    target.apply_seams(Vec::new(), vec![e]);
    assert!(!target.woods.visible.is_empty());
    let y = (f32::from(lane) + 0.5) * ROOM_SIZE / GRID as f32 - movement::HALF;
    target.woods.douse([-18., y], 5.);
    let mut restored = reopen(&target, 1);
    let before = restored.woods.visible.clone();
    restored.weather.rain = 0.;
    restored.apply_seams(Vec::new(), vec![e]);
    assert_eq!(restored.woods.visible, before);
    assert_eq!(restored.seen_embers, vec![e]);
}

#[test]
fn a_cold_ember_reconstructs_a_bounded_scar_without_late_relay() {
    let arrival = START + 30;
    let mut target = patch(5, -17, arrival);
    let (sent, lane) = (START..=START + 10)
        .find_map(|sent| {
            let t = f64::from(sent);
            let c = target.context;
            let weather = Front::at(c.seed, living::world(&c, [0.; 2]), t);
            if weather.rain > 0.6 {
                return None;
            }
            let field = living::water_field(&c, t);
            (0..GRID)
                .find(|lane| {
                    let y = (*lane as f32 + 0.5) * ROOM_SIZE / GRID as f32 - movement::HALF;
                    let site = target.woods.front.sample(-18., y.into());
                    site.fuel > 0.005
                        && site.elevation >= f64::from(field.at(living::uv([-18., y])))
                })
                .map(|lane| (sent, lane as u8))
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
    let y = (f32::from(lane) + 0.5) * ROOM_SIZE / GRID as f32 - movement::HALF;
    let site = target.woods.front.sample(-18., y.into());
    assert!(site.char > 0.1);
    assert_eq!(site.heat, 0.);
    assert_eq!(target.hops, 0);
    assert!(target.seam_work().is_none());
    let previous = target.woods.visible.clone();
    target.apply_seams(Vec::new(), vec![e]);
    assert_eq!(target.woods.visible, previous);
    let mut healed = patch(5, -17, sent + EMBER_MEMORY);
    healed.apply_seams(Vec::new(), vec![e]);
    assert!(healed.woods.visible.is_empty());
}
