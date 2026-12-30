//! Intersect the sight line in each object's own coordinates. The camera
//! springs back out after passing a wing or wall, but retracts immediately.
use super::*;

fn intersect(origin: V, ray: V, center: V, extent: V) -> f64 {
    let q = center - origin;
    let mut enter = 0f64;
    let mut leave = 1f64;
    for (s, d, r) in [
        (q.x, ray.x, extent.x),
        (q.y, ray.y, extent.y),
        (q.z, ray.z, extent.z),
    ] {
        if d.abs() < 1e-8 {
            if s.abs() > r {
                return 1.;
            }
            continue;
        }
        let a = (s - r) / d;
        let b = (s + r) / d;
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
        if leave < enter {
            return 1.;
        }
    }
    if enter <= 0. {
        1.
    } else {
        enter
    }
}

fn hull(craft: Sample, origin: V, ray: V) -> f64 {
    let q = craft.ride().rotation.inverse();
    let start = q * (origin - craft.at);
    let local = q * ray;
    let hit = |x, y, z, w, h, l| intersect(start, local, V::new(x, y, z), V::new(w, h, l));
    match kind(craft.pilot.slot) {
        Kind::Helicopter => hit(0., 1.31, 0., 1.55, 1.07, 1.03)
            .min(hit(1.53, 1.21, 0., 0.68, 0.74, 0.81))
            .min(hit(-3.67, 1.54, 0., 2.97, 0.43, 0.42)),
        Kind::Plane => hit(0.32, 1.37, 0., 1.53, 0.96, 0.68)
            .min(hit(1.88, 1.27, 0., 0.66, 0.55, 0.56))
            .min(hit(-2.84, 1.4, 0., 1.85, 0.36, 0.36))
            .min(hit(0.24, 2.32, 0., 0.92, 0.14, 5.56)),
    }
}

pub(super) fn fraction(
    seed: u32,
    origin: V,
    eye: V,
    fleet: &[Aircraft],
    own: Option<usize>,
) -> f64 {
    let ray = eye - origin;
    let length = ray.length();
    if length < 0.05 {
        return 1.;
    }
    let mut scale = 1f64;
    for (i, craft) in fleet.iter().enumerate() {
        if Some(i) != own && craft.present() && craft.pose.at.distance(origin) < length + 9. {
            scale = scale.min(hull(craft.pose, origin, ray));
        }
    }
    let x = origin.x as f32;
    let y = -origin.z as f32;
    let mut test = |b: &islands::Building| {
        if b.distance(x, y) > length as f32 + 1. {
            return;
        }
        let h = f64::from(b.height);
        let [a, c] = b.center;
        let top = f64::from(islands::terrain(seed, a, c)) + h;
        let center = V::new(a.into(), top - h * 0.5 - 1., -f64::from(c));
        scale = scale.min(intersect(
            origin,
            ray,
            center,
            V::new(f64::from(b.half[0]), h * 0.5 + 1., f64::from(b.half[1])),
        ));
    };
    islands::HANGARS
        .iter()
        .chain(&islands::STRUCTURES)
        .for_each(&mut test);
    if islands::west::near_market(x, y, length as f32 + 1.) {
        islands::west::district(seed, |lots| {
            for lot in lots {
                test(&lot.shell);
            }
        });
    }
    if origin.y.min(eye.y) < 220. {
        let n = (length / 1.75).ceil();
        for i in 1..(n * scale).ceil() as i32 {
            let t = f64::from(i) / n;
            let post = origin + ray * t;
            if f64::from(islands::terrain(seed, post.x as f32, -post.z as f32)) + 0.18 > post.y {
                scale = t;
                break;
            }
        }
    }
    if scale < 1. {
        ((scale * length - 0.27).max(0.53) / length).min(1.)
    } else {
        1.
    }
}
