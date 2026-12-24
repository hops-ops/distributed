//! Local dry fire support for the legacy room stream.
use distributed_game_world::{combustion::fireline::SAMPLES, ecology::WaterField};
use game_sim::mobpit::living;

const EMPTY: f32 = f32::NEG_INFINITY;

pub(crate) fn bed(
    survey: &living::FuelSurvey,
    index: usize,
    field: WaterField,
    paved: impl Fn([f32; 2]) -> bool,
    _open: u8,
) -> [f32; SAMPLES] {
    std::array::from_fn(|i| {
        survey
            .sample(index, i)
            .filter(|site| site.dry_at(field) && !preview_paving(site.point, &paved))
            .map_or(EMPTY, |site| site.elevation)
    })
}

fn preview_paving([x, y]: [f32; 2], paved: &impl Fn([f32; 2]) -> bool) -> bool {
    // An authored facade preview can add paving to the canonical survey.
    [-0.25, 0.25]
        .into_iter()
        .any(|dy| [-0.25, 0.25].into_iter().any(|dx| paved([x + dx, y + dy])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::ecology::woodland::CELLS;
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};

    #[test]
    fn legacy_bed_uses_the_same_dry_support_and_respects_added_preview_paving() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 2,
            y: -7,
        };
        let layout = pit_room(&ctx);
        let field = terrain(&ctx);
        let sites = living::Sites::new(&ctx, &layout, &field);
        let survey = living::FuelSurvey::from_terrain(&ctx, &layout, sites, &field, None);
        let water = WaterField([-0.03; 4]);
        let mut dry = 0;
        for index in 0..CELLS {
            let visible = bed(&survey, index, water, |_| false, layout.open);
            for (local, height) in visible.into_iter().enumerate() {
                let site = survey.sample(index, local).filter(|s| s.dry_at(water));
                assert_eq!(height, site.map_or(EMPTY, |s| s.elevation));
                if let Some(site) = site {
                    dry += 1;
                    let point = site.point.map(|v| v - 0.25);
                    assert_eq!(
                        bed(&survey, index, water, |p| p == point, layout.open)[local],
                        EMPTY
                    );
                }
            }
        }
        assert!(dry > 20);
    }
}
