//! A contact samples the same stage and highest standable support as movement.
//! A missing support stays dry even if the surrounding terrain is submerged.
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
    use distributed_game_world::water::interaction::{Priority, Walker, WalkerSample};
    use game_sim::mobpit::{
        living::{self, Sites},
        pit_room, terrain, PitRoomContext, Platform, RoomTerrain, SkiffClearance, DEFAULT_SEED,
        TERRAIN_HOLE,
    };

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
        for step in 0..16 {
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
        assert!(events >= 2);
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
                    time: (side * 20 + step) as f32 * 0.06,
                    priority: Priority::Local,
                };
                if let Some(event) = swimmer.stroke(sample, phase_period) {
                    assert_eq!(event.silt, 0.);
                    *event_count += 1;
                }
            }
        }
        assert!(events.iter().all(|&n| n >= 2), "{events:?}");
    }
}
