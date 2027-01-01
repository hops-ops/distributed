//! Rendering-side interpretation of the replicated room ecology. The
//! periodic fields run on one corrected world clock, interactions are
//! authoritative observations. A visual weather override is camera-local.
use super::*;
use crate::discharge::Flash;
use crate::room_memory::{Flights, Snapshot};
use crate::storm_contact::{self, Contact, ContactGrid, ContactHistory};
use distributed_game_world::{
    botany::{Species, SpeciesInfo},
    ecology::{
        woodland::{FireView, Scar},
        Front, WaterField,
    },
    weather::{
        storm::Strike,
        vortex::{seed_phase, VortexState},
    },
};
use game_sim::mobpit::living::{self, Planting, Sites, Workshop};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Observation {
    pub rx: i32,
    pub ry: i32,
    pub epoch: u32,
    #[serde(default)]
    pub street: Vec<u8>,
    strike: u32,
    cracks_lo: u32,
    cracks_hi: u32,
    workshop: u32,
    crops: u32,
    #[serde(default)]
    plantings: u32,
    woodland: String,
    #[serde(default)]
    fireline: String,
    #[serde(default)]
    fire_patches: Vec<String>,
    #[serde(default)]
    airborne: String,
}

pub(super) struct RoomLife {
    pub sites: Sites,
    pub(super) fuel: std::cell::OnceCell<Box<living::FuelSurvey>>,
    skiff: game_sim::mobpit::SkiffClearance,
    dive: std::cell::OnceCell<Option<[f32; 2]>>,
    home_search: crate::architecture::HomeSearch,
    pub cracks: u64,
    pub field: WaterField,
    pub forge: Workshop,
    pub trees: String,
    pub fire: Option<FireView>,
    fire_received: f64,
    pub strike: u32,
    pub flash: Option<Flash>,
    pub airborne: Flights,
    flash_epoch: u32,
    orchard_y: f32,
    pub crops: [f32; 4],
    pub plantings: [Planting; 3],
    pub age: f32,
    /// The undamaged forest's seeded cohort, independent of seasonal growth.
    stand_age: f32,
    pub humidity: f32,
    pub cutaway: bool,
    pub rebuild: bool,
    fire_cover: crate::room_window::CoverRefresh,
    pub authored: bool,
    last_tick: u64,
    last_seen: Option<Snapshot>,
    last_estimate: u32,
    observed_epoch: u32,
    pub(super) scars: habitat::CoverScars,
}

impl RoomLife {
    pub fn support(&self, terrain: &RoomTerrain, x: f32, y: f32) -> Option<f32> {
        self.skiff.support(terrain, x, y)
    }

    pub fn new(ctx: &PitRoomContext, layout: &PitRoomLayout, terrain: &RoomTerrain) -> Self {
        let sites = Sites::new(ctx, layout, terrain);
        Self {
            sites,
            fuel: std::cell::OnceCell::new(),
            skiff: game_sim::mobpit::SkiffClearance::new(*ctx, layout, &sites),
            dive: std::cell::OnceCell::new(),
            home_search: crate::architecture::HomeSearch::default(),
            cracks: 0,
            field: WaterField([game_sim::mobpit::drainage::BASIN.level(); 4]),
            forge: Workshop::default(),
            trees: String::new(),
            fire: None,
            fire_received: 0.,
            strike: 0,
            flash: None,
            airborne: Flights::default(),
            flash_epoch: 0,
            orchard_y: sites.tree.map_or(0., |tree| {
                let root = habitat::bearing_tree(ctx, terrain, tree);
                terrain.surface(tree[0], tree[1]).map_or(0., |s| s.0) + 0.86 * root.height
            }),
            crops: [1.; 4],
            plantings: [Planting::default(); 3],
            age: 0.7,
            stand_age: 0.33
                + 0.62 * game_sim::grid::unit(game_sim::grid::mix(ctx.seed, 1834, ctx.x, ctx.y)),
            humidity: 0.625,
            cutaway: false,
            rebuild: false,
            fire_cover: Default::default(),
            authored: false,
            last_tick: u64::MAX,
            last_seen: None,
            last_estimate: 0,
            observed_epoch: 0,
            scars: habitat::CoverScars::default(),
        }
    }

    fn site_scar(&self, point: [f32; 2]) -> Scar {
        let uv = living::uv(point);
        self.fire.as_ref().map_or_else(
            || Scar::at(&self.trees, uv),
            |v| v.site_scar(&self.trees, uv),
        )
    }

    pub fn fire_elapsed(&self, now: f64) -> f32 {
        (now - self.fire_received).max(0.) as f32
    }

    pub fn observe(&mut self, o: Observation, ctx: &PitRoomContext, now: f64) {
        if o.epoch < self.observed_epoch {
            return;
        }
        let first = self.fire.is_none();
        if o.fireline.is_empty() {
            // A current legacy baseline has only the coarse scar symbols.
            self.fire = None;
        } else {
            let view = self.fire.get_or_insert_with(FireView::default);
            let previous = (view.tick, view.revision);
            if view.observe(&o.fireline, &o.fire_patches) {
                if previous != (view.tick, view.revision) || first {
                    self.fire_received = now;
                }
            } else if first {
                // A malformed optional stream cannot freeze the rest of
                // the room or suppress a valid legacy projection.
                self.fire = None;
            }
        }
        self.observed_epoch = o.epoch;
        // A predicted stepped leader must not restart on confirmation.
        // An out-of-order snapshot cannot cancel a newer scheduled bolt.
        if self.strike != o.strike && o.strike > self.flash_epoch {
            self.flash = self
                .sites
                .tree
                .and_then(|tree| Flash::at_tree(ctx, tree, self.orchard_y, o.strike, o.epoch, now));
            self.flash_epoch = o.strike;
        }
        self.strike = o.strike;
        self.airborne.observe(o.epoch, &o.airborne, now);
        let sample = Snapshot {
            epoch: o.epoch,
            cracks: u64::from(o.cracks_hi) << 32 | u64::from(o.cracks_lo),
            forge: Workshop::decode(o.workshop),
            crops: o.crops.to_le_bytes().map(|v| f32::from(v) / 255.),
            plantings: living::unpack_plantings(o.plantings),
            trees: o.woodland,
        };
        self.last_estimate = o.epoch;
        self.display(&sample);
        self.last_seen = (sample.transient() || self.has_fire_history()).then_some(sample);
    }

    fn has_fire_history(&self) -> bool {
        self.fire.as_ref().is_some_and(|view| {
            view.patches.iter().any(|p| {
                p.sites
                    .iter()
                    .any(|s| s.char > 0. || s.release > 0. || s.glow > 0. || s.smoke > 0.)
            })
        })
    }

    pub fn age_unobserved(&mut self, now: u32) {
        if now <= self.last_estimate {
            return;
        }
        let grace = self.observed_epoch.saturating_add(2);
        let offline = now.saturating_sub(self.last_estimate.max(grace));
        if offline > 0 {
            if let Some(view) = &mut self.fire {
                view.age_absent(offline as f32);
            }
        }
        self.last_estimate = now;
        if let Some(aged) = self
            .last_seen
            .as_ref()
            .and_then(|s| s.at(now, self.sites.garden.as_ref()))
        {
            self.display(&aged);
            if !aged.transient() && !self.has_fire_history() {
                self.last_seen = None;
            }
        }
    }

    fn display(&mut self, sample: &Snapshot) {
        self.cracks = sample.cracks;
        self.forge = sample.forge;
        let crops = sample.crops;
        let grade = |v: f32| (v * 7.).floor() as i32;
        let scars = habitat::CoverScars::from_woodland(&sample.trees)
            .with_harvest_sites(&sample.trees, self.sites)
            .with_fire(self.fire.as_ref());
        // A replacement can keep exactly the same growth band. Rebuild its
        // geometry once, never for the seconds ticking off the planting offer.
        let form = |p: Planting| (p.seed, p.sown);
        self.rebuild |= self.crops.map(grade) != crops.map(grade)
            || self.plantings.map(form) != sample.plantings.map(form);
        if self.scars != scars {
            // A crop must stop looking pickable on the same observation as
            // the prompt changes. The tree crowns have their own update pass.
            self.rebuild |= self.fire.is_none() || self.scars.harvest_changed(&scars, self.sites);
            self.fire_cover.dirty();
        }
        self.plantings = sample.plantings;
        self.scars = scars;
        self.trees.clone_from(&sample.trees);
        self.crops = crops;
    }

    pub fn cover_due(&self) -> bool {
        self.rebuild || self.fire_cover.due(self.last_tick)
    }

    /// Fire damage can already invalidate other detail levels while the
    /// current one waits for its next scheduled refresh.
    pub fn cover_changed(&self) -> bool {
        self.rebuild || self.fire_cover.pending()
    }

    pub fn preparing_cover(&mut self) {
        self.rebuild = false;
        self.fire_cover.begin(self.last_tick);
    }

    pub fn tick(&mut self, ctx: &PitRoomContext, clock: &Clock) {
        // A newly resident room and its neighbors must see the same
        // head at their common corners even between authority samples.
        let quarter = (4. * clock.seconds) as u64;
        let t = quarter as f64 * 0.25;
        self.rebuild |= self.cutaway != clock.roots;
        self.cutaway = clock.roots;
        if self.last_tick == quarter {
            return;
        }
        if clock.epoch != 0 && self.last_tick / 4 != quarter / 4 {
            // Resident rooms can be visible across a doorway long before
            // the player subscribes. Only project the optical event here.
            let second = (quarter / 4) as u32;
            let scheduled = self
                .sites
                .tree
                .and_then(|tree| Flash::scheduled(ctx, tree, self.orchard_y, second));
            if let Some((event, flash)) = scheduled.filter(|(event, _)| *event > self.flash_epoch) {
                self.flash = Some(flash);
                self.flash_epoch = event;
            }
        }
        self.last_tick = quarter;
        self.field = living::water_field(ctx, t);
        let p = living::world(ctx, [0.; 2]);
        let runoff = living::runoff(ctx.seed, p, t);
        let humidity =
            ((0.24 + runoff.storage * 0.65 + runoff.melt * 0.09).clamp(0., 1.) * 8.).round() / 8.;
        // Herbaceous growth and surface colonies retain their local cycle.
        // Woodland cohort age instead follows the persistent scar below.
        let phase = (t / 480.
            + f64::from(game_sim::grid::unit(game_sim::grid::mix(
                ctx.seed, 1834, ctx.x, ctx.y,
            ))))
        .rem_euclid(1.);
        let age =
            ((0.64 - 0.31 * (phase * std::f64::consts::TAU).cos()) * 10.).round() as f32 / 10.;
        // Use the same quantized environment whenever a scar changes, so
        // an unrelated plant's guild and anatomy don't jump on fire updates.
        self.rebuild |= self.age != age || self.humidity != humidity;
        self.age = age;
        self.humidity = humidity;
    }

    pub fn apply(&self, root: &mut Root, season: Season, forest: bool) {
        let scar = self.scars.at([root.position[0], root.position[2]]);
        let age = if forest { self.stand_age } else { self.age };
        habitat::apply_ecology(root, season, forest, age, self.humidity, scar);
        // What dies back in winter leaves a few dead stalks.
        let wild = !root.state.cultivated && root.species.info().has(SpeciesInfo::DORMANT);
        let rank = game_sim::grid::unit(root.seed ^ 0x178);
        if season == Season::Winter && wild && rank < 0.4 {
            root.species = Species::DryStems;
            root.variant = (root.seed % u32::from(root.species.info().variants)) as u8;
            root.height = 0.2 + 0.6 * rank;
            root.state.maturity = 0.98;
            root.state.fruit = 0.;
        }
    }

    pub fn broken(&self, p: [f32; 2]) -> bool {
        self.cracks & (1u64 << living::ice_cell(p)) != 0
    }
}

/// The frozen surface can follow the regional field or the head of an
/// excavated pond. A dry activated post never supports ice.
pub(super) fn ice_solid(room: &RoomChunk, p: [f32; 2], seconds: f64) -> bool {
    !room.living.broken(p)
        && room.dry.local_level(p).map_or_else(
            || living::ice_thickness(&room.context, p, seconds) > 0.,
            |level| {
                level >= game_sim::mobpit::earth::BEDROCK
                    && living::IceSite::new(&room.context, p)
                        .fraction(living::ice_line(room.context.seed, seconds), level)
                        >= living::SOLID_COVER
            },
        )
}

/// Use the already streamed terrain when available. The broad regional
/// survey gives a conservative contact for a cold room beyond the window.
fn vortex_surface(
    seed: u32,
    rooms: &HashMap<(i32, i32), RoomChunk>,
    point: [f64; 2],
    seconds: f64,
) -> Contact {
    let (key, p) = storm_contact::owner(point);
    if let Some(room) = rooms.get(&key) {
        let bed = room.terrain.surface(p[0], p[1]).map_or(0., |s| s.0);
        let level = room.stage(p);
        let frozen = level - bed > 0.035 && ice_solid(room, p, seconds);
        return Contact::surface(bed, level, frozen);
    }
    let water = game_sim::mobpit::drainage::survey(seed, key, p[0], p[1]);
    let basin = game_sim::mobpit::drainage::BASIN;
    if water.depth <= 0. {
        return Contact::surface(0., basin.level(), false);
    }
    let ctx = PitRoomContext {
        seed,
        x: key.0,
        y: key.1,
    };
    let level = living::water_field(&ctx, (seconds * 4.).floor() * 0.25).at(living::uv(p));
    let bed = -basin.incision(water.depth);
    Contact::surface(bed, level, living::ice_thickness(&ctx, p, seconds) > 0.)
}

#[derive(Default)]
pub(super) struct Clock {
    pub seconds: f64,
    pub mode: u8,
    pub seasonal: bool,
    pub roots: bool,
    pub reduced: bool,
    pub travel: u8,
    pub feet: [f32; 3],
    pub airborne: bool,
    pub contact: u32,
    preview: f64,
    preview_origin: Option<[f64; 2]>,
    storm_at: Option<[f64; 2]>,
    vortex_contact: ContactHistory,
    target: f64,
    epoch: u32,
}

impl Clock {
    pub fn observe(&mut self, epoch: u32) {
        if epoch != 0 && epoch != self.epoch {
            self.epoch = epoch;
            self.target = f64::from(epoch);
            if (self.seconds - self.target).abs() > 2. {
                self.seconds = self.target;
                // worldInfo is sampled between observation and rendering. A
                // pre-correction eye would point the camera at another front.
                self.storm_at = None;
            }
        }
    }
    pub fn advance(&mut self, ms: f64) {
        let dt = ms.clamp(0., 500.) * 0.001;
        self.preview += dt;
        // Zero means the first authoritative sample is still in flight.
        // Never use the time since boot as the live world clock.
        if self.epoch == 0 {
            return;
        }
        self.target += dt;
        self.seconds += dt + (self.target - self.seconds - dt).clamp(-dt * 0.25, dt * 0.25);
    }
    pub fn configure(&mut self, mode: u8, seasonal: bool, roots: bool) {
        if self.mode != mode {
            self.preview = 0.;
            self.preview_origin = None;
            self.storm_at = None;
            self.vortex_contact.clear();
        }
        self.mode = mode;
        self.seasonal = seasonal;
        self.roots = roots;
    }
    pub fn storm(
        &mut self,
        room: &RoomChunk,
        listener: Vector3,
        rooms: &HashMap<(i32, i32), RoomChunk>,
    ) -> Option<environment::StormFrame> {
        if self.mode == 0 || (self.mode == 1 && self.epoch == 0) {
            return None;
        }
        let ctx = &room.context;
        let local = [listener.x as f32, -listener.z as f32];
        let observer = living::world(ctx, local);
        let seen = Front::at(ctx.seed, observer, self.seconds);
        let preview = self.mode == 2;
        let flip = |p: [f64; 2]| [p[0], -p[1]];
        let mut center = flip(seen.centre);
        let mut heading = flip(seen.heading);
        let mut vortex = flip(seen.vortex);
        let mut strength = seen.strength;
        let mut wind = seen.wind[0].hypot(seen.wind[1]);
        if preview {
            // A local demonstration moves past its starting point, even
            // when the observer overtakes it through the next room.
            let p = self
                .preview_origin
                .get_or_insert_with(|| living::world(ctx, [0.; 2]));
            let event = self.preview.rem_euclid(44.);
            heading = [0.960, -0.28];
            center = [
                p[0] + (event - 21.) * 4.,
                -p[1] - 21. - (event - 21.) * 1.16,
            ];
            vortex = [center[0], center[1] + (event * 0.56).cos() * 4.];
            strength = 1.;
            wind = 14.;
        }
        let range = (observer[0] - vortex[0]).hypot(observer[1] + vortex[1]);
        let seed = if preview {
            let p = self.preview_origin.unwrap_or(observer);
            let ((x, y), _) = storm_contact::owner(flip(p));
            game_sim::grid::mix(ctx.seed, 0x81ba_64c1, x, y)
        } else {
            seen.id
        };
        let time = if preview { self.preview } else { self.seconds };
        let mut contact = None;
        let tornado = if range < 142. && !self.reduced {
            let mut ground = ContactGrid::survey(vortex, 9.8, |point| {
                vortex_surface(ctx.seed, rooms, point, self.seconds)
            });
            let core = self
                .vortex_contact
                .sample(seed, vortex, time, ground.core());
            ground.settle(core);
            contact = Some(ground);
            Some(VortexState {
                center: vortex.into(),
                ground_y: f64::from(core.height),
                wind: 54.,
                radius: 9.8,
                moisture: 0.86,
                time,
                cloud_base: 63.,
                lean: [6.3, -3.4].into(),
                sway: 1.7,
                phase: seed_phase(seed),
                dust: 0.67,
                tip: 0.,
            })
        } else {
            self.vortex_contact.clear();
            None
        };
        self.storm_at = tornado.map(|_| [vortex[0], -vortex[1]]);
        let flash = if preview {
            let target = room.living.sites.tree.unwrap_or([6., 8.]);
            let [x, y] = living::world(ctx, target);
            let age = (self.preview + 5.).rem_euclid(8.);
            (age < 2.4).then(|| Flash {
                elevation: f64::from(if room.living.sites.tree.is_some() {
                    room.living.orchard_y
                } else {
                    room.terrain
                        .surface(target[0], target[1])
                        .map_or(0., |p| p.0)
                }),
                source: Strike {
                    id: ((self.preview + 5.) / 8.) as u32 + 1,
                    time: self.seconds - age,
                    ground: [x, -y].into(),
                    cloud: [x - 17., 72., -y + 9.].into(),
                    strength: 1.,
                },
            })
        } else {
            Flash::visible(
                rooms
                    .values()
                    .filter(|r| r.landscape.is_some())
                    .filter_map(|r| r.living.flash),
                observer,
                self.seconds,
            )
        };
        Some(environment::StormFrame {
            front: center,
            live_temperature: !preview,
            heading,
            wind_direction: if preview {
                heading[0].atan2(-heading[1]).to_degrees()
            } else {
                f64::from(seen.wind[0])
                    .atan2(f64::from(seen.wind[1]))
                    .to_degrees()
            },
            width: seen.width,
            strength,
            rain: 1.,
            wind: wind.min(crate::exposure::WIND_LIMIT),
            tornado,
            tornado_seed: seed,
            contact,
            strike: flash.map(|f| f.source),
            strike_ground_y: flash.map_or(0., |f| f.elevation),
            elapsed: self.seconds,
        })
    }

    pub fn submerged(
        &self,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        origin: (u32, i32, i32),
        eye: Vector3,
    ) -> Option<environment::UnderwaterFrame> {
        if eye.y > 0.22 {
            return None;
        }
        let [dx, dy] = [eye.x, -eye.z].map(|n| ((n + 20.) / 40.).floor() as i32);
        let room = rooms.get(&(origin.1 + dx, origin.2 + dy))?;
        let p = [
            eye.x as f32 - dx as f32 * ROOM_SIZE,
            -eye.z as f32 - dy as f32 * ROOM_SIZE,
        ];
        let bed = room.living.support(&room.terrain, p[0], p[1])?;
        let ctx = &room.context;
        if room.dry.below_pool(p, eye.y as f32) {
            return None;
        }
        let contact = living::WaterContact::at_level(
            ctx,
            room.living.field,
            self.seconds,
            p,
            room.living.broken(p),
            room.dry.local_level(p),
        );
        if bed >= contact.level || (eye.y as f32) < bed - 0.25 {
            return None;
        }
        let sky = living::cold(ctx.seed, living::world(ctx, p), self.seconds);
        let water = game_sim::mobpit::drainage::survey(ctx.seed, (ctx.x, ctx.y), p[0], p[1]);
        Some(environment::UnderwaterFrame {
            level: contact.level,
            datum: contact.level,
            phase: crate::hydrology::phase(ctx, p[0], p[1]).map(|v| v * ROOM_SIZE),
            bed,
            clarity: (0.54 + 0.41 * water.sea - 0.24 * water.flow).clamp(0.12, 1.),
            temperature: 1. - sky,
            sea: water.sea,
            flow: [contact.velocity[0], -contact.velocity[1]],
            reduced_motion: self.reduced,
        })
    }
}

struct House {
    point: [f32; 2],
    owner: [i32; 2],
    distance: f32,
}

/// A design change rebuilds the streamed rooms over several frames. The
/// player's room must have its own new landscape before a neighbour (or a
/// cached offshore result) can be offered as a permanent bearing.
fn showing_design(room: &RoomChunk) -> bool {
    !room.refresh
        && room.landscape.is_some()
        && room.settlement.as_ref().is_some_and(|plan| plan.authored)
}

/// Prefer the player's own room. If it has no dry foundation, point
/// towards a nearby instance of the active design in a streamed room.
/// Subtract integer room indices before converting to local metres.
fn nearest_home(
    room: &RoomChunk,
    rooms: &HashMap<(i32, i32), RoomChunk>,
    [x, y]: [f32; 2],
    authored: bool,
) -> Option<House> {
    let here = [room.context.x, room.context.y];
    let mut nearest: Option<House> = None;
    for (&(rx, ry), other) in rooms {
        let owner = [rx, ry];
        if owner != here && (!authored || !showing_design(other)) {
            continue;
        }
        let Some(plan) = other.settlement.as_ref().filter(|s| s.authored == authored) else {
            continue;
        };
        for [u, v] in plan.homes(&other.layout) {
            let point = [
                u + (rx - here[0]) as f32 * ROOM_SIZE,
                v + (ry - here[1]) as f32 * ROOM_SIZE,
            ];
            let distance = (point[0] - x).powi(2) + (point[1] - y).powi(2);
            if nearest.as_ref().is_none_or(|old| {
                (owner != here, distance, owner) < (old.owner != here, old.distance, old.owner)
            }) {
                nearest = Some(House {
                    point,
                    owner,
                    distance,
                });
            }
        }
    }
    nearest
}

/// Search only the occupied authored room, once per renderer tick. Actual
/// resident settlements take priority, and their normal streaming work can
/// satisfy a pending search before it needs to generate another tile.
pub(super) fn advance_home_search(
    rooms: &mut HashMap<(i32, i32), RoomChunk>,
    focus: (i32, i32),
    design: bool,
) -> bool {
    if !design {
        return false;
    }
    let Some(room) = rooms.get(&focus) else {
        return false;
    };
    if !showing_design(room)
        || room.living.home_search.done(&room.context)
        || nearest_home(room, rooms, [0.; 2], true).is_some()
    {
        return false;
    }
    rooms
        .get_mut(&focus)
        .is_some_and(|room| room.living.home_search.advance(&room.context))
}

/// Restrict the bearing to the same local range as visible fire. A
/// neighbouring fire remains findable across a floating-origin change.
fn nearest_fire(
    here: &PitRoomContext,
    rooms: &HashMap<(i32, i32), RoomChunk>,
    [x, y]: [f32; 2],
) -> Option<[f32; 2]> {
    rooms
        .iter()
        .flat_map(|(&(rx, ry), room)| {
            let dx = (rx - here.x) as f32 * ROOM_SIZE;
            let dy = (ry - here.y) as f32 * ROOM_SIZE;
            wildfire::survey(room).filter_map(move |(_, site, scar)| {
                let [u, v] = site.point;
                if scar.heat <= 0.18 {
                    return None;
                }
                let point = [u + dx, v + dy];
                let d2 = (point[0] - x).powi(2) + (point[1] - y).powi(2);
                (d2 <= 52. * 52.).then_some((d2, point))
            })
        })
        .min_by(|(a, p), (b, q)| {
            a.total_cmp(b)
                .then(p[0].total_cmp(&q[0]))
                .then(p[1].total_cmp(&q[1]))
        })
        .map(|(_, point)| point)
}

#[derive(serde::Serialize)]
struct BedInfo {
    plot: usize,
    within: bool,
    name: &'static str,
    remaining: u8,
    seconds: u32,
}

/// Flat, read-only view consumed by the expedition HUD. Serialize from the
/// typed fields directly on each observation, without allocating a JSON DOM.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ExpeditionInfo {
    action: String,
    mode: u8,
    depth: f32,
    submerged: f32,
    storm: Option<[f64; 2]>,
    wildfire: Option<[f32; 2]>,
    deep: Option<[f32; 2]>,
    level: f32,
    garden: Option<[f32; 2]>,
    smithy: Option<[f32; 2]>,
    tree: Option<[f32; 2]>,
    orchard: Option<&'static str>,
    fall: Option<[f32; 2]>,
    cascade: Option<[f32; 2]>,
    home: Option<[f32; 2]>,
    home_room: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    home_search: Option<bool>,
    design: bool,
    local_home: bool,
    plots: [f32; 4],
    varieties: [u8; 3],
    bed: Option<BedInfo>,
    broken: u32,
    heat: f32,
    smithing: bool,
    elapsed: f32,
    vent: Option<[f32; 2]>,
    metal: f32,
    stage: u8,
    fire: f32,
    storms: u8,
    rain: f32,
    next: f64,
    snow: f32,
    melt: f32,
    overflow: f32,
    cold: f32,
    epoch: f64,
    wind: [f32; 2],
    year: f32,
    vortex: [f64; 2],
    danger_radius: f64,
    struck: u32,
    scorched: usize,
    airborne: usize,
}

impl Clock {
    pub fn info(
        &self,
        room: &RoomChunk,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        design: bool,
    ) -> String {
        let ctx = &room.context;
        let [x, y, z] = self.feet;
        let p = [x, y];
        let global = living::world(ctx, p);
        let front = Front::at(ctx.seed, global, self.seconds);
        let r = &room.living;
        let sites = &r.sites;
        // Boarding uses the same contact as the next predicted step.
        // The presentation clock can be ahead during a first observation.
        let contact = (self.contact != 0).then(|| living::WaterContact::decode(self.contact));
        let stage = room.dry.level_at_feet(
            p,
            z,
            contact.map_or_else(|| r.field.at(living::uv(p)), |c| c.level),
        );
        let bed = r.support(&room.terrain, x, y);
        let depth = bed.map_or(0., |h| (stage - h).max(0.));
        let cold = living::cold(ctx.seed, global, self.seconds);
        let hydro = living::runoff(ctx.seed, global, self.seconds);
        let scar = r.site_scar(p);
        let plot = sites.plot(p);
        let is_tree = sites.tree.is_some_and(|q| (q[0] - x).hypot(q[1] - y) < 2.);
        // Show the authority's published damage first. The exposure hint
        // describes local weather. Private fuel mass and water applied by
        // other players are deliberately excluded from this forecast.
        let orchard = sites.tree.map(|point| {
            use distributed_game_world::ecology::woodland::FuelBlock;
            let scar = r.site_scar(point);
            if scar.heat > 0.18 {
                return "burning";
            }
            if scar.harvest_blocked() {
                return "regrowing";
            }
            let moisture = wildfire::fuel(room)
                .sample_at(point)
                .map_or_else(|| living::fuel_moisture(room.layout.biome), |p| p.moisture);
            match living::fuel_weather(ctx, point, self.seconds).ignition_block(moisture, moisture)
            {
                Some(FuelBlock::SnowCover) => "snow cover",
                Some(FuelBlock::Rain) => "heavy rain",
                Some(FuelBlock::WetFuel) => "wet bark",
                None if scar.char > 0. => "scorched bark",
                None => "low moisture",
            }
        });
        let mut bed_info = None;
        let action = if self.travel == living::DIVE {
            "Release X to surface".to_owned()
        } else if self.travel == living::ICE {
            "E  Break the ice".to_owned()
        } else if self.travel == living::BOAT {
            "F  Leave skiff".to_owned()
        } else if depth >= living::EMBARK_DEPTH {
            if contact.is_none() {
                ""
            } else if contact.is_some_and(|c| c.solid) {
                "Ice at the waterline"
            } else if r
                .skiff
                .launch(p, stage, |u, v| r.support(&room.terrain, u, v))
                .is_none()
            {
                "Move into open water to board"
            } else if depth > living::DIVE_DEPTH {
                "X  Dive    F  Board skiff"
            } else {
                "F  Board skiff"
            }
            .to_owned()
        } else if r.fire.as_ref().map_or_else(
            || Scar::can_douse(&r.trees, living::uv(p), living::DOUSE_REACH / ROOM_SIZE),
            |view| view.can_douse(living::uv(p), living::DOUSE_REACH / ROOM_SIZE),
        ) {
            "F  Douse fire".to_owned()
        } else if sites.workshop(p) {
            let progress =
                |duration: f32| (r.forge.elapsed / duration * 100.).clamp(0., 99.) as u32;
            match r.forge.stage {
                0 => "F  Light furnace".to_owned(),
                1 if r.forge.liquid < 0.45 => "Melting steel".to_owned(),
                1 => "F  Pour steel".to_owned(),
                2 if r.forge.elapsed < Workshop::POUR_SECONDS => {
                    format!("Pouring steel · {}%", progress(Workshop::POUR_SECONDS))
                }
                2 if r.forge.liquid > 0.2 => "Billet cooling".to_owned(),
                2 => "F  Forge fins".to_owned(),
                3 if r.forge.elapsed < Workshop::FORGE_SECONDS => {
                    format!("Forging fins · {}%", progress(Workshop::FORGE_SECONDS))
                }
                3 => "F  Weld seams".to_owned(),
                4 if r.forge.elapsed < Workshop::WELD_SECONDS => {
                    format!("Welding seams · {}%", progress(Workshop::WELD_SECONDS))
                }
                4 => "F  Launch rocket".to_owned(),
                _ => "Launch pad cooling".to_owned(),
            }
        } else if let Some(i) = if is_tree { Some(3) } else { plot } {
            let name = sites.garden.filter(|_| i != 3).map_or("figs", |g| {
                habitat::garden_plot_name(&g, i, r.plantings[i].seed)
            });
            let site = if is_tree {
                sites.tree
            } else {
                sites.garden.map(|g| g.plot(i))
            };
            let site_scar = site
                .map(|position| r.site_scar(position))
                .unwrap_or_default();
            if i < 3 && !site_scar.harvest_blocked() {
                bed_info = Some(BedInfo {
                    plot: i,
                    name,
                    remaining: r.plantings[i].remaining,
                    seconds: living::REGROW[i],
                    within: self.travel == living::FOOT
                        && !self.airborne
                        && sites.garden.is_some_and(|g| g.contains(x, y)),
                });
            }
            if site_scar.harvest_blocked() {
                format!("{} recovering", name)
            } else if r.crops[i] < 1. {
                let seconds = if i == 3 {
                    living::FRUIT_TIME
                } else {
                    living::REGROW[i]
                };
                format!(
                    "{} growing · {:.0}s",
                    name,
                    (1. - r.crops[i]) * seconds as f32
                )
            } else {
                format!("F  Harvest {name}")
            }
        } else {
            String::new()
        };
        let fall = room.waterfall.as_ref().and_then(cascade::RoomCascade::site);
        let flow = room
            .waterfall
            .as_ref()
            .and_then(cascade::RoomCascade::conditions);
        let pending_design = design && !showing_design(room);
        let home = if pending_design {
            None
        } else {
            nearest_home(room, rooms, p, design).or_else(|| {
                if !design {
                    return None;
                }
                let site = r.home_search.result(ctx)?;
                let point = site.relative_to(ctx);
                Some(House {
                    point,
                    owner: site.owner,
                    distance: (point[0] - x).powi(2) + (point[1] - y).powi(2),
                })
            })
        };
        let home_search = design && home.is_none() && (pending_design || !r.home_search.done(ctx));
        // Only survey when a player enters. The static low-water mark
        // uses the same bed and collision exclusions as the atlas.
        let dive = r
            .dive
            .get_or_init(|| game_sim::mobpit::dive_site(&room.layout, &room.terrain, sites));
        let origin = living::world(ctx, [0.; 2]);
        let storm = self.storm_at.map(|s| [s[0] - origin[0], s[1] - origin[1]]);
        serde_json::to_string(&ExpeditionInfo {
            action,
            mode: self.travel,
            depth,
            submerged: (stage
                - z
                - if self.travel == living::DIVE {
                    0.72
                } else {
                    1.6
                })
            .max(0.),
            storm,
            wildfire: nearest_fire(ctx, rooms, p),
            deep: *dive,
            level: stage,
            garden: sites.garden.map(|site| site.center),
            smithy: sites.smithy,
            tree: sites.tree,
            orchard,
            fall,
            cascade: flow,
            home: home.as_ref().map(|h| h.point),
            home_room: home.as_ref().map(|h| h.owner),
            home_search: home_search.then_some(true),
            design,
            local_home: home.is_some_and(|h| h.owner == [ctx.x, ctx.y]),
            plots: r.crops,
            varieties: r.plantings.map(|p| p.seed),
            bed: bed_info,
            broken: r.cracks.count_ones(),
            heat: r.forge.heat,
            smithing: sites.workshop(p),
            elapsed: r.forge.elapsed,
            vent: room.avalanche.as_ref().map(|v| v.center),
            metal: r.forge.liquid,
            stage: r.forge.stage,
            fire: scar.heat,
            storms: self.mode,
            rain: front.rain,
            next: front.peak_in(),
            snow: hydro.snow,
            melt: hydro.melt,
            overflow: hydro.overflow,
            cold,
            epoch: self.seconds,
            wind: front.wind,
            year: living::year(ctx.seed, self.seconds),
            vortex: [front.vortex[0] - global[0], front.vortex[1] - global[1]],
            danger_radius: living::VORTEX_HARM_RADIUS,
            struck: r.strike,
            scorched: r
                .trees
                .bytes()
                .filter(|b| Scar::decode(*b).char > 0.)
                .count(),
            airborne: r.airborne.live(self.seconds).count(),
        })
        .expect("fixed fields of an expedition observation")
    }
}

#[derive(serde::Serialize)]
struct ChartTile {
    x: i32,
    y: i32,
    levels: [f32; 4],
    ice: String,
    tree: Option<[f32; 2]>,
    garden: Option<[f32; 2]>,
    smithy: Option<[f32; 2]>,
    fall: Option<[f32; 2]>,
    vent: Option<[f32; 2]>,
    /// Disturbed post indices and signed metres removed. Negative values
    /// mark sealed vertices that cannot carry water or ice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    earth: Vec<(usize, f32)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pools: Vec<(usize, Option<f32>)>,
    /// Solid rock intervals in each supported quad. Use the same
    /// absolute elevations as the visible mesh and the movement boxes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    roofs: Vec<(usize, f32, f32)>,
    /// Sparse local anchors with three-bit heat and damage as seen in play.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    burns: Vec<([f32; 2], u8, u8)>,
}

impl Clock {
    /// A background map refresh uses only the active terrain window. It
    /// neither wakes neighbours nor resubmits their 3D surface meshes.
    pub fn chart(&self, rooms: &HashMap<(i32, i32), RoomChunk>) -> String {
        let mut tiles = Vec::with_capacity(rooms.len());
        for (&(x, y), room) in rooms {
            let life = &room.living;
            let ice = (0..living::ICE_RES.pow(2))
                .map(|i| {
                    let p = living::ice_center(i);
                    let solid = ice_solid(room, p, self.seconds);
                    if solid {
                        '1'
                    } else {
                        '0'
                    }
                })
                .collect();
            tiles.push(ChartTile {
                x,
                y,
                levels: life.field.0,
                ice,
                tree: life.sites.tree,
                garden: life.sites.garden.map(|g| g.center),
                smithy: life.sites.smithy,
                fall: room.waterfall.as_ref().and_then(cascade::RoomCascade::site),
                vent: room.avalanche.as_ref().map(|v| v.center),
                pools: room.dry.pools().posts().collect(),
                earth: room
                    .cuts
                    .posts()
                    .map(|(i, _, depth)| (i, if room.dry.sealed(i) { -depth } else { depth }))
                    .collect(),
                roofs: room
                    .cuts
                    .roofs(&room.terrain.heights)
                    .into_iter()
                    .map(|roof| (roof.post, roof.base, roof.top))
                    .collect(),
                burns: wildfire::survey(room)
                    .map(|(_, site, scar)| {
                        (
                            site.point,
                            (scar.heat * 7.).round() as u8,
                            (scar.char * 7.).round() as u8,
                        )
                    })
                    .collect(),
            });
        }
        tiles.sort_unstable_by_key(|r| (r.x, r.y));
        serde_json::to_string(&tiles).expect("finite chart survey")
    }
}
