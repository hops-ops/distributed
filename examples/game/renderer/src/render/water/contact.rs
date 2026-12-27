//! A contact samples the same stage and highest standable support as movement.
//! A missing support stays dry even if the surrounding terrain is submerged.
use distributed_game_world::water::interaction::{Impact, Impacts, Walker, WalkerSample};

/// Priority replacement can leave gaps in the ring. Keep shader accumulation
/// order, using the same age interval as the CPU ripple evaluator.
pub(super) fn live_impacts(impacts: &Impacts, time: f32) -> impl Iterator<Item = (f32, &Impact)> {
    impacts.events().iter().filter_map(move |event| {
        let age = time - event.born;
        (event.strength > 0. && (0. ..3.2).contains(&age)).then_some((age, event))
    })
}

/// Actor positions follow elapsed time. The wave and spray solvers integrate
/// smaller, bounded steps. Crossing a room must not slow down a player's gait.
#[derive(Default)]
pub(super) struct ContactClock(f64);

impl ContactClock {
    pub fn advance(&mut self, elapsed_ms: f64) {
        // Long suspensions expire all contacts. No missed steps are replayed.
        if elapsed_ms.is_finite() {
            self.0 += elapsed_ms.clamp(0., 1_500.) * 0.001;
        }
    }

    pub fn now(&self) -> f32 {
        self.0 as f32
    }

    pub fn observe(
        &self,
        walker: &mut Walker,
        mut sample: WalkerSample,
        period: f32,
        swimming: bool,
    ) -> Option<Impact> {
        let wave_time = sample.time;
        sample.time = self.now();
        let mut event = if swimming {
            walker.stroke(sample, period)
        } else {
            walker.observe(sample, period)
        }?;
        // Ripple history, spray and foam read the wave clock. Keep new
        // impacts at age zero even when the two clocks are far apart.
        event.born = wave_time;
        Some(event)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GroundWater {
    pub level: f32,
    pub bed: Option<f32>,
}

impl GroundWater {
    pub fn depth(self) -> f32 {
        self.bed.map_or(-3., |bed| self.level - bed)
    }

    pub fn lift(self, feet: f32) -> f32 {
        (feet - self.bed.unwrap_or(0.)).max(0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::water::interaction::Priority;
    use game_sim::mobpit::{
        living::{self, Sites},
        pit_room, terrain, PitRoomContext, Platform, RoomTerrain, SkiffClearance, DEFAULT_SEED,
        TERRAIN_HOLE,
    };

    #[test]
    fn only_live_impacts_reach_the_surface_in_ring_order() {
        let mut impacts = Impacts::default();
        assert_eq!(live_impacts(&impacts, 0.).count(), 0);
        for (born, strength) in [(3.2, 1.), (0., 1.), (4., 1.), (2., 0.), (1.2, 2.)] {
            impacts.push(Impact {
                born,
                strength,
                ..Impact::default()
            });
        }
        let live: Vec<_> = live_impacts(&impacts, 3.2)
            .map(|(age, e)| (age, e.strength))
            .collect();
        assert_eq!(live, [(0., 1.), (2., 2.)]);
        assert_eq!(live_impacts(&impacts, 8.).count(), 0);
    }

    #[test]
    fn a_slow_frame_preserves_water_cadence_and_starts_fresh_ripples() {
        for (swim, expected) in [(false, 21..=24), (true, 8..=10)] {
            let mut clock = ContactClock::default();
            let mut walker = Walker::default();
            let mut hits = Vec::new();
            for i in 0..=90 {
                // 45 metres in 9 s at 10 fps. The visual simulation only
                // advances by 4.5 s in this time.
                let frame = i as f32;
                let sample = WalkerSample {
                    position: [frame * 0.5, 0.],
                    depth: if swim { 1.4 } else { 0.28 },
                    lift: 0.,
                    radius: 0.34,
                    time: frame * 0.05,
                    priority: Priority::Local,
                };
                if let Some(event) = clock.observe(&mut walker, sample, 1280., swim) {
                    assert_eq!(event.born, sample.time);
                    assert!((event.velocity[0] - 5.).abs() < 0.001);
                    hits.push(clock.now());
                }
                clock.advance(100.);
            }
            assert!(expected.contains(&hits.len()), "{swim:?} {hits:?}");
            assert!(hits
                .windows(2)
                .all(|p| p[1] - p[0] >= if swim { 0.92 } else { 1. / 3.2 }));
            clock.advance(60_000.);
            assert!(clock
                .observe(
                    &mut walker,
                    WalkerSample {
                        position: [45.1, 0.],
                        depth: 0.3,
                        lift: 0.,
                        radius: 0.34,
                        time: 4.55,
                        priority: Priority::Local,
                    },
                    1280.,
                    swim
                )
                .is_none());
        }
    }

    #[test]
    fn raised_dry_support_blocks_splashes_and_wet_support_preserves_them() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 6,
            y: 8,
        };
        let mut layout = pit_room(&ctx);
        layout.platforms = vec![Platform {
            x0: -2.,
            y0: -2.,
            x1: 0.,
            y1: 2.,
            height: 0.1,
        }];
        layout.ramps.clear();
        let support = SkiffClearance::new(ctx, &layout, &Sites::default());
        let mut bed = RoomTerrain {
            min_x: -3.,
            min_y: -3.,
            cell: 0.5,
            nx: 13,
            ny: 13,
            heights: vec![-1.; 169],
        };
        let level = -0.48;
        let contact = |x, y, terrain: &RoomTerrain| GroundWater {
            level,
            bed: support.support(terrain, x, y),
        };
        let mut walker = Walker::default();
        let mut events = 0;
        let mut t = 0;
        // Every point over the dry raised platform has a submerged terrain
        // triangle. The higher solid surface must nevertheless remain dry.
        for step in 0..8 {
            let at = [-1.8 + step as f32 * 0.12, 0.];
            let water = contact(at[0], at[1], &bed);
            assert_eq!(water.bed, Some(0.1));
            assert!(water.depth() < 0.);
            assert_eq!(water.lift(0.1), 0.);
            let sample = WalkerSample {
                position: at,
                depth: water.depth(),
                lift: water.lift(0.1),
                radius: 0.34,
                time: t as f32 * 0.06,
                priority: Priority::Local,
            };
            assert!(walker.observe(sample, 1280.).is_none());
            t += 1;
        }
        // Enter an adjacent wet bed gradually, with the same contact history.
        for step in 0..22 {
            let at = [-0.95 + step as f32 * 0.12, 0.];
            let water = contact(at[0], at[1], &bed);
            let sample = WalkerSample {
                position: at,
                depth: water.depth(),
                lift: water.lift(water.bed.unwrap()),
                radius: 0.34,
                time: t as f32 * 0.06,
                priority: Priority::Local,
            };
            if walker.observe(sample, 1280.).is_some() {
                events += 1;
            }
            t += 1;
        }
        assert_eq!(events, 2);
        bed.heights.fill(TERRAIN_HOLE);
        assert!(contact(1., 0., &bed).depth() < 0.);
        assert_eq!(contact(-1., 0., &bed).bed, Some(0.1));
    }

    #[test]
    fn swimming_contact_survives_the_deep_gate_on_both_owners() {
        let mut swimmer = Walker::default();
        let seconds = 1_798_011_322.;
        let mut events = [0; 2];
        let phase_period = 1280.;
        for (side, event_count) in events.iter_mut().enumerate() {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x: 6,
                y: 8 + side as i32,
            };
            let layout = pit_room(&ctx);
            let bed = terrain(&ctx);
            let support = SkiffClearance::new(ctx, &layout, &Sites::default());
            let field = living::water_field(&ctx, seconds);
            for step in 0..20 {
                let y = if side == 0 {
                    18. + step as f32 * 0.1
                } else {
                    -20. + step as f32 * 0.1
                };
                let water = GroundWater {
                    level: field.at(living::uv([0., y])),
                    bed: support.support(&bed, 0., y),
                };
                assert!(water.depth() > living::SWIM_DEPTH);
                let sample = WalkerSample {
                    position: [260., 40. * ctx.y as f32 + y + 20.],
                    depth: water.depth(),
                    lift: water.lift(water.level - living::SWIM_DRAFT),
                    radius: 0.34,
                    time: (side * 20 + step) as f32 * 0.07,
                    priority: Priority::Local,
                };
                if let Some(event) = swimmer.stroke(sample, phase_period) {
                    assert_eq!(event.silt, 0.);
                    *event_count += 1;
                }
            }
        }
        assert_eq!(events, [1, 1]);
    }
}
