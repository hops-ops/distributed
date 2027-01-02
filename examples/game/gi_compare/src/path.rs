//! Closed camera path through the comparison room.

use crate::room::{viewpoints, Viewpoint};

/// Seconds for one loop of the scripted path.
pub const LOOP_SECONDS: f32 = 16.0;

/// Eye and look-at at `time` seconds, looping every [`LOOP_SECONDS`].
#[must_use]
pub fn sample(time: f32) -> ([f32; 3], [f32; 3]) {
    let views = viewpoints();
    let n = views.len() as f32;
    let u = (time / LOOP_SECONDS).rem_euclid(1.0) * n;
    let i = u.floor() as usize % views.len();
    let j = (i + 1) % views.len();
    let t = smooth(u.fract());
    (
        lerp3(views[i].eye, views[j].eye, t),
        lerp3(views[i].target, views[j].target, t),
    )
}

/// Viewpoint whose name matches, if any.
#[must_use]
pub fn named(name: &str) -> Option<Viewpoint> {
    viewpoints().into_iter().find(|view| view.name == name)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_starts_on_the_doorway_viewpoint() {
        let (eye, target) = sample(0.0);
        let door = named("doorway").unwrap();
        assert_eq!(eye, door.eye);
        assert_eq!(target, door.target);
    }

    #[test]
    fn path_loops() {
        let a = sample(0.25);
        let b = sample(0.25 + LOOP_SECONDS);
        assert!((a.0[0] - b.0[0]).abs() < 1e-5);
        assert!((a.1[2] - b.1[2]).abs() < 1e-5);
    }
}
