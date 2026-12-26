//! Replays the generated-room starts from renderer/ports/fire-behavior.md.
//! Each attempt starts a fresh room with no players, relays or extra lightning.

use distributed_game_world::ecology::{
    woodland::{FirePatch, FuelBlock, FuelWeather, Scar, Woodland, CELLS},
    Front, WaterField,
};
use game_sim::{
    grid,
    mobpit::{
        living, pit_room, PitRoomContext, PitRoomLayout, RoomMovement, DEFAULT_SEED, ROOM_SIZE,
    },
};
use std::time::Instant;

const START: u64 = 1_798_011_322;
const STEPS: u64 = 256;
const STARTS: u64 = 8;
const SITES: usize = 16;
const QUARTER: f32 = 0.25;
const START_INTERVAL: u64 = 24;
const CASES: [(i32, i32, usize, usize); 3] = [(2, -7, 66, 6), (2, -10, 65, 7), (-88, -94, 66, 7)];

// Attempts overlap in time and both controls use the same pure weather.
// Cache the quarter-second samples for this room across the two controls.
struct QuarterWeather {
    year: f32,
    wind: [f32; 2],
    field: WaterField,
    bed: [FuelWeather; CELLS],
}

fn sample_weather(ctx: PitRoomContext, survey: &living::FuelSurvey) -> Vec<QuarterWeather> {
    let centre = living::world(&ctx, [0.; 2]);
    (0..=4 * START_INTERVAL * (STARTS - 1) + STEPS)
        .map(|step| {
            let now = (START * 4 + step) as f64 * f64::from(QUARTER);
            QuarterWeather {
                year: living::year(ctx.seed, now),
                wind: Front::at(ctx.seed, centre, now).wind,
                field: living::water_field(&ctx, now),
                bed: std::array::from_fn(|i| {
                    let site = survey.sites[i];
                    living::fuel_weather_at_altitude(&ctx, site.point, now, site.altitude)
                }),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Rejection {
    NoSupport,
    Flooded,
    Weather(FuelBlock),
    Ignition,
}

#[derive(Clone, Copy, Default)]
struct Observations {
    peak_active: usize,
    peak_embers: usize,
    sites_reached: usize,
    sites_depleted: usize,
    cells_depleted: usize,
    trace_return: bool,
    depleted_site_return: bool,
    burned_mass: f64,
}

#[derive(Debug, Default)]
struct Totals {
    accepted: usize,
    no_support: usize,
    flooded: usize,
    rain: usize,
    snow: usize,
    wet: usize,
    ignition: usize,
    peak_active: usize,
    peak_embers: usize,
    spread: usize,
    reached: usize,
    sites_depleted: usize,
    cells_depleted: usize,
    trace_return_runs: usize,
    depleted_site_return_runs: usize,
    burned_mass: f64,
}

impl Totals {
    fn record(&mut self, result: Result<Observations, Rejection>) {
        let fire = match result {
            Ok(fire) => fire,
            Err(reason) => {
                match reason {
                    Rejection::NoSupport => self.no_support += 1,
                    Rejection::Flooded => self.flooded += 1,
                    Rejection::Weather(FuelBlock::Rain) => self.rain += 1,
                    Rejection::Weather(FuelBlock::SnowCover) => self.snow += 1,
                    Rejection::Weather(FuelBlock::WetFuel) => self.wet += 1,
                    Rejection::Ignition => self.ignition += 1,
                }
                return;
            }
        };
        self.accepted += 1;
        self.peak_active = self.peak_active.max(fire.peak_active);
        self.peak_embers = self.peak_embers.max(fire.peak_embers);
        self.spread += usize::from(fire.sites_reached > 1);
        self.reached += fire.sites_reached;
        self.sites_depleted += fire.sites_depleted;
        self.cells_depleted += fire.cells_depleted;
        self.trace_return_runs += usize::from(fire.trace_return);
        self.depleted_site_return_runs += usize::from(fire.depleted_site_return);
        self.burned_mass += fire.burned_mass;
    }

    fn attempts(&self) -> usize {
        self.accepted
            + self.no_support
            + self.flooded
            + self.rain
            + self.snow
            + self.wet
            + self.ignition
    }
}

fn run(
    ctx: PitRoomContext,
    layout: &PitRoomLayout,
    survey: &living::FuelSurvey,
    cell: usize,
    offset: u64,
    weather: &[QuarterWeather],
    embers: bool,
) -> Result<Observations, Rejection> {
    let anchor = survey.sites[cell].point;
    let initial_frame = &weather[offset as usize * 4];
    let initial_year = initial_frame.year;
    let start = START + offset;
    let Some(support) = survey.sample_at(anchor) else {
        return Err(Rejection::NoSupport);
    };
    if support.index != cell
        || survey.fuel_composition(cell, initial_year)[support.local].total() <= 0.005
    {
        return Err(Rejection::NoSupport);
    }
    if !support.dry_at(initial_frame.field) {
        return Err(Rejection::Flooded);
    }
    let seed = grid::mix(ctx.seed, 14006, ctx.x, ctx.y);
    let mut woods = Woodland::new(seed, ROOM_SIZE, |point| {
        survey.at(point).cell(&ctx, point, layout.biome)
    });
    let mut season = living::FuelSeason::at(initial_year);
    survey.apply(&mut woods, ctx, season);
    if !embers {
        woods.front.config.ember_capacity = 0;
        woods.front.config.ember_rate = 0.;
    }
    woods.set_tick(start * 4);
    let initial = woods.front.fuel.clone();
    let wx = living::fuel_weather_at_altitude(&ctx, anchor, start as f64, support.altitude);
    let base = woods.front.moisture[cell];
    if let Some(reason) = wx.ignition_block(base, base) {
        return Err(Rejection::Weather(reason));
    }
    if !woods.kindle_weather(anchor, 1., wx) {
        return Err(Rejection::Ignition);
    }

    let mut fire = Observations::default();
    let mut cells_spent = [false; CELLS];
    let mut cells_cold = [false; CELLS];
    let mut sites_reached = [0u16; CELLS];
    let mut sites_spent = [0u16; CELLS];
    let mut sites_cold = [0u16; CELLS];
    for step in 0..=STEPS {
        if step > 0 {
            let frame = &weather[(offset * 4 + step) as usize];
            woods.set_tick(start * 4 + step);
            let next = living::FuelSeason::at(frame.year);
            if next != season {
                season = next;
                survey.apply(&mut woods, ctx, season);
            }
            let field = frame.field;
            woods.step_weather_spatial(
                QUARTER,
                frame.wind,
                |uv| frame.bed[Scar::index(uv)],
                |uv| {
                    let point = uv.map(|axis| (axis - 0.5) * ROOM_SIZE);
                    let level = field.at(uv);
                    match survey.sample_at(point) {
                        Some(site) if !site.dry_at(field) => level.max(site.elevation + 0.03),
                        _ => level,
                    }
                },
            );
        }
        fire.peak_embers = fire.peak_embers.max(woods.front.embers.len());
        for i in 0..CELLS {
            if initial[i] <= 0.005 {
                continue;
            }
            let grade = woods
                .visible
                .as_bytes()
                .get(i)
                .map_or(0., |&symbol| Scar::decode(symbol).heat * 7.)
                .round() as u8;
            cells_spent[i] |= woods.front.fuel[i] < 1e-6;
            cells_cold[i] |= cells_spent[i] && grade == 0;
            fire.trace_return |=
                cells_cold[i] && grade >= 2 && woods.front.fuel[i] / initial[i] < 0.003;
        }
        let mut active = 0;
        for row in woods.fire_patches() {
            let patch = FirePatch::decode(&row.data).expect("live rich fire patch");
            let i = usize::from(patch.index);
            sites_reached[i] |= patch.reached;
            for j in 0..SITES {
                let bit = 1 << j;
                if patch.reached & bit == 0 {
                    continue;
                }
                let site = patch.sites[j];
                active += usize::from(site.release > 0.);
                // Grade 63 is the published depletion proxy at metre scale.
                // The coarse trace-return guard above still uses raw fuel.
                if site.char >= 1. {
                    sites_spent[i] |= bit;
                    if site.release == 0. {
                        sites_cold[i] |= bit;
                    } else if sites_cold[i] & bit != 0 && (site.release * 7.).round() >= 2. {
                        fire.depleted_site_return = true;
                    }
                }
            }
        }
        fire.peak_active = fire.peak_active.max(active);
    }
    fire.sites_reached = sites_reached
        .iter()
        .map(|mask| mask.count_ones() as usize)
        .sum();
    fire.sites_depleted = sites_spent
        .iter()
        .map(|mask| mask.count_ones() as usize)
        .sum();
    fire.cells_depleted = cells_spent.into_iter().filter(|spent| *spent).count();
    fire.burned_mass = woods.front.stats.fuel_consumed;
    Ok(fire)
}

#[test]
fn recorded_room_starts_spread_and_do_not_restore_trace_flames() {
    let started = Instant::now();
    let mut modes = [Totals::default(), Totals::default()];
    for (x, y, cell, accepted) in CASES {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        };
        let layout = pit_room(&ctx);
        let movement = RoomMovement::new(ctx);
        let terrain = movement.terrain();
        let survey =
            living::FuelSurvey::from_terrain(&ctx, &layout, movement.sites(), &terrain, None);
        let weather = sample_weather(ctx, &survey);
        for (i, embers) in [true, false].into_iter().enumerate() {
            let mut room = Totals::default();
            for offset in 0..STARTS {
                let result = run(
                    ctx,
                    &layout,
                    &survey,
                    cell,
                    START_INTERVAL * offset,
                    &weather,
                    embers,
                );
                modes[i].record(result);
                room.record(result);
            }
            eprintln!("pit.{x}.{y} cell {cell}, local embers {embers}: {room:?}");
            assert_eq!(room.accepted, accepted);
            assert!(room.spread > 0 && room.sites_depleted > 0);
        }
    }

    eprintln!("24 attempts per mode in {:?}: {modes:?}", started.elapsed());
    for totals in &modes {
        assert_eq!(totals.attempts(), 24);
        assert_eq!(totals.accepted, 20);
        assert_eq!(totals.rain + totals.snow + totals.wet, 4);
        assert!(totals.spread >= 10 && totals.peak_active >= 10);
        assert!(totals.sites_depleted >= 100 && totals.cells_depleted > 0);
        assert!(totals.burned_mass > 0.);
        assert_eq!(totals.trace_return_runs, 0);
        assert_eq!(totals.depleted_site_return_runs, 0);
    }
    assert!(modes[0].peak_embers > 0);
    assert_eq!(modes[1].peak_embers, 0);
}
