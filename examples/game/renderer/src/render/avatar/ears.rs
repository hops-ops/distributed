//! How thick an ear is, for the light behind it.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;

/// No light gets through more than this, metres.
pub const THICK: f64 = 0.007;

/// How far it is from a place on the skin, straight inward, to where the skin ends on the
/// other side. No edge of the skin may be longer than 2 cm: those of the faces are up to 15 mm.
pub fn thickness(place: Vector3, inward: Vector3, skin: &[[Vector3; 3]]) -> f64 {
    let mut nearest = THICK;
    for &[a, b, c] in skin {
        // Most of the head is out of reach. This is 13 million triangles for one face.
        if place.distance_squared(a) > 0.03 * 0.03 {
            continue;
        }
        // Moeller and Trumbore's test. The skin that it leaves by faces along the ray.
        let (ab, ac) = (b - a, c - a);
        let across = inward.cross(ac);
        let facing = ab.dot(across);
        if facing > -1e-12 {
            continue;
        }
        let u = (place - a).dot(across) / facing;
        let over = (place - a).cross(ab);
        let v = inward.dot(over) / facing;
        let far = ac.dot(over) / facing;
        if u >= 0. && v >= 0. && u + v <= 1. && far > 0. {
            nearest = nearest.min(far);
        }
    }
    nearest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ear_is_as_thick_as_the_way_out_of_it() {
        // Its near side at x = 0, and its far side 4 mm on.
        let cm = |x, y, z| 0.01 * Vector3::new(x, y, z);
        let near = [cm(0., 1., -1.), cm(0., -1., -1.), cm(0., 0., 1.)];
        let far = [cm(0.4, -1., -1.), cm(0.4, 1., -1.), cm(0.4, 0., 1.)];
        let measure = |skin: &[_]| thickness(Vector3::ZERO, Vector3::X, skin);
        assert!((measure(&[near, far]) - 0.004).abs() < 1e-9);
        // Skin that faces the ray is a way in, not a way out.
        let [a, b, c] = far;
        assert_eq!(measure(&[near, [b, a, c]]), THICK);
        // Neither does it end behind the place, nor beside it.
        assert_eq!(measure(&[far.map(|p| p - cm(1., 0., 0.))]), THICK);
        assert_eq!(measure(&[far.map(|p| p + cm(0., 1.5, 0.))]), THICK);
    }
}
