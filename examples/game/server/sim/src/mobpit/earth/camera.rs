//! Fit the sight line into the visible gap between the bed and the roof.
//! A shorter boom alone puts the camera on the player's back as soon as
//! they enter a low tunnel. Adjust the pitch first, preserving the yaw.
use super::{game_pure, Excavation, GameRecord, PitRoomContext, RoomTerrain, KNOWN};

/// A Babylon orbit in room-local game coordinates. Z is elevation.
#[derive(Clone, Copy, Debug, Default, GameRecord)]
pub struct TunnelOrbit {
    pub room: PitRoomContext,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub aspect: f32,
}

#[derive(Clone, Copy, Debug, GameRecord)]
pub struct TunnelView {
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    pub shift_x: f32,
    pub shift_y: f32,
    pub shift_z: f32,
}

/// Consult the same cut that was published to movement and aim by
/// `tell_earth`. The renderer keeps the player's chosen orbit unchanged
/// and uses these offsets only when rock crosses the sight line.
#[game_pure(TunnelViewFn)]
pub fn tunnel_view(q: &TunnelOrbit) -> Option<TunnelView> {
    if ![q.x, q.y, q.z, q.dx, q.dy, q.dz, q.aspect]
        .iter()
        .all(|v| v.is_finite())
        || q.aspect <= 0.
        || q.dx.abs().max(q.dy.abs()).max(q.dz.abs()) > 80.
    {
        return None;
    }
    KNOWN.with_borrow(|rooms| {
        let r = rooms
            .iter()
            .find(|r| r.ctx == q.room && r.cuts.has_gallery())?;
        let bed = &r.display().0;
        let v = fit(
            bed,
            &r.cuts,
            [q.x, q.z, -q.y].map(f64::from),
            [q.dx, q.dz, -q.dy].map(f64::from),
            f64::from(q.aspect),
        )?;
        Some(TunnelView {
            dx: v.boom[0] as f32,
            dy: -v.boom[2] as f32,
            dz: v.boom[1] as f32,
            shift_x: v.shift[0] as f32,
            shift_y: -v.shift[2] as f32,
            shift_z: v.shift[1] as f32,
        })
    })
}

pub struct View {
    /// Displacement from the look target to the camera.
    pub boom: [f64; 3],
    /// Move eye and target together to keep the direction of aim.
    pub shift: [f64; 3],
}

/// Native render coordinates are X, elevation, negative room Y.
pub fn fit(
    terrain: &RoomTerrain,
    cuts: &Excavation,
    [x, y, z]: [f64; 3],
    [dx, dy, dz]: [f64; 3],
    aspect: f64,
) -> Option<View> {
    let flat = dx.hypot(dz);
    if !cuts.has_gallery() || flat < 0.01 {
        return None;
    }
    let mut length = flat.hypot(dy);
    let (u, v) = (dx / flat, dz / flat);
    // The orbit targets the player's waist, 75 cm above the bed. The
    // roof must clear the sight line to their head too, including when
    // the camera is still outside the entrance. Allow for a low arch
    // immediately above the player (for example at the apex of a jump).
    let head = cuts
        .roofs_at(&terrain.heights, [x as f32, -z as f32])
        .filter(|r| y < f64::from(r.base))
        .last()
        .map_or(1.12, |r| (f64::from(r.base) - y - 0.08).clamp(0., 1.12));
    let mut from_head = f64::INFINITY;
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut distance = 0.;
    let mut covered = false;
    let mut preferred = dy / flat;
    let steps = (length / 0.10).ceil() as u32;
    let step = length / f64::from(steps);
    for i in 1..=steps {
        let d = step * f64::from(i);
        let p = [(x + u * d) as f32, -(z + v * d) as f32];
        let Some((bed, [gx, gy])) = terrain.surface(p[0], p[1]) else {
            break;
        };
        let mut lower = (f64::from(bed) + 0.24 - y) / d;
        let mut upper = f64::INFINITY;
        for cap in cuts.roofs_at(&terrain.heights, p) {
            covered = true;
            if y >= f64::from(cap.top) {
                lower = lower.max((f64::from(cap.top) + 0.22 - y) / d);
            } else {
                upper = (f64::from(cap.base) - 0.22 - y) / d;
                from_head = from_head.min((f64::from(cap.base) - 0.08 - y - head) / d);
                // Frame the player inside the passage. Ease back out to
                // the full orbit as the entrance recedes behind them.
                length = length.min(d + 4.8);
                // Prefer looking along the corridor, but let the lens
                // rise above the ramp behind the player when the roof
                // and both sight lines leave room for it.
                preferred = preferred.min(0.11 + (d - 0.3).max(0.) * 0.15);
            }
        }
        // At this range a ray starting at the head ends at the same
        // lens as the waist ray if its slope is head / d less steep.
        upper = upper.min(from_head + head / d);
        // The common pitch interval only shrinks along the ray. Stop
        // before a wall rather than looking through it from the far side.
        let wall = f64::from(gx) * u - f64::from(gy) * v > 1.;
        if hi.min(upper) < lo.max(lower) || covered && wall && lower > preferred {
            break;
        }
        lo = lo.max(lower);
        hi = hi.min(upper);
        distance = d;
        if distance.hypot(distance * preferred.clamp(lo, hi)) >= length {
            break;
        }
    }
    if !covered || distance == 0. {
        return None;
    }
    let pitch = preferred.clamp(lo, hi);
    let d = distance.min(length / pitch.hypot(1.));
    let mut boom = [d * u, d * pitch, d * v];
    let mut shift = [0.; 3];
    if hi.is_finite() && head > d * 0.33 {
        // Near the end of a gallery there is no room for a full figure.
        // Bring the head into frame and look over the right shoulder.
        // The head ray above already bounds the safe lift of the lens.
        let lift = head - 0.33 * d;
        boom[1] = boom[1].min(hi * d - lift);
        let side = (0.78 * lift).min(0.45).min(d * 0.27 * aspect);
        shift[1] = lift;
        // A pan past a corner can leave the lens in open space with
        // a triangle of rock between it and the player. Sweep the line
        // of sight too, maintaining space for the near plane.
        let steps = (d / 0.075).ceil() as u32;
        for step in 1..=5 {
            let pan = side * f64::from(step) / 5.;
            if (1..=steps).rev().any(|i| {
                let t = f64::from(i) / f64::from(steps);
                let p = [
                    (x + t * (boom[0] + v * pan)) as f32,
                    -(z + t * (boom[2] - u * pan)) as f32,
                ];
                let height = y + t * (lift + boom[1]);
                let margin = 0.08 + t * 0.1;
                terrain
                    .surface(p[0], p[1])
                    .is_none_or(|(h, _)| f64::from(h) + margin > height)
                    || cuts.roofs_at(&terrain.heights, p).any(|roof| {
                        f64::from(roof.base) < height + (1. - t) * head + margin
                            && height < f64::from(roof.top) + margin
                    })
            }) {
                break;
            }
            shift = [v * pan, lift, -u * pan];
        }
    }
    Some(View { boom, shift })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{RoomMovement, DEFAULT_SEED};

    #[test]
    fn the_approach_frames_the_whole_player_on_the_entrance_ramp() {
        let mut room = RoomMovement::new(PitRoomContext {
            x: 4,
            y: 0,
            seed: DEFAULT_SEED,
        });
        let (dy, dx) = (-2.96f32).sin_cos();
        let plan = room
            .plan_bore([4.5, 4.5, 0.], [dx, dy, 0.], false, &room.colliders())
            .unwrap();
        room.set_cuts(plan.cuts);
        let terrain = room.terrain();
        let mut fitted = 0;
        for step in 49..69 {
            let d = step as f32 * 0.1;
            let (x, y) = (4.5 + d * dx, 4.5 + d * dy);
            let z = terrain.surface(x, y).unwrap().0;
            let target = [x as f64, z as f64 + 0.75, -y as f64];
            let offset = [-f64::from(dx) * 6., 6., f64::from(dy) * 6.];
            let Some(View {
                boom: [h, v, b], ..
            }) = fit(&terrain, room.cuts(), target, offset, 16. / 9.)
            else {
                continue;
            };
            fitted += 1;
            let flat = h.hypot(b);
            // Signed angles from the look target to the head and feet.
            // Leave a little space inside the 0.93 radian vertical FOV.
            let high = (1.12 - v).atan2(flat) + v.atan2(flat);
            let low = (0.75 + v).atan2(flat) - v.atan2(flat);
            assert!(high.max(low) < 0.42, "cropped at {d}: {high} {low}");
        }
        assert!(fitted >= 10, "the route missed the arch");
    }

    fn tunnel() -> RoomMovement {
        let mut room = RoomMovement::new(PitRoomContext {
            x: 4,
            y: 0,
            seed: DEFAULT_SEED,
        });
        for x in [4.5, -2.] {
            let z = room.terrain().surface(x, 4.5).unwrap().0;
            let plan = room
                .plan_bore([x, 4.5, z], [-1., 0., 0.], false, &room.colliders())
                .unwrap();
            room.set_cuts(plan.cuts);
        }
        room
    }

    #[test]
    fn the_fallback_lens_and_roof_survey_follow_the_latest_published_road() {
        use super::super::{survey_earth, tell_earth, EarthReport, SurveyRequest};
        let room = tunnel();
        let at = PitRoomContext {
            x: 4,
            y: 0,
            seed: DEFAULT_SEED,
        };
        let mut report = EarthReport {
            seed: at.seed,
            x: at.x,
            y: at.y,
            cuts: room.cuts().pack(),
        };
        let quarry = survey_earth(&SurveyRequest {
            report: report.clone(),
            first: 0,
        });
        let bed = room.terrain();
        let roofs = room.cuts().roofs(&bed.heights);
        assert!(!roofs.is_empty());
        assert_eq!(roofs.len(), quarry.roofs.len());
        for (tile, roof) in quarry.roofs.iter().zip(roofs) {
            assert_eq!(usize::from(tile.post), roof.post);
            assert_eq!(tile.base, roof.base);
            assert_eq!(tile.top, roof.top);
        }
        assert!(quarry.layers.iter().any(|&v| v < -25));
        for (i, &count) in quarry.layers.iter().enumerate() {
            assert_eq!(count < 0, room.dry_cuts().sealed(i));
            assert_eq!(
                f32::from(count.unsigned_abs()) * quarry.layer,
                room.cuts().depth(i)
            );
        }

        let q = TunnelOrbit {
            room: at,
            x: -2.,
            y: 4.5,
            z: -2.05,
            dx: 9.,
            dz: 6.,
            aspect: 1.6,
            ..Default::default()
        };
        assert!(tell_earth(&report));
        assert_eq!(
            survey_earth(&SurveyRequest {
                report: report.clone(),
                first: 0
            }),
            quarry
        );
        let view = tunnel_view(&q).expect("lens in the gallery");
        let native = fit(
            &bed,
            room.cuts(),
            [-2., f64::from(q.z), -4.5],
            [9., 6., 0.],
            1.6,
        )
        .unwrap();
        assert_eq!([view.dx, view.dz, -view.dy], native.boom.map(|v| v as f32));
        // Replace the observed floor, then request the older survey. A
        // read of an earlier report cannot restore the camera's old roof.
        let mut open = RoomMovement::new(at);
        assert!(open.excavate([-0.5, 4.5, 0.]));
        let changed = EarthReport {
            cuts: open.cuts().pack(),
            ..report.clone()
        };
        let crater = survey_earth(&SurveyRequest {
            report: changed.clone(),
            first: 0,
        });
        assert!(tell_earth(&changed));
        assert!(tunnel_view(&q).is_none());
        assert_eq!(
            survey_earth(&SurveyRequest {
                report: report.clone(),
                first: 0
            }),
            quarry
        );
        assert_eq!(
            survey_earth(&SurveyRequest {
                report: changed.clone(),
                first: 0
            }),
            crater
        );
        assert!(tunnel_view(&q).is_none());
        report.cuts.clear();
        assert!(tell_earth(&report));
        assert!(tunnel_view(&q).is_none());
        assert!(survey_earth(&SurveyRequest {
            report: report.clone(),
            first: 0
        })
        .roofs
        .is_empty());
    }

    #[test]
    fn turning_at_the_blind_end_keeps_the_head_in_view_and_the_lens_clear() {
        let room = tunnel();
        let terrain = room.terrain();
        // Include two turns alongside the stepped wall, where testing
        // just the endpoint of the boom misses a projecting corner.
        for [x, y] in [
            [-7.7, 4.5],
            [-8.4, 4.2],
            [-8.2, 4.8],
            [-8.94, 3.814],
            [-8.54, 3.55],
        ] {
            let z = f64::from(terrain.surface(x as f32, y as f32).unwrap().0) + 0.75;
            for i in 0..72 {
                let (dx, dy) = (f64::from(i) * std::f64::consts::TAU / 72.).sin_cos();
                for aspect in [16. / 9., 9. / 16.] {
                    let View {
                        boom: [a, h, b],
                        shift: [u, lift, v],
                    } = fit(
                        &terrain,
                        room.cuts(),
                        [x, z, -y],
                        [dx * 6., 6., dy * 6.],
                        aspect,
                    )
                    .unwrap();
                    let flat = a.hypot(b);
                    let high = (1.12 - h - lift).atan2(flat) + h.atan2(flat);
                    assert!(
                        high < 0.43 && u.hypot(v) <= 0.3 * aspect * flat,
                        "cropped {x} {y} {i} {aspect}: {high} {flat} {h} {lift}"
                    );
                    for j in 1..=48 {
                        let t = f64::from(j) / 48.;
                        let p = [(x + t * (a + u)) as f32, (y - t * (b + v)) as f32];
                        let eye = z + lift + h;
                        let head = z + 1.12;
                        assert!(
                            head + t * (eye - head)
                                > f64::from(terrain.surface(p[0], p[1]).unwrap().0) + 0.05,
                            "bank {x} {y} {i} {j} {aspect} {eye} at {p:?}"
                        );
                        if let Some(cap) = room.cuts().roof_at(&terrain.heights, p) {
                            assert!(
                                head + t * (eye - head) < f64::from(cap.base),
                                "rock {x} {y} {i} {j} {aspect} {eye} at {p:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_boom_looks_along_the_passage_and_stops_before_its_end() {
        let room = tunnel();
        let terrain = room.terrain();
        let cuts = room.cuts();
        // Include the approach to the entrance, where a valid ray to the
        // waist alone used to leave the head hidden by the lip of the cut.
        for [x, dx] in [[-7., 6.], [-4.9, 6.], [-2., -6.], [-7., -6.]] {
            let [h, v, b] = fit(&terrain, cuts, [x, -2.05, -4.5], [dx, 6., 0.], 16. / 9.)
                .unwrap()
                .boom;
            assert!(h.abs() > 2. && h.signum() == dx.signum() && b.abs() < 1e-6);
            assert!(v < 0.6, "camera brushes the ceiling: {h} {v}");
            for n in 1..=100 {
                let k = f64::from(n) / 100.;
                let p = [(x + h * k) as f32, 4.5];
                let y = (-2.05 + v * k) as f32;
                assert!(y > terrain.surface(p[0], p[1]).unwrap().0 + 0.08);
                if let Some(cap) = cuts.roof_at(&terrain.heights, p) {
                    assert!(y < cap.base - 0.16);
                    assert!(y + (1. - k as f32) * 1.05 < cap.base, "x={x} point={p:?}");
                }
            }
        }
    }
}
