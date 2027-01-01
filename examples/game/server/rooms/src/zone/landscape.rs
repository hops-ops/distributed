//! Room-local consequences of world weather. The room snapshot preserves
//! a history of fires, ice fractures, harvests and foundry work.
use super::*;
use distributed_game_world::{
    combustion::{ThermalBody, ThermalControls, ThermalMaterial},
    ecology::{
        woodland::{Firebrand, Scar, Woodland, GRID},
        Front, WaterField,
    },
    water::shore::IceColumn,
};
use game_sim::{
    grid,
    mobpit::{
        living::{self, Sites, WaterContact, Workshop},
        PitRoomLayout, DOORWAYS, ROOM_SIZE,
    },
};

mod fire_seam;
mod ice;
use crate::seams::{
    Disturbance, Ember, Fracture, Plate, SeamInput, CRACK_SECONDS, EMBER_FLIGHT, EMBER_LIMIT,
    EMBER_MEMORY, PLATES,
};
use fire_seam::{FireSeams, DOUSE_RADIUS, SURVEY_MS};
const STRIKE_PERIOD: u32 = 100;

/// A manually wetted region of a fuel cell cannot accept an ignition
/// during this interval. Older saves describe whole four-metre cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WetInterval {
    index: u8,
    /// The affected square metres in the fuel survey's row-major order.
    #[serde(default = "full_wet_mask", skip_serializing_if = "is_full_wet_mask")]
    mask: u16,
    from: u32,
    until: u32,
}

impl WetInterval {
    fn covers(self, fuel: living::FuelSample) -> bool {
        usize::from(self.index) == fuel.index && self.mask & (1 << fuel.local) != 0
    }

    fn contains(self, second: u32) -> bool {
        self.from <= second && second < self.until
    }
}

fn full_wet_mask() -> u16 {
    u16::MAX
}

fn is_full_wet_mask(mask: &u16) -> bool {
    *mask == full_wet_mask()
}

fn remember_wet(history: &mut Vec<WetInterval>, index: u8, from: u32, duration: u32) {
    remember_wet_sites(history, index, full_wet_mask(), from, duration);
}

fn remember_wet_sites(
    history: &mut Vec<WetInterval>,
    index: u8,
    mask: u16,
    from: u32,
    duration: u32,
) {
    let until = from.saturating_add(duration);
    if mask == 0 || until == from {
        return;
    }
    let mut windows = [(from, until); u16::BITS as usize];
    loop {
        // Merge each metre's connected intervals. A partly overlapping
        // bucket can extend some sites and leave the others undisturbed.
        let mut expanded = false;
        for old in history.iter_mut().filter(|old| old.index == index) {
            let mut common = old.mask & mask;
            while common != 0 {
                let site = common.trailing_zeros() as usize;
                let bit = 1 << site;
                common &= !bit;
                let (start, end) = &mut windows[site];
                if old.until >= *start && old.from <= *end {
                    expanded |= old.from < *start || old.until > *end;
                    *start = old.from.min(*start);
                    *end = old.until.max(*end);
                    old.mask &= !bit;
                }
            }
        }
        if !expanded {
            break;
        }
    }
    history.retain(|entry| entry.mask != 0);
    for (site, (from, until)) in windows.into_iter().enumerate() {
        let bit = 1 << site;
        if mask & bit == 0 {
            continue;
        }
        if let Some(entry) = history
            .iter_mut()
            .find(|entry| entry.index == index && entry.from == from && entry.until == until)
        {
            entry.mask |= bit;
        } else {
            history.push(WetInterval {
                index,
                mask: bit,
                from,
                until,
            });
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct PlotPlanting {
    seed: u8,
    until: u32,
    sown: bool,
}

fn no_plantings(plantings: &[PlotPlanting; 3]) -> bool {
    *plantings == [PlotPlanting::default(); 3]
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Saved {
    second: u32,
    harvest: [u32; 3],
    #[serde(skip_serializing_if = "no_plantings")]
    plantings: [PlotPlanting; 3],
    fruit: u32,
    cracks: Vec<(u8, u32)>,
    fire: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    fire_checkpoint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fire_ms: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    precise_fire: Vec<(u8, f32, f32)>,
    wet: Vec<(u8, u8)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wet_history: Vec<WetInterval>,
    pressure: Vec<(u8, f32)>,
    furnace_seconds: f32,
    forge: u32,
    strike: u32,
    ember_until: u32,
    hops: u8,
    seen_embers: Vec<Ember>,
    pending_seams: Vec<SeamInput>,
}

/// Static survey retained while an actor is at the same horizontal point.
/// Most land mobs never need an ice sample at all. A moving wet mob samples
/// the exact ice site once, then reuses it for combat and the next tick.
#[derive(Clone, Copy)]
pub(super) struct MobContact {
    point: [f32; 2],
    bed: f32,
    ice: Option<living::IceSite>,
}

pub(super) struct Landscape {
    pub dry: game_sim::mobpit::earth::DryCuts,
    context: PitRoomContext,
    sites: Sites,
    pub second: u32,
    last_ms: u64,
    field: WaterField,
    weather: Front,
    harvest: [u32; 3],
    plantings: [PlotPlanting; 3],
    fruit: u32,
    pub cracks: u64,
    loads: [f32; PLATES],
    thaw: [u32; PLATES],
    pub woods: Woodland,
    fuel_season: living::FuelSeason,
    fire_seams: FireSeams,
    wet_history: Vec<WetInterval>,
    /// Static actual fuel positions and climate altitudes, including the
    /// tree and garden anchors within their survey cells.
    fuel_sites: living::FuelSurvey,
    pub forge: Workshop,
    metal: ThermalBody,
    pub strike: u32,
    // A short visual echo of an already delivered seam message.
    outgoing: Option<Firebrand>,
    ember_until: u32,
    hops: u8,
    seen_embers: Vec<Ember>,
    pending_seams: Vec<SeamInput>,
    fire_until: u32,
    history_due: bool,
}

impl Landscape {
    pub(super) fn new(
        context: PitRoomContext,
        layout: &PitRoomLayout,
        movement: &RoomMovement,
        ms: u64,
    ) -> Self {
        let terrain = movement.terrain();
        let sites = movement.sites();
        let seed = grid::mix(context.seed, 14006, context.x, context.y);
        let fuel_sites = living::FuelSurvey::from_terrain(&context, layout, sites, &terrain, None);
        let mut woods = Woodland::new(seed, ROOM_SIZE, |point| {
            fuel_sites.at(point).cell(&context, point, layout.biome)
        });
        let ms = ms / SURVEY_MS * SURVEY_MS;
        let seconds = ms as f64 * 0.001;
        let fuel_season = living::FuelSeason::at(living::year(context.seed, seconds));
        fuel_sites.apply(&mut woods, context, fuel_season);
        woods.set_tick(ms / SURVEY_MS);
        let mut fire_seams = FireSeams::default();
        fire_seams.start_at((ms / SURVEY_MS).saturating_sub(1));
        Self {
            context,
            sites,
            dry: movement.dry_cuts().clone(),
            second: (ms / 1000) as u32,
            last_ms: ms,
            field: living::water_field(&context, seconds),
            weather: Front::at(context.seed, living::world(&context, [0.; 2]), seconds),
            harvest: [0; 3],
            plantings: [PlotPlanting::default(); 3],
            fruit: 0,
            cracks: 0,
            loads: [0.; PLATES],
            thaw: [0; PLATES],
            woods,
            fuel_season,
            fire_seams,
            wet_history: Vec::new(),
            fuel_sites,
            forge: Workshop::default(),
            metal: ThermalBody::new(ThermalMaterial::Steel, seed),
            strike: 0,
            outgoing: None,
            ember_until: 0,
            hops: 0,
            seen_embers: Vec::new(),
            pending_seams: Vec::new(),
            fire_until: 0,
            history_due: true,
        }
    }

    pub(super) fn snapshot(&self) -> Saved {
        let fire_checkpoint = self.woods.checkpoint();
        let fire_ms = (!fire_checkpoint.is_empty()).then_some(self.last_ms);
        Saved {
            second: self.second,
            harvest: self.harvest,
            plantings: self.plantings,
            fruit: self.fruit,
            cracks: self
                .thaw
                .iter()
                .enumerate()
                .filter(|(_, t)| **t > self.second)
                .map(|(i, &t)| (i as u8, t))
                .collect(),
            fire: self.woods.visible.clone(),
            fire_checkpoint,
            fire_ms,
            precise_fire: self.woods.precise_scars(),
            wet: self.woods.wet_cells(),
            wet_history: self.wet_history.clone(),
            pressure: self
                .loads
                .iter()
                .enumerate()
                .filter_map(|(i, &v)| (v > 0.).then_some((i as u8, v)))
                .collect(),
            forge: self.forge.encode(),
            furnace_seconds: self.forge.elapsed,
            strike: self.strike,
            ember_until: self.ember_until,
            hops: self.hops,
            seen_embers: self.seen_embers.clone(),
            pending_seams: self.pending_seams.clone(),
        }
    }

    pub(super) fn restore(&mut self, saved: Saved) {
        self.harvest = saved.harvest;
        self.plantings = saved.plantings;
        for plot in &mut self.plantings {
            if plot.seed > living::SEED_COUNT {
                plot.seed = 0;
            }
            plot.until = plot
                .until
                .min(saved.second.saturating_add(u32::from(living::SOW_WINDOW)));
        }
        self.fruit = saved.fruit;
        self.strike = saved.strike;
        self.ember_until = saved.ember_until;
        self.hops = saved.hops.min(EMBER_LIMIT);
        self.seen_embers = saved.seen_embers;
        self.pending_seams = saved.pending_seams;
        self.wet_history = saved.wet_history;
        self.prune_seams();
        let gap = self.second.saturating_sub(saved.second) as f32;
        for (i, t) in saved.cracks {
            if usize::from(i) < PLATES {
                self.open_plate(usize::from(i), t);
            }
        }
        for (index, value) in saved.pressure {
            if let Some(load) = self.loads.get_mut(usize::from(index)) {
                *load = (value - gap * 0.035).clamp(0., 2.);
            }
        }
        let fire_gap = saved
            .fire_ms
            .filter(|ms| ms / 1000 == u64::from(saved.second))
            .map_or(gap, |ms| self.last_ms.saturating_sub(ms) as f32 * 0.001);
        if !self
            .woods
            .restore_checkpoint(&saved.fire_checkpoint, fire_gap)
        {
            if saved.precise_fire.is_empty() {
                self.woods.restore(&saved.fire, gap);
            } else {
                self.woods.restore_precise(&saved.precise_fire, gap);
            }
            self.woods.restore_wet_cells(&saved.wet, gap);
            // Old room histories lack dousing epochs. Saved moisture
            // establishes a known interval starting at that snapshot.
            for &(index, moisture) in &saved.wet {
                let duration = self
                    .woods
                    .protection_seconds(usize::from(index), f32::from(moisture) / 255.);
                if saved
                    .second
                    .saturating_add(duration)
                    .saturating_add(EMBER_MEMORY)
                    > self.second
                {
                    remember_wet(&mut self.wet_history, index, saved.second, duration);
                }
            }
        }
        self.fire_seams.start_at(self.last_ms / SURVEY_MS);
        self.fire_seams.changed = true;
        self.history_due = false;
        if gap >= 18. {
            self.hops = 0;
        }
        self.strikes_since(saved.second, false, &saved.wet);
        self.refresh_plantings();
        if gap < 90. {
            self.forge = Workshop::decode(saved.forge);
            self.forge.elapsed = saved.furnace_seconds.clamp(0., 80.).max(self.forge.elapsed);
            self.metal.state.heat = self.forge.heat.into();
            self.metal.state.liquid = self.forge.liquid.into();
            self.heat(gap);
        }
    }

    fn growth(&self, i: usize) -> f32 {
        let (end, span) = if i == 3 {
            (self.fruit, living::FRUIT_TIME)
        } else {
            (self.harvest[i], living::REGROW[i])
        };
        1. - (end.saturating_sub(self.second) as f32 / span as f32).min(1.)
    }

    pub(super) fn airborne(&self) -> String {
        self.woods.airborne(self.last_ms, self.outgoing)
    }

    pub(super) fn crops(&self) -> u32 {
        u32::from_le_bytes(std::array::from_fn(|i| {
            (self.growth(i) * 255.).round() as u8
        }))
    }

    pub(super) fn plantings(&self) -> u32 {
        living::pack_plantings(std::array::from_fn(|i| {
            let plot = self.plantings[i];
            living::Planting {
                seed: plot.seed,
                remaining: plot
                    .until
                    .saturating_sub(self.second)
                    .min(u32::from(living::SOW_WINDOW)) as u8,
                sown: plot.sown,
            }
        }))
    }

    /// A burn closes the sowing offer but preserves first-growth anatomy
    /// until the chosen crop matures on a recovered plot.
    fn refresh_plantings(&mut self) {
        let Some(garden) = self.sites.garden else {
            self.plantings = [PlotPlanting::default(); 3];
            return;
        };
        for (i, plot) in self.plantings.iter_mut().enumerate() {
            if plot.until <= self.second {
                plot.until = 0;
            }
            if plot.seed == 0 {
                plot.sown = false;
            }
            if plot.until != 0 || plot.sown {
                let blocked = self.woods.site_scar(garden.plot(i)).harvest_blocked();
                if blocked {
                    plot.until = 0;
                } else if self.harvest[i] <= self.second {
                    plot.sown = false;
                }
            }
        }
    }

    pub(super) fn sow(&mut self, state: MoveState, index: usize, seed: u8) -> &'static str {
        self.refresh_plantings();
        if index >= self.plantings.len() || !(1..=living::SEED_COUNT).contains(&seed) {
            return "Invalid seed or plot";
        }
        if state.travel & living::MODE != living::FOOT || !state.grounded() {
            return "Stand on the selected plot";
        }
        let point = [state.x, state.y];
        let Some(garden) = self.sites.garden else {
            return "No garden here";
        };
        if !garden.contains(point[0], point[1]) || self.sites.plot(point) != Some(index) {
            return "Stand on the selected plot";
        }
        if self.woods.site_scar(garden.plot(index)).harvest_blocked() {
            return "Plot recovering from fire";
        }
        let plot = &mut self.plantings[index];
        if plot.until <= self.second {
            return "Harvest before sowing";
        }
        *plot = PlotPlanting {
            seed,
            until: 0,
            sown: true,
        };
        self.harvest[index] = self.second.saturating_add(living::REGROW[index]);
        "Seed planted"
    }

    /// One survey per quarter second. Tick rate, lag compensation and the
    /// number of viewers have no effect on the number of fire steps.
    pub(super) fn advance(&mut self, ctx: &mut Ctx<'_, MobPit>) {
        if let Some((to, msg)) = self.advance_to(ctx.unix_ms()) {
            self.send_seam(ctx, to, msg);
        }
        self.flush_seams(ctx);
    }

    fn advance_to(&mut self, ms: u64) -> Option<(String, PitMessage)> {
        let ms = ms / SURVEY_MS * SURVEY_MS;
        if self.history_due {
            self.history_due = false;
            self.strikes_since(self.second.saturating_sub(EMBER_MEMORY), false, &[]);
        }
        let elapsed = ms.saturating_sub(self.last_ms);
        if elapsed < SURVEY_MS {
            return None;
        }
        if elapsed > 1000 {
            // Longer gaps use the bounded historical reconstruction.
            return self.survey_at(ms);
        }
        // Replay up to four live steps. A delayed tick must evaluate a
        // strike against rainfall, snow and water at its original contact
        // time, then apply the intervening burn and quench steps. The 12 s
        // relay cooldown permits at most one notice in this interval.
        let mut notice = None;
        while self.last_ms < ms {
            notice = self.survey_at(self.last_ms + SURVEY_MS).or(notice);
        }
        notice
    }

    fn survey_at(&mut self, ms: u64) -> Option<(String, PitMessage)> {
        let gap = ms.saturating_sub(self.last_ms) as f32 * 0.001;
        let previous = self.second;
        let tick = ms / SURVEY_MS;
        let wet = if gap > 1. {
            self.woods.wet_cells()
        } else {
            Vec::new()
        };
        let dt = gap.min(1.);
        if gap > 1. {
            self.woods.age_existing(gap - dt);
            if gap >= 18. {
                self.hops = 0;
            }
        }
        self.woods.set_tick(tick);
        self.last_ms = ms;
        self.second = (ms / 1000) as u32;
        let time = ms as f64 * 0.001;
        let c = &self.context;
        self.field = living::water_field(c, time);
        self.weather = Front::at(c.seed, living::world(c, [0.; 2]), time);
        let year = living::year(c.seed, time);
        let season = living::FuelSeason::at(year);
        if season != self.fuel_season {
            self.fuel_season = season;
            self.fuel_sites.apply(&mut self.woods, *c, season);
        }
        self.fire_seams.apply(&mut self.woods, tick, gap <= 0.25);
        self.fire_seams.changed = true;
        for i in 0..PLATES {
            self.loads[i] = (self.loads[i] - dt * 0.035).max(0.);
            if i < living::ICE_RES * living::ICE_RES && self.thaw[i] <= self.second {
                self.cracks &= !(1u64 << i);
            }
        }
        self.strikes_since(previous, gap <= 1., &wet);
        let field = self.field;
        let c = &self.context;
        let fuel_sites = &self.fuel_sites;
        self.woods.step_weather_spatial(
            dt,
            self.weather.wind,
            |uv| {
                let site = fuel_sites.sites[Scar::index(uv)];
                living::fuel_weather_at_altitude(c, site.point, time, site.altitude)
            },
            |uv| {
                let point = uv.map(|axis| (axis - 0.5) * ROOM_SIZE);
                let level = field.at(uv);
                match fuel_sites.sample_at(point) {
                    // A wet channel under this square blocks contact even
                    // when its centre is still above the water.
                    Some(site) if !site.dry_at(field) => level.max(site.elevation),
                    _ => level,
                }
            },
        );
        if let Some(tree) = self.sites.tree {
            if self.woods.release_at(tree) > 0.45 {
                self.fruit = self.second.saturating_add(living::FRUIT_TIME);
            }
        }
        if let Some(garden) = self.sites.garden {
            for i in 0..3 {
                if self.woods.release_at(garden.plot(i)) > 0.45 {
                    self.harvest[i] = self.second.saturating_add(living::REGROW[i]);
                    self.plantings[i].until = 0;
                }
            }
        }
        self.refresh_plantings();
        self.heat(dt);
        self.windborne()
    }

    /// A recorded fire destroys the harvest at its own metre. Anchor
    /// recovery at the event time so a delayed notice cannot restart a
    /// newer crop or lengthen an already running recovery interval.
    fn burned_harvest_at(&mut self, hit: living::FuelSample, event: u32) {
        let fuel = &self.fuel_sites;
        let burned = |point| {
            fuel.sample_at(point)
                .is_some_and(|site| site.index == hit.index && site.local == hit.local)
        };
        if self.sites.tree.is_some_and(burned) {
            self.fruit = self.fruit.max(event.saturating_add(living::FRUIT_TIME));
        }
        if let Some(garden) = self.sites.garden {
            for (i, harvest) in self.harvest.iter_mut().enumerate() {
                if !burned(garden.plot(i)) {
                    continue;
                }
                *harvest = (*harvest).max(event.saturating_add(living::REGROW[i]));
                // A fire interrupts an existing offer, but an offer from
                // a harvest after that fire belongs to the newer cycle.
                let offer = &mut self.plantings[i].until;
                if *offer != 0 && event >= offer.saturating_sub(u32::from(living::SOW_WINDOW)) {
                    *offer = 0;
                }
            }
        }
    }

    fn first_quench_after(&self, fuel: living::FuelSample, event: u32) -> Option<u32> {
        self.wet_history
            .iter()
            .filter(|cut| cut.covers(fuel) && cut.from > event && cut.from <= self.second)
            .map(|cut| cut.from)
            .min()
    }

    /// The leading edge reaches a tree once per front period. Recover at most
    /// the two recent events which could still leave visible char. The same
    /// whole-second time is used by the active and sleeping paths.
    fn strikes_since(&mut self, from: u32, live: bool, wet: &[(u8, u8)]) {
        if from >= self.second {
            return;
        }
        let Some(tree) = self.sites.tree else {
            return;
        };
        let c = self.context;
        let cutoff = from.max(self.second.saturating_sub(EMBER_MEMORY));
        for event in living::orchard_strikes(&c, tree, self.second)
            .into_iter()
            .flatten()
        {
            if event <= cutoff {
                continue;
            }
            if self.strike != 0 && event <= self.strike.saturating_add(STRIKE_PERIOD) {
                continue;
            }
            let when = f64::from(event);
            self.strike = event;
            if live && event == self.second {
                self.ignite(tree, EMBER_LIMIT);
                continue;
            }
            let Some(fuel) = self.fuel_sites.sample_at(tree) else {
                continue;
            };
            if self
                .wet_history
                .iter()
                .any(|cut| cut.covers(fuel) && cut.contains(event))
            {
                continue;
            }
            let tracked_wetness = self
                .wet_history
                .iter()
                .any(|cut| usize::from(cut.index) == fuel.index && cut.contains(from));
            let legacy = if tracked_wetness { &[] } else { wet };
            let moisture =
                self.woods
                    .moisture_since(tree, legacy, event.saturating_sub(from) as f32);
            let field = living::water_field(&c, when);
            let conditions = living::fuel_weather_at_altitude(&c, tree, when, fuel.altitude);
            if !fuel.dry_at(field) || !self.woods.can_kindle_history(tree, conditions, moisture) {
                continue;
            }
            let age = self.second.saturating_sub(event) as f32;
            let changed = if let Some(when) = self.first_quench_after(fuel, event) {
                self.woods
                    .age_ember_after_quench(tree, age, (when - event) as f32)
            } else {
                self.woods.age_strike(tree, age)
            };
            if changed {
                self.burned_harvest_at(fuel, event);
            }
        }
        self.refresh_plantings();
    }

    fn heat(&mut self, dt: f32) {
        let w = &mut self.forge;
        if w.stage == 0 {
            return;
        }
        w.elapsed += dt;
        let controls = match w.stage {
            1 => ThermalControls {
                power: 1.,
                ..Default::default()
            },
            2 => ThermalControls {
                power: 0.14,
                cooling: 0.28,
                ..Default::default()
            },
            // Keep the bulk billet hot and solid during the working
            // strokes. Welding heats the seam locally, not the whole part.
            3 => ThermalControls {
                power: 0.45,
                cooling: 0.10,
                ..Default::default()
            },
            4 => ThermalControls {
                power: 0.65,
                cooling: 0.14,
                ..Default::default()
            },
            _ => ThermalControls {
                cooling: 1.,
                ..Default::default()
            },
        };
        let metal = self
            .metal
            .step(f64::from(dt), controls)
            .expect("fixed heat controls");
        w.heat = metal.heat as f32;
        w.liquid = metal.liquid as f32;
        if w.expired() {
            *w = Workshop::default();
            self.metal.reset();
        }
    }

    fn smith(&mut self) -> &'static str {
        let w = &mut self.forge;
        let message = match w.stage {
            0 => "Furnace lit · melting steel",
            1 if w.liquid < 0.45 => return "Wait for the steel to melt",
            1 => "Pouring steel · cooling the billet",
            2 if w.liquid > 0.20 => return "The billet is still liquid",
            2 if w.elapsed < Workshop::POUR_SECONDS => return "Finishing the pour",
            2 => "Forging fins · hammering the billet",
            3 if w.elapsed < Workshop::FORGE_SECONDS => return "The hammer is still falling",
            3 => "Welding seams · joining the fins",
            4 if w.elapsed < Workshop::WELD_SECONDS => return "Finishing the weld",
            4 => "Rocket launched",
            _ => return "Launch pad cooling",
        };
        w.stage += 1;
        w.elapsed = 0.;
        message
    }

    fn ignite(&mut self, point: [f32; 2], hops: u8) -> bool {
        let Some(fuel) = self.fuel_sites.sample_at(point) else {
            return false;
        };
        let weather = living::fuel_weather_at_altitude(
            &self.context,
            point,
            self.last_ms as f64 * 0.001,
            fuel.altitude,
        );
        if !fuel.dry_at(self.field) || !self.woods.kindle_weather(point, 1., weather) {
            return false;
        }
        self.refresh_plantings();
        self.fire_seams.changed = true;
        self.hops = self.hops.max(hops.min(EMBER_LIMIT));
        self.fire_until = self.fire_until.max(self.second.saturating_add(18));
        true
    }

    /// Every relay spends a hop and is rate-limited per room. The live
    /// notice can reach an awake neighbour; the durable seam carries it
    /// across a cold one without starting its room authority.
    fn windborne(&mut self) -> Option<(String, PitMessage)> {
        if self.hops == 0 || self.ember_until > self.second || self.woods.front.stats.burning == 0 {
            return None;
        }
        let front = &self.woods.front;
        let mut best = None;
        let mut score = 0.;
        for (_, (dx, dy)) in DOORWAYS {
            for lane in 0..GRID {
                let a = if dx + dy > 0 { GRID - 1 } else { 0 };
                let index = if dx != 0 {
                    a + lane * GRID
                } else {
                    lane + a * GRID
                };
                let heat = front.heat[index];
                if heat <= 0.36 || front.fuel[index] <= 0.005 || !self.woods.has_flame(index) {
                    continue;
                }
                let lateral = (lane as f32 + 0.5) * ROOM_SIZE / GRID as f32 - ROOM_SIZE * 0.5;
                let contact = if dx != 0 {
                    [dx as f32 * ROOM_SIZE * 0.5, lateral]
                } else {
                    [lateral, dy as f32 * ROOM_SIZE * 0.5]
                };
                let weather = Front::at(
                    self.context.seed,
                    living::world(&self.context, contact),
                    f64::from(self.second),
                );
                let speed = dx as f32 * weather.wind[0] + dy as f32 * weather.wind[1];
                let cold = living::cold(
                    self.context.seed,
                    living::world(&self.context, contact),
                    f64::from(self.second),
                );
                if weather.rain * (1. - cold) <= 0.36 && speed >= 1.5 && speed * heat > score {
                    let to = (self.context.x + dx, self.context.y + dy);
                    if to.0.abs() > rooms::MAX_ROOM || to.1.abs() > rooms::MAX_ROOM {
                        continue;
                    }
                    score = speed * heat;
                    self.outgoing = Firebrand::crossing((dx, dy), lane, self.last_ms);
                    best = Some((
                        room_zone(to),
                        PitMessage::Ember {
                            lane: lane as u8,
                            hops: self.hops - 1,
                            sent: self.second,
                        },
                    ));
                }
            }
        }
        if best.is_some() {
            self.ember_until = self.second.saturating_add(12);
            self.hops = 0;
        }
        best
    }

    pub(super) fn receive(&mut self, from: &ZoneSender, lane: u8, hops: u8, sent: u32) {
        let Some((x, y)) = parse_room(&from.zone) else {
            return;
        };
        if sent.abs_diff(self.second) > EMBER_FLIGHT {
            return;
        }
        self.receive_ember(Ember {
            x,
            y,
            lane,
            hops,
            sent,
        });
    }

    fn receive_ember(&mut self, ember: Ember) {
        let room = (self.context.x, self.context.y);
        if ember.ingress(room).is_none()
            || ember.sent > self.second.saturating_add(2)
            || ember.sent.saturating_add(EMBER_MEMORY) <= self.second
        {
            return;
        }
        if let Some(previous) = self
            .seen_embers
            .iter_mut()
            .find(|e| (e.x, e.y, e.lane) == (ember.x, ember.y, ember.lane))
        {
            if previous.sent >= ember.sent {
                return;
            }
            *previous = ember;
        } else {
            self.seen_embers.push(ember);
        }
        let (dx, dy) = (ember.x - room.0, ember.y - room.1);
        let lateral = (f32::from(ember.lane) + 0.5) * ROOM_SIZE / GRID as f32 - ROOM_SIZE * 0.5;
        let landing = if dx != 0 {
            [18. * dx as f32, lateral]
        } else {
            [lateral, 18. * dy as f32]
        };
        // The lane identifies the same metre for live and delayed mail.
        // Its grass, paving and water are evaluated independently of the
        // representative ignition anchor of its four-metre cell.
        let Some(fuel) = self.fuel_sites.sample_at(landing) else {
            return;
        };
        let point = fuel.point;
        let contact = if dx != 0 {
            [dx as f32 * ROOM_SIZE * 0.5, lateral]
        } else {
            [lateral, dy as f32 * ROOM_SIZE * 0.5]
        };
        let time = f64::from(ember.sent);
        let weather = Front::at(
            self.context.seed,
            living::world(&self.context, contact),
            time,
        );
        let cold = living::cold(
            self.context.seed,
            living::world(&self.context, contact),
            time,
        );
        if weather.rain * (1. - cold) > 0.36 {
            return;
        }
        let age = self.second.saturating_sub(ember.sent);
        if age <= EMBER_FLIGHT {
            self.ignite(point, ember.hops);
        } else {
            // Historical arrival: determine inundation and the storm at the
            // time of ignition. Reconstruct its local char but don't relay
            // expired fire through additional, unobserved rooms.
            let weather =
                living::fuel_weather_at_altitude(&self.context, point, time, fuel.altitude);
            let field = living::water_field(&self.context, time);
            let was_wet = self
                .wet_history
                .iter()
                .any(|wet| wet.covers(fuel) && wet.contains(ember.sent));
            let moisture = if was_wet {
                1.
            } else {
                self.woods.moisture_since(point, &[], 0.)
            };
            if fuel.dry_at(field) && self.woods.can_kindle_history(point, weather, moisture) {
                // A later dousing could quench this historical arrival, but
                // cannot erase whatever scar was already formed by then.
                let quench = self.first_quench_after(fuel, ember.sent);
                let changed = if let Some(when) = quench {
                    self.woods
                        .age_ember_after_quench(point, age as f32, (when - ember.sent) as f32)
                } else {
                    let current = living::fuel_weather_at_altitude(
                        &self.context,
                        point,
                        self.last_ms as f64 * 0.001,
                        fuel.altitude,
                    );
                    let bed = self.woods.front.sample(point[0].into(), point[1].into());
                    let warm = fuel.dry_at(self.field)
                        && self.woods.can_kindle(point, current, bed.moisture);
                    self.woods.age_ember_with_warmth(point, age as f32, warm)
                };
                if changed {
                    self.burned_harvest_at(fuel, ember.sent);
                }
                self.refresh_plantings();
            }
        }
    }

    pub(super) fn apply_seams(&mut self, fractures: Vec<Fracture>, embers: Vec<Ember>) {
        for f in fractures {
            if f.until.saturating_sub(self.second) <= CRACK_SECONDS {
                if let Some(slot) = f.plate.slot((self.context.x, self.context.y)) {
                    self.open_plate(slot, f.until);
                }
            }
        }
        for e in embers {
            self.receive_ember(e);
        }
    }

    fn prune_seams(&mut self) {
        self.seen_embers
            .retain(|e| e.sent.saturating_add(EMBER_MEMORY) > self.second);
        self.wet_history
            .retain(|wet| wet.until.saturating_add(EMBER_MEMORY) > self.second);
        self.pending_seams.retain(|input| match input.disturbance {
            Disturbance::Earth { .. } | Disturbance::Wall { .. } => true,
            Disturbance::Ice { fracture } => fracture.until > self.second,
            Disturbance::Fire { ember } => ember.sent.saturating_add(EMBER_MEMORY) > self.second,
        });
    }

    pub(super) fn receive_contact(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        from: &ZoneSender,
        packet: crate::seams::FireContact,
    ) {
        if let Some(owner) = parse_room(&from.zone) {
            self.fire_seams.receive(
                owner,
                (self.context.x, self.context.y),
                packet,
                ctx.unix_ms() / SURVEY_MS,
                self.last_ms / SURVEY_MS,
            );
        }
    }

    pub(super) fn receive_douse(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        from: &ZoneSender,
        point: [f32; 2],
        tick: u64,
        serial: u16,
    ) {
        let Some(owner) = parse_room(&from.zone) else {
            return;
        };
        if let Some(point) = self.fire_seams.accept_douse(
            owner,
            (self.context.x, self.context.y),
            point,
            tick,
            serial,
            ctx.unix_ms() / SURVEY_MS,
        ) {
            self.douse(point, DOUSE_RADIUS);
            self.publish_fire_seams(ctx);
        }
    }

    // Live contact uses the native/DO zone message path. The durable seam
    // remains reserved for disturbances with a valid historical meaning.
    pub(super) fn publish_fire_seams(&mut self, ctx: &mut Ctx<'_, MobPit>) {
        self.fire_seams.publish(
            &self.woods,
            (self.context.x, self.context.y),
            self.last_ms / SURVEY_MS,
            |to, message| ctx.send_zone(&to, &message),
        );
    }

    pub(super) fn send_seam(&mut self, ctx: &mut Ctx<'_, MobPit>, to: String, msg: PitMessage) {
        if to != ctx.zone_id() {
            ctx.send_zone(&to, &msg);
        }
        // Native hosts and legacy fixtures retain the prompt path.
        #[cfg(all(feature = "celld", target_arch = "wasm32"))]
        {
            let disturbance = match msg {
                PitMessage::Passage(soil) => Disturbance::Earth { soil },
                PitMessage::Wall(wall) => Disturbance::Wall { wall },
                PitMessage::IceFracture { x, y, cell, until } => Disturbance::Ice {
                    fracture: Fracture {
                        plate: Plate { x, y, cell },
                        until,
                    },
                },
                PitMessage::Ember { lane, hops, sent } => Disturbance::Fire {
                    ember: Ember {
                        x: self.context.x,
                        y: self.context.y,
                        lane,
                        hops,
                        sent,
                    },
                },
                _ => return,
            };
            self.prune_seams();
            let input = SeamInput {
                destination: to,
                disturbance,
            };
            self.pending_seams.retain(|old| !old.same_key(&input));
            self.pending_seams.push(input);
            self.flush_seams(ctx);
        }
    }

    fn flush_seams(&mut self, _ctx: &mut Ctx<'_, MobPit>) {
        self.prune_seams();
        #[cfg(all(feature = "celld", target_arch = "wasm32"))]
        self.pending_seams
            .retain(|input| _ctx.emit_zone(input.clone()).is_err());
    }

    pub(super) fn seam_work(&self) -> Option<&'static str> {
        if !self.pending_seams.is_empty() {
            Some("seam facts")
        } else if self.fire_until > self.second && self.woods.has_live_fire() {
            Some("seam fire")
        } else {
            None
        }
    }

    /// The resolved impact must land on supported fuel. The landmark tree
    /// also catches a beam crossing its trunk on this resolved segment.
    pub(super) fn laser(&mut self, from: [f32; 3], end: [f32; 3], movement: &RoomMovement) {
        if let Some(p) = self.sites.tree {
            let [dx, dy] = [end[0] - from[0], end[1] - from[1]];
            let u = (((p[0] - from[0]) * dx + (p[1] - from[1]) * dy)
                / (dx * dx + dy * dy).max(1e-6))
            .clamp(0., 1.);
            let h = from[2] + u * (end[2] - from[2]);
            if (from[0] + u * dx - p[0]).hypot(from[1] + u * dy - p[1]) < 0.96
                && movement
                    .ground()
                    .ground_at(p, GROUND_MASK)
                    .is_some_and(|g| h >= g.height && h <= g.height + 4.8)
            {
                self.ignite(p, EMBER_LIMIT);
                return;
            }
        }
        let p = [end[0], end[1]];
        if movement
            .ground()
            .ground_at(p, GROUND_MASK)
            .is_some_and(|g| {
                (g.height - end[2]).abs() < 0.065 && g.height > self.field.at(living::uv(p))
            })
        {
            self.ignite(p, EMBER_LIMIT);
        }
    }

    pub(super) fn survey_time(&self) -> u64 {
        self.last_ms
    }

    pub(super) fn regional_level(&self, point: [f32; 2]) -> f32 {
        let (owner, local) = living::water_owner(&self.context, point);
        if (owner.x, owner.y) == (self.context.x, self.context.y) {
            self.field.at(living::uv(local))
        } else {
            living::water_field(&owner, self.last_ms as f64 * 0.001).at(living::uv(local))
        }
    }

    fn support_water(&self, point: [f32; 2], feet: f32) -> (PitRoomContext, [f32; 2], f32) {
        let (owner, local) = living::water_owner(&self.context, point);
        (
            owner,
            local,
            self.dry
                .level_at_feet(point, feet, self.regional_level(point)),
        )
    }

    #[cfg(test)]
    pub(super) fn mob_support(
        &self,
        ground: &Colliders,
        point: [f32; 2],
        height: f32,
        contact: &mut Option<MobContact>,
    ) -> living::MobSupport {
        let bed = || floor_from(ground, point, f32::INFINITY);
        self.mob_support_from(point, bed, height, contact)
    }

    pub(super) fn mob_support_from(
        &self,
        point: [f32; 2],
        bed: impl FnOnce() -> f32,
        height: f32,
        contact: &mut Option<MobContact>,
    ) -> living::MobSupport {
        if contact.as_ref().is_none_or(|c| c.point != point) {
            *contact = Some(MobContact {
                point,
                bed: bed(),
                ice: None,
            });
        }
        let contact = contact.as_mut().expect("surveyed point");
        let (owner, local, level) = self.support_water(point, contact.bed);
        let solid = level - contact.bed > 0.035 && !self.fractured(point) && {
            let ice = contact
                .ice
                .get_or_insert_with(|| living::IceSite::new(&owner, local));
            let line = living::ice_line(owner.seed, self.last_ms as f64 * 0.001);
            ice.fraction(line, level) >= living::SOLID_COVER
        };
        living::MobSupport::at(contact.bed, level, solid, height)
    }

    /// The slam's jump clearance is measured from the actual support, even
    /// if the player has just taken off from a plate and is now airborne.
    pub(super) fn low_for_slam(&self, ground: &Colliders, state: MoveState) -> bool {
        let bed = floor_from(ground, [state.x, state.y], state.z);
        let floor = stand(ground, [state.x, state.y], state.z, 0.).unwrap_or(0.);
        if state.z - floor < SLAM_CLEARANCE {
            return true;
        }
        let point = [state.x, state.y];
        let (owner, local, level) = self.support_water(point, bed);
        let depth = level - bed;
        if depth <= 0.035 || bed < game_sim::mobpit::earth::BEDROCK - 0.01 {
            return false;
        }
        let solid = !self.fractured(point) && self.ice_thickness_at(&owner, local, point) > 0.;
        let support = if solid {
            living::ice_support(bed, level, true)
        } else {
            match state.travel & living::MODE {
                living::SWIM if depth > living::SWIM_DEPTH => Some(level - living::SWIM_DRAFT),
                living::BOAT if depth >= living::SKIFF_DRAFT => Some(level + 0.21),
                _ => None,
            }
        };
        support.is_some_and(|support| state.z - support < SLAM_CLEARANCE)
    }

    /// Standing on dry ground needs no moving-water update on the wire.
    /// Start publishing support in the bank shallows, well before the
    /// player can start swimming, mount a skiff or step onto ice.
    pub(super) fn ambient(&self, state: MoveState) -> u32 {
        if self.dry.below_pool([state.x, state.y], state.z) {
            return 0;
        }
        if (state.z >= -0.08 || self.dry.contains([state.x, state.y]))
            && state.travel & living::MODE == living::FOOT
        {
            return 0;
        }
        let point = [state.x, state.y];
        WaterContact::at_level(
            &self.context,
            self.field,
            self.last_ms as f64 * 0.001,
            point,
            self.fractured(point),
            self.dry.local_level(point),
        )
        .encode()
    }

    fn ice_thickness_at(&self, owner: &PitRoomContext, local: [f32; 2], point: [f32; 2]) -> f32 {
        let seconds = self.last_ms as f64 * 0.001;
        let Some(level) = self.dry.local_level(point) else {
            return living::ice_thickness(owner, local, seconds);
        };
        if level < rooms::earth::BEDROCK {
            return 0.;
        }
        let site = living::IceSite::new(owner, local);
        living::thickness_for_cover(site.fraction(living::ice_line(owner.seed, seconds), level))
    }

    /// Quiet travellers have shelter at working sites and on the water.
    /// Starting a fight suppresses that refuge for several seconds.
    pub(super) fn exposed(&self, state: MoveState, fighting: bool) -> bool {
        if fighting {
            return true;
        }
        if matches!(
            state.travel & living::MODE,
            living::SWIM | living::DIVE | living::BOAT
        ) {
            return false;
        }
        let p = [state.x, state.y];
        !self.sites.workshop(p) && self.sites.plot(p).is_none()
    }

    pub(super) fn tread(&mut self, state: MoveState, input: PitInput) -> bool {
        if state.travel & living::MODE != living::ICE {
            return false;
        }
        let pos = [state.x, state.y];
        let (owner, local) = living::water_owner(&self.context, pos);
        let Some(i) = Plate::at(owner, local).slot((self.context.x, self.context.y)) else {
            return false;
        };
        let mut column = IceColumn::new(1., 0.);
        column.thickness = self.ice_thickness_at(&owner, local, pos);
        if column.thickness <= 0. || self.thaw[i] > self.second {
            return false;
        }
        column.covered = true;
        let impact = if input.buttons & PitInput::DASH != 0 || state.dash > 0 {
            8.
        } else {
            0.68
        };
        self.loads[i] += 0.009 + state.vx.hypot(state.vy) * 0.0015;
        if column.impact(impact + self.loads[i] * 4.) {
            self.open_plate(i, self.second.saturating_add(CRACK_SECONDS));
            return true;
        }
        false
    }

    fn douse(&mut self, point: [f32; 2], radius: f32) {
        self.refresh_plantings();
        let at = self.second;
        let history = &mut self.wet_history;
        self.woods
            .douse_sites(point, radius, |index, mask, duration| {
                remember_wet_sites(history, index, mask, at, duration)
            });
        self.fire_seams.changed = true;
    }

    pub(super) fn action(&mut self, state: MoveState, hp: &mut i32) -> Option<&'static str> {
        let p = [state.x, state.y];
        if self
            .woods
            .can_douse(living::uv(p), living::DOUSE_REACH / ROOM_SIZE)
        {
            self.douse(p, DOUSE_RADIUS);
            self.fire_seams.queue_douse(p);
            return Some("Fire doused · wet ground");
        }
        if self.sites.workshop(p) {
            return Some(self.smith());
        }
        let fruit = self
            .sites
            .tree
            .is_some_and(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < 2.);
        let i = if fruit { 3 } else { self.sites.plot(p)? };
        let site = if fruit {
            self.sites.tree?
        } else {
            self.sites.garden?.plot(i)
        };
        if self.growth(i) < 1. || self.woods.site_scar(site).harvest_blocked() {
            return Some("Still growing");
        }
        if fruit {
            self.fruit = self.second.saturating_add(living::FRUIT_TIME);
        } else {
            self.harvest[i] = self.second.saturating_add(living::REGROW[i]);
            self.plantings[i].until = self.second.saturating_add(u32::from(living::SOW_WINDOW));
            self.plantings[i].sown = false;
        }
        let healing = PLAYER_HP.saturating_sub(*hp).min(18);
        *hp += healing;
        Some(match (fruit, healing > 0) {
            (true, true) => "Figs picked · health restored",
            (true, false) => "Figs picked",
            (_, true) => "Harvest gathered · health restored",
            _ => "Harvest gathered",
        })
    }

    #[cfg(test)]
    fn harm(&self, state: MoveState) -> i32 {
        self.exposure(state).0
    }

    /// Sample hazards and liquid precipitation at the same world position.
    pub(super) fn exposure(&self, state: MoveState) -> (i32, bool, f32) {
        let p = [state.x, state.y];
        let release = self.woods.release_at(p);
        let burn = state.travel & living::MODE == living::FOOT
            && release > 0.42
            && self.fuel_sites.sample_at(p).is_some_and(|site| {
                site.dry_at(self.field)
                    && state.z > self.field.at(living::uv(p)) + 0.02
                    && state.z >= site.elevation - 0.55
                    && state.z <= site.elevation + 0.3 + 1.4 * release
            });
        let point = living::world(&self.context, p);
        let front = Front::at(self.context.seed, point, self.last_ms as f64 * 0.001);
        let swirl = (point[0] - front.vortex[0]).hypot(point[1] - front.vortex[1])
            < living::VORTEX_HARM_RADIUS;
        let cold = living::cold(self.context.seed, point, self.last_ms as f64 * 0.001);
        (
            i32::from(burn) * 4 + i32::from(swirl) * 5,
            burn,
            front.rain * (1. - cold),
        )
    }
}

#[cfg(test)]
mod tests;
