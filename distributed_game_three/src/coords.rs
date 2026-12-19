//! Game floor coordinates versus three-rs Y-up.

use crate::math::{Quat, Vec3};

/// Game `(x, y)` on the floor with height `up` → three-rs `(x, up, y)`.
#[must_use]
pub const fn game_to_three(x: f64, up: f64, y: f64) -> Vec3 {
    Vec3::new(x, up, y)
}

/// Inverse of [`game_to_three`]: `(three.x, three.z, three.y)`.
#[must_use]
pub const fn three_to_game(v: Vec3) -> (f64, f64, f64) {
    (v.x, v.z, v.y)
}

/// Game yaw 0 faces +x. Positive yaw turns toward +game y (+three Z).
/// The renderer stores `Quaternion::from_rotation_y(-face)`.
#[must_use]
pub fn yaw_to_quaternion(face: f64) -> Quat {
    Quat::from_rotation_y(-face)
}

/// World position of a room-local point. Room `(rx, ry)` sits at
/// `(rx, ry) * room_size` on the floor.
#[must_use]
pub fn room_to_world(
    rx: i32,
    ry: i32,
    local_x: f64,
    up: f64,
    local_y: f64,
    room_size: f64,
) -> Vec3 {
    game_to_three(
        (rx as f64) * room_size + local_x,
        up,
        (ry as f64) * room_size + local_y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_to_three_maps_floor_y_onto_three_z() {
        let v = game_to_three(3.0, 1.6, -2.0);
        assert_eq!(v, Vec3::new(3.0, 1.6, -2.0));
        assert_eq!(three_to_game(v), (3.0, -2.0, 1.6));
    }

    #[test]
    fn yaw_zero_is_identity_so_plus_x_stays_forward() {
        let q = yaw_to_quaternion(0.0);
        assert!((q.w - 1.0).abs() < 1e-12);
        assert!(q.y.abs() < 1e-12);
    }

    #[test]
    fn room_to_world_offsets_by_room_size() {
        let v = room_to_world(2, -1, 4.0, 0.5, 3.0, 40.0);
        assert_eq!(v, Vec3::new(84.0, 0.5, -37.0));
    }
}
