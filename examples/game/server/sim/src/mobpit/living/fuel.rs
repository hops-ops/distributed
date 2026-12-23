//! Static combustible ground survey used by fire authority and rendering.
//! A coarse fire cell may contain both dry soil and non-burning structures
//! or water. Keep a stable anchor and sixteen local support samples.
use super::{
    altitude, fuel_moisture, grid, uv, world, PitRoomContext, PitRoomLayout, Sites, WaterField,
    ROOM_SIZE,
};
use crate::{arena::HALF, mobpit::drainage::BASIN};
use distributed_game_world::{
    combustion::FuelCell,
    ecology::{
        woodland::{Scar, CELLS, GRID},
        MAX_RISE,
    },
};

const SIDE: usize = 4;
const SAMPLES: usize = SIDE * SIDE;
const CELL: f32 = ROOM_SIZE / GRID as f32;
const STEP: f32 = CELL / SIDE as f32;
const DRY: f32 = -BASIN.bank - 0.03;
const EMPTY: f32 = f32::NEG_INFINITY;

#[derive(Clone, Copy, Debug)]
pub struct FuelSite {
    pub point: [f32; 2],
    pub altitude: f32,
    pub elevation: f32,
    pub cover: f32,
    pub tree: bool,
    scale: f32,
}

impl FuelSite {
    pub fn volume(self, heat: f32) -> [f32; 2] {
        [
            (0.57 + heat * 1.05) * self.scale,
            (0.79 + heat * 1.43 + if self.tree { 1.12 } else { 0. }) * self.scale,
        ]
    }

    pub fn cell(self, ctx: &PitRoomContext, centre: [f32; 2], biome: u8) -> FuelCell {
        let s = grid::noise(
            ctx.seed,
            151,
            (ctx.x, ctx.y),
            ((centre[0] + 20.) * 0.8, (centre[1] + 20.) * 0.8),
            4,
        );
        let fertile = biome == 2 || biome == 3;
        FuelCell {
            elevation: self.elevation.into(),
            fuel: self.cover * (0.70 + 0.30 * s),
            fuel_rate: if fertile {
                0.62 + s * 0.21
            } else {
                0.46 + s * 0.14
            },
            moisture: fuel_moisture(biome),
            char_threshold: 0.37,
        }
    }
}

pub struct FuelSurvey {
    pub sites: [FuelSite; CELLS],
    samples: [[f32; SAMPLES]; CELLS],
}

fn cell_center(i: usize) -> [f32; 2] {
    Scar::centre(i).map(|p| (p - 0.5) * ROOM_SIZE)
}

fn sample_point(i: usize, j: usize) -> [f32; 2] {
    let centre = cell_center(i);
    let offset = [j % SIDE, j / SIDE].map(|n| (n as f32 + 0.5) * STEP - CELL * 0.5);
    [centre[0] + offset[0], centre[1] + offset[1]]
}

impl FuelSurvey {
    pub fn new(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        sites: Sites,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Self {
        let ledges: Vec<_> = sites.ledge().collect();
        let solid = |p: [f32; 2], margin: f32| {
            let [x, y] = p;
            let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
                x + margin >= x0 && x - margin <= x1 && y + margin >= y0 && y - margin <= y1
            };
            let disk = |q: [f32; 2], radius: f32| {
                ((x - q[0]).abs() - margin).max(0.).powi(2)
                    + ((y - q[1]).abs() - margin).max(0.).powi(2)
                    <= radius.powi(2)
            };
            layout
                .obstacles
                .iter()
                .any(|o| o.look != 2 && disk([o.x, o.y], o.r))
                || layout.holes.iter().any(|h| rect(h.x0, h.y0, h.x1, h.y1))
                || layout.ramps.iter().any(|r| rect(r.x0, r.y0, r.x1, r.y1))
                || layout
                    .platforms
                    .iter()
                    .any(|r| rect(r.x0, r.y0, r.x1, r.y1))
                || sites.smithy.is_some_and(|p| disk(p, 0.92))
                || ledges.iter().any(|&(p, r, _)| disk(p, r))
        };
        let dry = |p: [f32; 2], margin| {
            (!solid(p, margin))
                .then(|| ground(p[0], p[1]))
                .flatten()
                .filter(|h| h.is_finite() && *h >= DRY)
        };
        let samples: [[f32; SAMPLES]; CELLS] = std::array::from_fn(|i| {
            std::array::from_fn(|j| dry(sample_point(i, j), STEP * 0.5).unwrap_or(EMPTY))
        });
        let sites = std::array::from_fn(|i| {
            let centre = cell_center(i);
            let belongs = |p| Scar::index(uv(p)) == i;
            let protected = sites
                .tree
                .into_iter()
                .map(|p| (p, true, 0.38))
                .chain(
                    sites
                        .garden
                        .into_iter()
                        .flat_map(|g| (0..3).map(move |n| (g.plot(n), false, 0.28))),
                )
                .chain(
                    layout
                        .obstacles
                        .iter()
                        .filter(|o| o.look == 2)
                        .map(|o| ([o.x, o.y], true, 0.30)),
                )
                .find_map(|(p, tree, cover)| {
                    belongs(p)
                        .then(|| dry(p, 0.))
                        .flatten()
                        .map(|h| (p, h, tree, cover))
                });
            let mut cover =
                samples[i].iter().filter(|h| h.is_finite()).count() as f32 / SAMPLES as f32;
            let (point, elevation, tree) =
                if let Some((point, elevation, tree, minimum)) = protected {
                    cover = cover.max(minimum);
                    (point, elevation, tree)
                } else {
                    let score = |p: [f32; 2], h: f32| {
                        h.min(BASIN.level() + MAX_RISE + 0.025)
                            - 0.08 * ((p[0] - centre[0]).powi(2) + (p[1] - centre[1]).powi(2))
                    };
                    let middle = SIDE / 2 * (SIDE + 1);
                    let mut best = dry(centre, 0.25)
                        .filter(|_| samples[i][middle].is_finite())
                        .map(|h| (centre, h));
                    for (j, &h) in samples[i].iter().enumerate().filter(|(_, h)| h.is_finite()) {
                        let p = sample_point(i, j);
                        if best.is_none_or(|(old, level)| score(p, h) > score(old, level)) {
                            best = Some((p, h));
                        }
                    }
                    let (point, elevation) = best.unwrap_or((centre, -100.));
                    if elevation >= DRY {
                        cover = cover.max(1. / SAMPLES as f32);
                    }
                    (point, elevation, false)
                };
            let id = grid::mix(ctx.seed, 9973 + i as u32, ctx.x, ctx.y);
            FuelSite {
                point,
                altitude: altitude(ctx.seed, world(ctx, point)),
                elevation,
                cover,
                tree,
                scale: 0.88 + grid::unit(id) * 0.27,
            }
        });
        Self { sites, samples }
    }

    pub fn at(&self, point: [f32; 2]) -> FuelSite {
        self.sites[Scar::index(uv(point))]
    }

    /// Ground-level exposure to the actual flame, not the smoke volume.
    /// Inundated, obstructed and overhead support samples cannot burn a
    /// traveller. The cached one-metre samples bound work per actor.
    pub fn exposed(&self, point: [f32; 2], feet: f32, field: WaterField, heat: f32) -> bool {
        if heat <= 0.42 || point.into_iter().any(|p| !(-HALF..HALF).contains(&p)) {
            return false;
        }
        let index = Scar::index(uv(point));
        let site = self.sites[index];
        let centre = cell_center(index);
        let axis = |i: usize| {
            (((point[i] - centre[i] + CELL * 0.5) / STEP).floor() as usize).min(SIDE - 1)
        };
        let bed = self.samples[index][axis(0) + axis(1) * SIDE];
        let level = field.at(uv(point));
        if site.cover <= 0.
            || !bed.is_finite()
            || bed <= level
            || feet <= level + 0.02
            || site.elevation <= field.at(uv(site.point))
        {
            return false;
        }
        let [width, rise] = site.volume(heat);
        let radius = width * 0.82 + 0.24;
        let top = site.elevation + 2. * rise * (0.077 + 0.52 * heat) * 1.1;
        (point[0] - site.point[0]).hypot(point[1] - site.point[1]) <= radius
            && feet >= site.elevation - 0.55
            && feet >= bed - 0.55
            && feet <= top
            && feet <= bed + 2.4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{pit_room, terrain, Obstacle, Platform, RoomMovement, DEFAULT_SEED};

    #[test]
    fn mixed_ground_is_fuelled_in_proportion_and_only_a_local_flame_harms() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        };
        let mut layout = pit_room(&ctx);
        layout.obstacles = vec![Obstacle {
            x: 2.,
            y: 2.,
            r: 3.,
            look: 4,
        }];
        layout.holes.clear();
        layout.ramps.clear();
        layout.platforms = vec![Platform {
            x0: 4.,
            y0: 0.,
            x1: 8.,
            y1: 4.,
            height: 4.,
        }];
        let orchard = [10.3, 10.6];
        let places = Sites {
            tree: Some(orchard),
            ..Default::default()
        };
        let fuel = FuelSurvey::new(&ctx, &layout, places, |x, y| {
            Some(if (-12. ..-10.).contains(&x) && (8. ..12.).contains(&y) {
                -1.2
            } else {
                0.1
            })
        });
        assert_eq!(fuel.at([2., 2.]).cover, 0.);
        assert_eq!(fuel.at([6., 2.]).cover, 0.);
        assert!(fuel.at(orchard).tree);
        assert_eq!(fuel.at(orchard).point, orchard);
        let mixed = fuel.at([-10., 10.]);
        assert_eq!(mixed.cover, 0.5);
        assert!(mixed.point[0] >= -10.);
        let level = WaterField([BASIN.level(); 4]);
        assert!(fuel.exposed(mixed.point, 0.1, level, 1.));
        for point in [[-10.5, 10.], [-8.2, 11.8], [6., 2.], [2., 2.]] {
            assert!(!fuel.exposed(point, 0.1, level, 1.));
        }
        assert!(!fuel.exposed(mixed.point, 3.8, level, 1.));
        assert!(!fuel.exposed(mixed.point, 0.1, WaterField([0.18; 4]), 1.));
        assert_eq!(fuel.at([18., 10.]).cover, 1.);
    }

    #[test]
    fn visible_and_authority_surveys_agree_on_real_signed_rooms() {
        for (x, y) in [(6, 8), (-16, 16), (-9, -16), (999_982, -999_982)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let movement = RoomMovement::new(ctx);
            let mesh = terrain(&ctx);
            let authority = FuelSurvey::new(&ctx, &layout, movement.sites(), |x, y| {
                movement.ground().terrain()?.height_at([x, y]).map(|p| p.0)
            });
            let visual =
                FuelSurvey::new(&ctx, &layout, Sites::new(&ctx, &layout, &mesh), |x, y| {
                    mesh.surface(x, y).map(|p| p.0)
                });
            for (a, b) in authority.sites.iter().zip(&visual.sites) {
                assert_eq!(a.point, b.point, "{x},{y}");
                assert_eq!(a.cover, b.cover);
                assert_eq!(a.tree, b.tree);
                assert!((a.elevation - b.elevation).abs() < 1e-5);
            }
        }
    }
}
