//! Shield poses are defined by their full rigid panel, including the axial
//! forearm twist that drives Socket_shield. The hand remains on the hinge.
use super::{armed, Body, Pose, Q, V};
use crate::{anatomy::Limb, melee::align};

/// Reverse the plate about its centre so the forearm points up in guard
/// with the elbow under the fist and the heavy tip below the hand.
pub(crate) fn shield_mount(rig: &crate::melee::Rig) -> (V, Q) {
    let fore = rig.fore[1];
    let normal = fore.cross(rig.upper[1]).normalize();
    let turn = Q::from_axis_angle(normal, std::f64::consts::PI);
    let middle = fore * 0.57;
    (middle - turn * middle, turn)
}

/// Refit the two leather brackets from vesper/equipment.mjs for the
/// reversed practice mount. Keep the cup over the forearm. The second
/// crossbar sits inside the curled fingers, on a slight diagonal across
/// the palm. Only remap the rigid leather vertices, never the skin.
pub(crate) fn fit_straps(body: &Body<'_>, positions: &mut [f32]) {
    let rig = body.arms;
    let fore = rig.fore[1];
    let elbow = body.rest + rig.chain[1].iter().copied().sum::<V>() + rig.upper[1];
    let y = fore.normalize();
    let z = fore.cross(rig.upper[1]).normalize();
    let x = y.cross(z);
    let origin = elbow + fore * 0.57;
    let scale = fore.length() / 0.269;
    for p in positions.as_chunks_mut::<3>().0 {
        let d = V::from_array(p.map(f64::from)) - origin;
        let (u, v, h) = (d.dot(x), d.dot(y), d.dot(z));
        // Each bracket consists of a solid bar and two posts. The bar
        // has depth 119..141 mm, the posts connect at 32.5 and 144.5 mm.
        let bar = (0.115..0.143).contains(&h);
        let front = v < 0.;
        let width = if front { 1.27 } else { 1. };
        let u = u * width;
        let height = if front {
            -0.43 * fore.length() - 0.070 * scale + 0.16 * u + (v + 0.058) * 0.51
        } else {
            v
        };
        let back = if front {
            -0.017 * scale - 0.17 * u
        } else {
            -0.052 * scale
        };
        let depth = if bar {
            back + (h - 0.130) * 0.8
        } else if h < 0.10 {
            back
        } else {
            0.157
        };
        *p = (origin + x * u + y * height + z * depth)
            .to_array()
            .map(|v| v as f32);
    }
}

const OUTLINE: [(f64, f64); 12] = [
    (0., -0.329),
    (0.214, -0.258),
    (0.229, -0.154),
    (0.215, -0.02),
    (0.181, 0.127),
    (0.107, 0.278),
    (0., 0.409),
    (-0.107, 0.278),
    (-0.181, 0.127),
    (-0.215, -0.02),
    (-0.229, -0.154),
    (-0.214, -0.258),
];

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub center: V,
    pub axis: V,
    pub normal: V,
}

impl Panel {
    // Exact outline from vesper/equipment.mjs, in the forearm plane.
    pub(super) fn distance(self, point: V) -> f64 {
        let side = self.axis.cross(self.normal);
        let d = point - self.center;
        let p = V::new(d.dot(side), d.dot(self.axis), 0.);
        let mut inside = true;
        let mut radial = f64::INFINITY;
        for i in 0..OUTLINE.len() {
            let (ax, ay) = OUTLINE[i];
            let (bx, by) = OUTLINE[(i + 1) % OUTLINE.len()];
            let a = V::new(ax, ay, 0.);
            let edge = V::new(bx, by, 0.) - a;
            inside &= edge.cross(p - a).z >= 0.;
            let t = ((p - a).dot(edge) / edge.length_squared()).clamp(0., 1.);
            radial = radial.min(p.distance(a + edge * t));
        }
        // Include the bevel and the boss on the front of the plate.
        let depth = (d.dot(self.normal).abs() - 0.032).max(0.);
        if inside {
            depth
        } else {
            radial.hypot(depth)
        }
    }

    /// Clip a continuous pommel-to-tip segment to the plate in 2D. On that
    /// interval its signed distance to the panel is affine, so the nearest
    /// point is either at an end or where it crosses the plane.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn blade_depth(self, start: V, end: V) -> f64 {
        self.blade_depth_with_margin(start, end, 0.)
    }

    pub(super) fn blade_depth_with_margin(self, start: V, end: V, margin: f64) -> f64 {
        let side = self.axis.cross(self.normal);
        let local = |p: V| {
            let d = p - self.center;
            V::new(d.dot(side), d.dot(self.axis), d.dot(self.normal))
        };
        let a = local(start);
        let step = local(end) - a;
        let (mut lo, mut hi) = (0_f64, 1_f64);
        for i in 0..OUTLINE.len() {
            let (x, y) = OUTLINE[i];
            let (u, v) = OUTLINE[(i + 1) % OUTLINE.len()];
            let edge = V::new(u - x, v - y, 0.);
            let start = edge.cross(a - V::new(x, y, 0.)).z + edge.length() * margin;
            let slope = edge.cross(step).z;
            if slope > 1e-12 {
                lo = lo.max(-start / slope);
            } else if slope < -1e-12 {
                hi = hi.min(-start / slope);
            } else if start < 0. {
                return 0.;
            }
            if lo > hi {
                return 0.;
            }
        }
        let t = if step.z.abs() > 1e-12 {
            (-a.z / step.z).clamp(lo, hi)
        } else {
            lo
        };
        (0.032 + margin - (a.z + t * step.z).abs()).max(0.)
    }

    // Clip in (blade parameter, translation) space. Each half-plane
    // describes one face of the fixed shield prism. Padding is transverse
    // to the line of combat, so a frontal strike still reaches the face.
    pub(super) fn sword_retreat(self, start: V, end: V, forward: V, buffer: f64) -> f64 {
        let side = self.axis.cross(self.normal);
        let faces: [(V, V); OUTLINE.len() + 2] = std::array::from_fn(|i| {
            if i >= OUTLINE.len() {
                let normal = self.normal * if i == OUTLINE.len() { 1. } else { -1. };
                (-normal, self.center + normal * (0.032 + buffer))
            } else {
                let (x, y) = OUTLINE[i];
                let (u, v) = OUTLINE[(i + 1) % OUTLINE.len()];
                let inward = (side * (y - v) + self.axis * (u - x)).normalize();
                (
                    inward,
                    self.center + side * x + self.axis * y - inward * buffer,
                )
            }
        });
        let planes = faces.map(|(normal, origin)| {
            let z = normal.dot(forward);
            (
                normal.dot(start - origin),
                normal.dot(end - start),
                -z,
                (1. - z * z).max(0.).sqrt(),
            )
        });
        let extent = |padding: f64| {
            let mut poly = [V::ZERO; OUTLINE.len() + 8];
            poly[..4].copy_from_slice(&[V::ZERO, V::X, V::new(1., 0.55, 0.), V::Y * 0.55]);
            let mut count = 4;
            for (constant, along, retreat, lateral) in planes {
                let intercept = constant + lateral * padding;
                if intercept + along.max(0.) + (retreat * 0.55).max(0.) < 0. {
                    return 0.;
                }
                if intercept + along.min(0.) + (retreat * 0.55).min(0.) >= 0. {
                    continue;
                }
                let signed = |p: V| intercept + along * p.x + retreat * p.y;
                let mut result = [V::ZERO; OUTLINE.len() + 8];
                let mut n = 0;
                for i in 0..count {
                    let a = poly[i];
                    let b = poly[(i + 1) % count];
                    let x = signed(a);
                    let y = signed(b);
                    if x >= 0. {
                        result[n] = a;
                        n += 1;
                    }
                    if x * y < 0. {
                        result[n] = a.lerp(b, x / (x - y));
                        n += 1;
                    }
                }
                if n == 0 {
                    return 0.;
                }
                poly = result;
                count = n;
            }
            poly[..count].iter().map(|p| p.y).fold(0., f64::max)
        };
        // The full retreat can be needed as a blade just grazes a rim
        // sideways. Use a continuously tapered transverse envelope so
        // that retreat develops before the point arrives at that rim.
        let radius = 0.14;
        let wide = extent(radius);
        if wide <= 0. {
            return 0.;
        }
        let exact = extent(0.);
        if exact > 0. {
            return wide;
        }
        let mut low = 0.;
        let mut high = radius;
        for _ in 0..7 {
            let middle = (low + high) * 0.5;
            if extent(middle) > 0. {
                high = middle;
            } else {
                low = middle;
            }
        }
        wide * super::smooth(1. - high / radius)
    }

    pub(super) fn support(self, direction: V) -> f64 {
        let side = self.axis.cross(self.normal);
        let depth = direction.dot(self.normal).abs();
        let plate = OUTLINE
            .into_iter()
            .map(|(x, y)| direction.dot(side * x + self.axis * y))
            .fold(0., f64::max)
            + 0.012 * depth;
        let boss = 0.062 * (1. - depth * depth).max(0.).sqrt() + 0.032 * depth;
        plate.max(boss)
    }
}

/// Project the two bevels and bosses onto candidate separating axes.
/// Express the shortest clearance along the line between fighters.
fn separating_axes(a: Panel, b: Panel, forward: V) -> [V; 6] {
    let span = b.center - a.center;
    let face = (a.normal - b.normal).normalize_or(forward);
    let across = span.with_y(0.).with_z(0.).normalize_or(forward);
    [
        forward,
        face,
        a.normal,
        -b.normal,
        span.normalize_or(forward),
        across,
    ]
}

pub(super) fn gap(a: Panel, b: Panel, forward: V) -> f64 {
    let span = b.center - a.center;
    separating_axes(a, b, forward)
        .into_iter()
        .map(|n| span.dot(n) - a.support(n) - b.support(-n))
        .fold(f64::NEG_INFINITY, f64::max)
}

// The full plate, unlike a wrist or elbow, reaches beyond the normal
// body spacing. Separate the cast by the smallest horizontal translation
// that clears the plates and the opposing body volumes.
pub(super) fn shift_apart(poses: &mut [Pose; 2], axis: V, separation: f64) {
    for (i, pose) in poses.iter_mut().enumerate() {
        let shift = axis * (separation * if i == 0 { -0.5 } else { 0.5 });
        pose.frame.hips += shift;
        for sole in &mut pose.soles {
            *sole += shift;
        }
    }
}

pub(super) fn retreat(mut collides: impl FnMut(f64) -> bool, maximum: f64) -> f64 {
    if !collides(0.) {
        return 0.;
    }
    let mut low = 0.;
    let mut high = maximum;
    for _ in 0..10 {
        let mid = (low + high) * 0.5;
        if collides(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

pub(super) fn space(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &super::Bout) {
    let axis = V::Z * f64::from(bout.facing(0));
    let [a, b] = [0, 1].map(|i| panel(&rigs[i], &poses[i]));
    let span = b.center - a.center;
    let margin = 0.004;
    let padding = 0.14;
    let mut separation = 0.45_f64;
    let mut clearance = f64::NEG_INFINITY;
    for n in separating_axes(a, b, axis) {
        let projected = span.dot(n) - a.support(n) - b.support(-n);
        clearance = clearance.max(projected);
        let travel = n.dot(axis);
        let required = margin + padding * (1. - travel * travel).max(0.).sqrt() - projected;
        if required <= 0. {
            separation = 0.;
        } else if travel > 1e-6 {
            separation = separation.min(required / travel);
        }
    }
    separation *= super::smooth((margin + padding - clearance) / padding);
    // The span-derived separating axis can change after translating.
    // Keep the actual panel metric clear at the solved transform.
    let moved = Panel {
        center: b.center + axis * separation,
        ..b
    };
    separation += retreat(
        |d| {
            gap(
                a,
                Panel {
                    center: moved.center + axis * d,
                    ..moved
                },
                axis,
            ) < margin
        },
        0.45,
    );
    shift_apart(poses, axis, separation);
}

// Recheck the actual shield transforms after the foot and anatomy passes.
// A lowered shield can also meet a hand or a raised weapon arm.
pub(super) fn clearance(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &super::Bout) {
    space(poses, rigs, bout);
    let axis = V::Z * f64::from(bout.facing(0));
    let mut separation = 0_f64;
    let hull = [0, 1].map(|i| super::spacing::inner(&rigs[i], &poses[i]));
    for i in 0..2 {
        let j = 1 - i;
        let plate = panel(&rigs[i], &poses[i]);
        let forward = axis * if i == 0 { 1. } else { -1. };
        let mut avoid = |point: V, radius: f64| {
            if point.distance_squared(plate.center) > (0.46 + radius).powi(2) {
                return;
            }
            separation = separation.max(retreat(
                |d| plate.distance(point + forward * d) < radius,
                0.45,
            ));
        };
        for (point, radius) in armed::cores(&rigs[j], &poses[j]) {
            avoid(point, radius - 0.008);
        }
        for segment in hull[j].iter().flatten() {
            for k in 0..=8 {
                avoid(segment.point(f64::from(k) / 8.), segment.radius - 0.006);
            }
        }
    }
    shift_apart(poses, axis, separation);
    if separation > 0. {
        space(poses, rigs, bout);
    }
}

pub(super) fn panel(rig: &Body<'_>, pose: &Pose) -> Panel {
    let arm = rig.arm(pose, 1);
    let f = rig.arms.fore[1].normalize();
    let n = f.cross(rig.arms.upper[1]).normalize();
    let roll = crate::anatomy::roll(pose.frame.q[13], f);
    Panel {
        center: armed::shield(rig, pose),
        axis: arm.fore * -f,
        normal: arm.fore * Q::from_axis_angle(f, roll) * n,
    }
}

/// During the raise from the flank, the lower rim can graze the pelvis
/// before the forearm has turned upright. Swivel the whole support arm
/// slightly out of that contact, retaining the elbow hinge and grip.
pub(super) fn own_clearance(rig: &Body<'_>, pose: &mut Pose, sign: f64) {
    let cores = armed::cores(rig, pose);
    let depth = |pose: &Pose| {
        let shield = panel(rig, pose);
        cores
            .into_iter()
            .map(|(at, radius)| radius - shield.distance(at))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    if depth(pose) <= 0.004 {
        return;
    }
    let arm = rig.arm(pose, 1);
    let lever = panel(rig, pose).center - arm.socket;
    let limb = Limb::arm(rig.arms.upper[1], rig.arms.fore[1]);
    let axes =
        [V::X * sign, V::Z * sign, V::Y].map(|direction| lever.cross(direction).normalize_or(V::Y));
    for angle in [0.02, 0.04, 0.06, 0.09, 0.12] {
        for axis in axes {
            let mut candidate = *pose;
            let turn = Q::from_axis_angle(axis, angle);
            candidate.frame.q[11] = arm.parent.inverse() * turn * arm.parent * pose.frame.q[11];
            limb.constrain(&mut candidate.frame.q[11..14]);
            if depth(&candidate) <= 0.004 {
                pose.frame.q[11..14].copy_from_slice(&candidate.frame.q[11..14]);
                return;
            }
        }
    }
}

fn joints(rig: &Body<'_>, pose: &Pose, upper: V, axis: V, normal: V) -> [Q; 3] {
    let a = rig.arm(pose, 1);
    let u = rig.arms.upper[1];
    let f = rig.arms.fore[1];
    let bind_axis = f.normalize();
    let bind_normal = f.cross(u).normalize();
    // Aim both physical arm segments. Only the forearm's axial rotation
    // goes into q13, so the shield helper follows the full roll without
    // inheriting wrist flexion.
    let axis = -axis;
    let shoulder = align(u, f, upper, axis);
    let hinge = Q::from_rotation_arc(bind_axis, shoulder.inverse() * axis);
    let fore = shoulder * hinge;
    let from = fore * bind_normal;
    let roll = axis.dot(from.cross(normal)).atan2(from.dot(normal));
    let mut q = [
        a.parent.inverse() * shoulder,
        hinge,
        Q::from_axis_angle(bind_axis, roll),
    ];
    Limb::arm(u, f).constrain(&mut q);
    q
}

fn fit(rig: &Body<'_>, pose: &mut Pose, target: V, sign: f64, limit: f64, weight: f64) {
    let face = V::Z * sign;
    let preferred = -V::Y;
    let socket = rig.arm(pose, 1).socket;
    let fore = rig.arms.fore[1].length();
    let upper = rig.arms.upper[1].length();
    let obstacles = armed::cores(rig, pose);
    // Refine around the lowest-cost forearm direction. This is a two-link
    // fit to a plane, with no virtual bone or independently animated panel.
    let mut best = (f64::INFINITY, 0., 0., [Q::IDENTITY; 3]);
    for step in [0.30, 0.10, 0.033] {
        let (cx, cz) = (best.1, best.2);
        for ix in -2..=2 {
            for iz in -2..=2 {
                let x = cx + f64::from(ix) * step;
                let z = cz + f64::from(iz) * step;
                let axis = (preferred + V::new(x * sign, 0., z * sign)).normalize();
                let normal = (face - axis * axis.dot(face)).normalize_or(face);
                let mut center = target;
                let p = Panel {
                    center,
                    axis,
                    normal,
                };
                center.z = (center.z * sign).min(limit - p.support(face)) * sign;
                let aim = center - socket + axis * (fore * 0.57) - normal * 0.177;
                let upper_aim = aim.normalize_or(V::Z * sign);
                let upper_aim = upper_aim
                    .with_z(sign * (upper_aim.z * sign).max(0.22))
                    .normalize();
                let q = joints(rig, pose, upper_aim, axis, normal);
                let mut candidate = *pose;
                candidate.frame.q[11..14].copy_from_slice(&q);
                let actual = panel(rig, &candidate);
                let clearance = obstacles
                    .into_iter()
                    .map(|(at, radius)| (radius + 0.012 - actual.distance(at)).max(0.))
                    .fold(0., f64::max);
                let penetration = (actual.center.z * sign + actual.support(face) - limit).max(0.);
                let error = actual.center.distance_squared(center);
                let invert =
                    (actual.axis.y + 0.89).max(0.) + (0.85 - actual.normal.dot(face)).max(0.);
                let cost = error * 4.
                    + invert * invert * 5.
                    + (1. - actual.normal.dot(face)) * 0.090
                    + (1. - actual.axis.dot(preferred)) * 0.130
                    + clearance * clearance * 25.
                    + penetration * penetration * 30.
                    + (aim.length() - upper).powi(2) * 0.25;
                if cost < best.0 {
                    best = (cost, x, z, q);
                }
            }
        }
    }
    let arm = Limb::arm(rig.arms.upper[1], rig.arms.fore[1]);
    let angles = arm.between(&pose.frame.q[11..14], &best.3, weight);
    pose.frame.q[11..14].copy_from_slice(&angles);
}

pub(super) fn posture(rig: &Body<'_>, pose: &mut Pose, sign: f64, cover: f64) {
    let direction = |x: f64, y: f64, z: f64| V::new(x * sign, y, z * sign);
    let upper = direction(0.24, -0.89, -0.385)
        .lerp(direction(-0.24, -0.861, 0.445), cover)
        .normalize();
    let axis = direction(-0.05, -0.22, -0.97)
        .lerp(direction(0.435, -0.898, -0.045), cover)
        .normalize();
    let face = direction(0.82, -0.58, 0.1)
        .lerp(direction(0., 0., 1.), cover)
        .normalize();
    let normal = (face - axis * face.dot(axis)).normalize();
    let goal = joints(rig, pose, upper, axis, normal);
    pose.frame.q[11..14].copy_from_slice(&goal);
}

pub(super) fn brace(rig: &Body<'_>, pose: &mut Pose, sign: f64, weight: f64) {
    rig.drive(pose, 1, -V::Z * sign * (0.14 * weight));
    let upper = V::new(-0.24 * sign, -0.861, 0.445 * sign)
        .lerp(V::new(-0.55 * sign, -0.77, 0.31 * sign), weight)
        .normalize();
    let axis = V::new(0.435 * sign, -0.898, -0.045 * sign).normalize();
    let facing = V::Z * sign;
    let normal = (facing - axis * axis.dot(facing)).normalize();
    let q = joints(rig, pose, upper, axis, normal);
    pose.frame.q[11..14].copy_from_slice(&q);
}

pub(super) fn bash(
    rig: &Body<'_>,
    pose: &mut Pose,
    target: V,
    sign: f64,
    blocked: bool,
    weight: f64,
) {
    let facing = V::Z * sign;
    let socket = rig.arm(pose, 1).socket;
    // Lean through the shoulder, before the plant pass stabilizes the feet.
    // An upright panel adds the normal offset, and only the upper arm adds
    // significant forward reach.
    let limit = target.z * sign + if blocked { -0.02 } else { 0.018 };
    let forward = (target - rig.torso(pose).0).dot(facing);
    let short = ((target - socket).dot(facing) - rig.arms.upper[1].length() - 0.15).clamp(0., 0.13);
    let retract = (0.49 - forward).clamp(0., 0.15);
    rig.drive(pose, 1, facing * ((short - retract) * weight));
    fit(rig, pose, target, sign, limit, weight);
}

/// Set the strapped plate face-up beside a falling body, keeping its
/// forearm and hand attached. The upper arm reaches outward from the rib cage.
pub(super) fn resting(rig: &Body<'_>, pose: &mut Pose, weight: f64) {
    if weight <= 0. {
        return;
    }
    let turn = rig.torso(pose).1;
    let out = turn * V::X;
    let down = turn * -V::Y;
    let forward = turn * V::Z;
    let upper = (out * 0.82 + down * 0.56).normalize();
    let axis = -(out * 0.90 + down * 0.18 + forward * 0.32).normalize();
    let normal = (V::Y - axis * axis.y).normalize_or(-forward);
    let goal = joints(rig, pose, upper, axis, normal);
    let limb = Limb::arm(rig.arms.upper[1], rig.arms.fore[1]);
    let q = limb.between(&pose.frame.q[11..14], &goal, weight);
    pose.frame.q[11..14].copy_from_slice(&q);
}
