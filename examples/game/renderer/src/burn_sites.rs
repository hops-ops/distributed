//! Dry grass support within each coarse fire cell.
use distributed_game_world::{
    combustion::fireline::{SAMPLES, SIDE},
    ecology::{woodland::GRID, WaterField},
};
use game_sim::{
    arena::HALF,
    mobpit::{living, DOORWAYS, DOOR_HALF, ROOM_SIZE},
};

const STRIDE: usize = GRID * SIDE;
const STEP: f32 = ROOM_SIZE / STRIDE as f32;
const EMPTY: f32 = f32::NEG_INFINITY;
// Stand::survey reaches zero grass cover at this squared grade.
const MAX_GRADE: f32 = 1.95;

pub(crate) fn bed(
    survey: &living::FuelSurvey,
    index: usize,
    field: WaterField,
    paved: impl Fn([f32; 2]) -> bool,
    open: u8,
) -> [f32; SAMPLES] {
    let Some(samples) = survey.support_samples(index) else {
        return [EMPTY; SAMPLES];
    };
    let origin = [(index % GRID * SIDE) as i32, (index / GRID * SIDE) as i32];
    std::array::from_fn(|i| {
        let height = samples[i];
        if !height.is_finite() {
            return EMPTY;
        }
        let [x, y] = [origin[0] + (i % SIDE) as i32, origin[1] + (i / SIDE) as i32];
        let point = [x, y].map(|n| (n as f32 + 0.5) * STEP - HALF);
        if height <= field.at(living::uv(point)) + 0.02
            || walled(point, open)
            || paving_in_square(point, &paved)
        {
            return EMPTY;
        }

        let grade = |neighbors: [[i32; 2]; 2]| {
            neighbors
                .into_iter()
                .filter_map(|[col, row]| support_at(survey, col, row))
                .map(|h| (h - height).abs() / STEP)
                .fold(0., f32::max)
        };
        let dx = grade([[x - 1, y], [x + 1, y]]);
        let dy = grade([[x, y - 1], [x, y + 1]]);
        if dx * dx + dy * dy >= MAX_GRADE {
            return EMPTY;
        }
        height
    })
}

fn support_at(survey: &living::FuelSurvey, col: i32, row: i32) -> Option<f32> {
    let inside = 0..STRIDE as i32;
    if !inside.contains(&col) || !inside.contains(&row) {
        return None;
    }
    let (col, row) = (col as usize, row as usize);
    let samples = survey.support_samples(row / SIDE * GRID + col / SIDE)?;
    let height = samples[row % SIDE * SIDE + col % SIDE];
    height.is_finite().then_some(height)
}

fn walled([x, y]: [f32; 2], open: u8) -> bool {
    let edge = HALF - STEP * 0.5;
    // The corner posts stay when both adjacent sides are open.
    if x.abs() >= edge && y.abs() >= edge {
        return true;
    }
    DOORWAYS.iter().any(|&(bit, (dx, dy))| {
        let facing = x * dx as f32 + y * dy as f32;
        let along = x * dy as f32 + y * dx as f32;
        open & bit == 0 && facing >= edge && along.abs() + STEP * 0.5 > DOOR_HALF
    })
}

fn paving_in_square([x, y]: [f32; 2], paved: &impl Fn([f32; 2]) -> bool) -> bool {
    // The paving grid resolves half-metre tiles. Inspect each quarter of the
    // support square so a narrow path can't slip between the sample centres.
    let quarter = STEP * 0.25;
    [-quarter, quarter].into_iter().any(|dy| {
        [-quarter, quarter]
            .into_iter()
            .any(|dx| paved([x + dx, y + dy]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, Obstacle, PitRoomContext, DEFAULT_SEED};

    const DRY: WaterField = WaterField([-0.2; 4]);

    fn survey(ground: impl Fn(f32, f32) -> f32, obstacles: Vec<Obstacle>) -> living::FuelSurvey {
        let context = PitRoomContext {
            seed: DEFAULT_SEED,
            ..Default::default()
        };
        let mut layout = pit_room(&context);
        layout.obstacles = obstacles;
        layout.holes.clear();
        layout.platforms.clear();
        layout.ramps.clear();
        living::FuelSurvey::new(&context, &layout, living::Sites::default(), |x, y| {
            Some(ground(x, y))
        })
    }

    #[test]
    fn support_uses_row_major_local_axes_and_excludes_inundation() {
        let survey = survey(|x, y| 0.2 + 0.04 * x + 0.08 * y, vec![]);
        let index = 5 * GRID + 5;
        let heights = bed(&survey, index, WaterField([0.33; 4]), |_| false, 0);
        assert_eq!(heights[0], EMPTY);
        assert_eq!(heights[1], EMPTY);
        assert_eq!(heights[4], EMPTY);
        assert!(heights[3].is_finite());
        assert!(heights[8] > heights[3]);
        assert_eq!(
            bed(&survey, GRID * GRID, DRY, |_| false, 0),
            [EMPTY; SAMPLES]
        );
    }

    #[test]
    fn obstacles_paving_and_cliffs_interrupt_dry_support() {
        let survey = survey(
            |x, _| if x < 4. { 0.2 } else { 2. },
            vec![Obstacle {
                x: 1.5,
                y: 0.5,
                r: 0.2,
                look: 4,
            }],
        );
        let index = 5 * GRID + 5;
        let paved = |[x, _]: [f32; 2]| (2. ..2.5).contains(&x);
        let heights = bed(&survey, index, DRY, paved, 0);
        assert_eq!(&heights[..4], &[0.2, EMPTY, EMPTY, EMPTY]);
        assert_eq!(&heights[4..8], &[0.2, 0.2, EMPTY, EMPTY]);
        let right = bed(&survey, index + 1, DRY, paved, 0);
        assert_eq!(&right[..4], &[EMPTY, 2., 2., 2.]);
    }

    #[test]
    fn walls_leave_dry_doorway_lanes_and_open_sides_leave_the_full_seam() {
        let survey = survey(|_, _| 0.2, vec![]);
        let east = 5 * GRID + GRID - 1;
        let west = 5 * GRID;
        let north = (GRID - 1) * GRID + 5;
        let paved = |[_, y]: [f32; 2]| y.abs() < 1.;
        let doorway = bed(&survey, east, DRY, paved, 0);
        assert_eq!(doorway[3], EMPTY);
        assert_eq!(doorway[7], 0.2);
        assert_eq!(doorway[11], EMPTY);
        assert_eq!(bed(&survey, west, DRY, paved, 0)[4], 0.2);
        assert_eq!(bed(&survey, east, DRY, paved, 1)[11], 0.2);
        assert_eq!(bed(&survey, north, DRY, |_| false, 0)[14], EMPTY);
        assert_eq!(bed(&survey, north, DRY, |_| false, 4)[14], 0.2);
        assert_eq!(bed(&survey, GRID * GRID - 1, DRY, |_| false, 15)[15], EMPTY);
    }
}
