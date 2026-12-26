//! Local caches for detached ice. A source room owns each piece even
//! after its center drifts onto a different resident water surface.
use super::{unit, FallSite, Geometry, LipPoint};
use distributed_game_world::water::ice::{
    CalvingPiece, DriftContact, FrozenCascade, IceDrift, PiecePose,
};
use std::f32::consts::TAU;

const INTERVAL: f64 = 7.7;
const LIFE: f64 = 17.;

#[derive(Default)]
pub struct Calving {
    recent: [Option<Release>; 4],
}

struct Release {
    cycle: i64,
    shard: Option<Shard>,
}
struct Shard {
    piece: CalvingPiece,
    drift: IceDrift,
}

impl Calving {
    /// Absolute cycles survive both signed days and a shader time wrap.
    /// Each release is tested once against the temperature and discharge
    /// at launch. Warming and meltwater loosen larger masses of ice.
    pub fn geometry(
        &mut self,
        site: FallSite,
        seconds: f64,
        mut state: impl FnMut(f64) -> FrozenCascade,
        mut at: impl FnMut([f32; 2]) -> Option<DriftContact>,
    ) -> (Geometry, f32) {
        let mut mesh = Geometry::default();
        let mut impact: f32 = 0.;
        let latest = (seconds / INTERVAL).floor() as i64;
        for i in 0..3 {
            let cycle = latest.saturating_sub(i);
            let key = site.seed ^ (cycle as u32).wrapping_mul(0x9431);
            let release = cycle as f64 * INTERVAL + 0.7 + f64::from(unit(key ^ 14)) * 2.4;
            let age = seconds - release;
            if !(0.0..=LIFE).contains(&age) {
                continue;
            }
            let entry = &mut self.recent[cycle.rem_euclid(4) as usize];
            if entry.as_ref().is_none_or(|record| record.cycle != cycle) {
                let ice = state(release);
                let previous = state(release - 8.);
                let thaw = (5.5 * (previous.solid - ice.solid) + 0.72 * ice.film).clamp(0., 1.);
                let mut shard = None;
                if previous.solid.max(ice.solid) > 0.31
                    && unit(key) < 0.29 * ice.solid + 0.68 * thaw + 0.16 * ice.frost
                {
                    let Some(pool) = at(site.pool) else { continue };
                    let origin = site.lip_point(
                        (unit(key ^ 23) - 0.5) * site.width * 0.85,
                        0.23,
                        site.height - site.drop() * (0.21 + 0.32 * unit(key ^ 48)),
                    );
                    let size = 0.17 + (0.25 + 0.25 * thaw + 0.07 * previous.solid) * unit(key ^ 53);
                    let piece = CalvingPiece::new(
                        origin,
                        [site.forward[0] * 1.15, -0.15, site.forward[1] * 1.15],
                        size,
                        0.,
                        pool.level,
                        2. * (unit(key ^ 91) - 0.5),
                    );
                    shard = Some(Shard {
                        piece,
                        drift: IceDrift::new(piece),
                    });
                }
                *entry = Some(Release { cycle, shard });
            }
            let Some(Shard { piece, drift }) = entry.as_mut().and_then(|r| r.shard.as_mut()) else {
                continue;
            };
            let age = age as f32;
            let swell = 0.026 * (age * 2.7 + unit(key ^ 555) * TAU).sin();
            let Some(pose) = drift.advance(age, swell, &mut at) else {
                continue;
            };
            if pose.submerged {
                impact = impact.max(piece.impact().strength * (-(age - piece.entry) * 4.3).exp());
            }
            let size = piece.size * (1. - ((age - 13.) * 0.25).clamp(0., 1.));
            if size > 0.01 {
                fragment(&mut mesh, key, pose, size);
            }
        }
        (mesh, impact.clamp(0., 4.))
    }
}

// Irregular cleavage planes meet a slanted snow cap. Vary the facet
// angles consistently for the entire lifetime of this fragment.
fn fragment(mesh: &mut Geometry, key: u32, pose: PiecePose, size: f32) {
    const N: usize = 6;
    let (sin, cos) = pose.pitch.sin_cos();
    let (sr, cr) = pose.roll.sin_cos();
    let yaw = TAU * unit(key ^ 70);
    let ring = |top: bool| -> [[f32; 3]; N] {
        std::array::from_fn(|i| {
            let k = key ^ (0x7141 * i as u32);
            let (a, b) = (yaw + (i as f32 + 0.28 * unit(k)) * TAU / N as f32).sin_cos();
            let width = if top { 0.41 } else { 0.55 };
            let x = b * (width + 0.14 * unit(k ^ 22));
            let z = a * (width + 0.15 * unit(k ^ 44)) * 0.88;
            let y = if top {
                0.49 + 0.33 * x + 0.09 * unit(k ^ 66)
            } else {
                -0.47
            };
            let xp = x * cos - y * sin;
            let yp = x * sin + y * cos;
            let rotated = [xp, z * sr + yp * cr, z * cr - yp * sr];
            std::array::from_fn(|axis| pose.centre[axis] + size * rotated[axis])
        })
    };
    let mut upper = ring(true);
    let lower = ring(false);
    for i in 0..N {
        let j = (i + 1) % N;
        mesh.face(
            &[lower[i], upper[i], upper[j], lower[j]],
            [0.61, 0.82, 0.94],
        );
    }
    upper.reverse();
    mesh.face(&upper, [0.87, 0.97, 1.]);
    mesh.face(&lower, [0.45, 0.72, 0.87]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn freeze(_: f64) -> FrozenCascade {
        FrozenCascade {
            solid: 0.96,
            frost: 0.98,
            film: 0.16,
        }
    }
    fn pool(_: [f32; 2]) -> Option<DriftContact> {
        Some(DriftContact {
            bed: -2.1,
            level: -0.48,
            velocity: [0.5, 0.2],
            solid: false,
        })
    }

    #[test]
    fn recent_releases_survive_a_shader_clock_wrap_and_camera_return() {
        let mut moving = 0;
        for seed in 0..16 {
            let site = FallSite::new([19.1, 2.], [17.8, 2.], -0.48, 0., 2.2, 1.9, seed);
            let mut active = Calving::default();
            let (before, _) = active.geometry(site, 4095.999, freeze, pool);
            let (after, _) = active.geometry(site, 4096.001, freeze, pool);
            let (cold, _) = Calving::default().geometry(site, 4096.001, freeze, pool);
            assert_eq!(after.positions, cold.positions);
            if before.positions.is_empty() || before.positions.len() != after.positions.len() {
                continue;
            }
            assert!(before
                .positions
                .iter()
                .zip(&after.positions)
                .all(|(a, b)| (a - b).abs() < 0.025));
            let crosses = after
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .any(|v| v[0] > 20.);
            moving += usize::from(crosses);
        }
        assert!(moving > 2);
    }

    #[test]
    fn thaw_releases_more_ice_than_a_stable_curtain_and_clear_days_have_none() {
        let mut frozen = 0;
        let mut thawed = 0;
        for seed in 0..64 {
            let site = FallSite::new([2., 0.], [0., 0.], -0.48, 0., 2.2, 2., seed);
            let count = |weather: fn(f64) -> FrozenCascade| {
                Calving::default()
                    .geometry(site, 1_798_010_047., weather, pool)
                    .0
                    .indices
                    .len()
            };
            frozen += count(freeze);
            thawed += count(|_| FrozenCascade {
                solid: 0.56,
                film: 1.,
                frost: 0.74,
            });
            assert_eq!(count(|_| FrozenCascade::default()), 0);
        }
        assert!(thawed > frozen && frozen > 0);
    }
}
