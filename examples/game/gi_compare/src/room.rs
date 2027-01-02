//! Mob Pit-style comparison room, in three-rs Y-up metres.
//!
//! Two chambers share a doorway. A thin wall stands in the lit chamber so
//! light leaks show. Saturated walls sit beside a strong point light so
//! colour bleeding shows. An alcove sits off the light so dark corners show.

/// Axis-aligned box: centre, full size, sRGB hex colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxPrim {
    /// Centre in Y-up metres.
    pub center: [f32; 3],
    /// Full width, height and depth.
    pub size: [f32; 3],
    /// `0xRRGGBB`.
    pub color: u32,
    /// Solid surfaces cast and receive shadows.
    pub shadow: bool,
}

/// Named camera viewpoints used for matched screenshots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewpoint {
    /// Query-string and HUD name.
    pub name: &'static str,
    /// Eye position.
    pub eye: [f32; 3],
    /// Look-at point.
    pub target: [f32; 3],
}

/// Door opening width, metres.
pub const DOOR_WIDTH: f32 = 1.4;
/// Door opening height, metres.
pub const DOOR_HEIGHT: f32 = 2.2;
/// Thin-wall thickness, metres. Solstice's finest voxels are 20 cm.
pub const THIN_WALL: f32 = 0.08;
/// Room height, metres.
pub const HEIGHT: f32 = 3.2;

/// Static architecture of the comparison room.
#[must_use]
pub fn architecture() -> Vec<BoxPrim> {
    let h = HEIGHT;
    let t = 0.16;
    let mut boxes = vec![
        // Floors and ceilings of the two chambers.
        boxed([0.0, -0.05, 0.0], [8.0, 0.1, 6.0], 0xc4b49a, true),
        boxed([6.2, -0.05, 0.0], [4.4, 0.1, 6.0], 0xb7a48c, true),
        boxed([0.0, h + 0.05, 0.0], [8.0, 0.1, 6.0], 0xd8d2c8, true),
        boxed([6.2, h + 0.05, 0.0], [4.4, 0.1, 6.0], 0xd8d2c8, true),
        // Outer walls.
        boxed([-4.0, h * 0.5, 0.0], [t, h, 6.0], 0xb42318, true),
        boxed([0.0, h * 0.5, -3.0], [8.0, h, t], 0xd9d3c7, true),
        boxed([0.0, h * 0.5, 3.0], [8.0, h, t], 0xd9d3c7, true),
        boxed([8.4, h * 0.5, 0.0], [t, h, 6.0], 0x1f7a3a, true),
        boxed([6.2, h * 0.5, -3.0], [4.4, h, t], 0x1f7a3a, true),
        boxed([6.2, h * 0.5, 3.0], [4.4, h, t], 0x2f6f9f, true),
    ];
    boxes.extend(door_wall());
    boxes.extend(thin_wall());
    boxes.extend(alcove());
    boxes
}

/// Divider between the chambers, with a doorway centred on z = 0.
#[must_use]
pub fn door_wall() -> Vec<BoxPrim> {
    let h = HEIGHT;
    let t = 0.16;
    let x = 4.0;
    let side = (6.0 - DOOR_WIDTH) * 0.5;
    let lintel = h - DOOR_HEIGHT;
    vec![
        boxed(
            [x, h * 0.5, -(DOOR_WIDTH * 0.5 + side * 0.5)],
            [t, h, side],
            0xcfc6b8,
            true,
        ),
        boxed(
            [x, h * 0.5, DOOR_WIDTH * 0.5 + side * 0.5],
            [t, h, side],
            0xcfc6b8,
            true,
        ),
        boxed(
            [x, DOOR_HEIGHT + lintel * 0.5, 0.0],
            [t, lintel, DOOR_WIDTH],
            0xcfc6b8,
            true,
        ),
    ]
}

/// 8 cm wall that should leak under 20 cm voxels and stay opaque to probes.
#[must_use]
pub fn thin_wall() -> Vec<BoxPrim> {
    vec![boxed(
        [1.2, HEIGHT * 0.5, -1.35],
        [THIN_WALL, HEIGHT, 2.4],
        0xe8dcc8,
        true,
    )]
}

/// Recess behind the red wall's inner corner, away from the point light.
#[must_use]
pub fn alcove() -> Vec<BoxPrim> {
    let h = HEIGHT;
    vec![
        boxed([-2.7, h * 0.5, -2.15], [0.12, h, 1.5], 0x8a8175, true),
        boxed([-3.35, h * 0.5, -1.45], [1.3, h, 0.12], 0x8a8175, true),
    ]
}

/// Strong light that changes colour and intensity during the loop.
#[must_use]
pub fn light_pose(time: f32) -> ([f32; 3], [f32; 3], f32) {
    let pulse = 0.55 + 0.45 * (time * 0.7).sin();
    let warm = 0.5 + 0.5 * (time * 0.35).sin();
    let color = [1.0, 0.72 + 0.2 * warm, 0.45 + 0.4 * (1.0 - warm)];
    ([-1.6, 2.55, 0.4], color, 18.0 + 22.0 * pulse)
}

/// Moving crate pose. Colour is saturated so bounce and trails show.
#[must_use]
pub fn mover_pose(time: f32) -> ([f32; 3], [f32; 3]) {
    let x = -0.4 + 1.6 * (time * 0.55).sin();
    let z = 1.15 + 0.55 * (time * 0.55).cos();
    ([x, 0.35, z], [0.7, 0.7, 0.7])
}

/// Viewpoints for matched screenshots, in Y-up metres.
#[must_use]
pub fn viewpoints() -> [Viewpoint; 5] {
    [
        Viewpoint {
            name: "doorway",
            eye: [1.6, 1.55, 0.15],
            target: [5.4, 1.2, 0.0],
        },
        Viewpoint {
            name: "thin-wall",
            eye: [-0.4, 1.5, 0.9],
            target: [1.2, 1.3, -1.3],
        },
        Viewpoint {
            name: "bleed",
            eye: [-1.8, 1.45, 1.6],
            target: [-3.6, 1.2, 0.2],
        },
        Viewpoint {
            name: "corner",
            eye: [-1.4, 1.4, -0.4],
            target: [-3.2, 0.9, -2.1],
        },
        Viewpoint {
            name: "mover",
            eye: [0.8, 1.7, 2.4],
            target: [-0.2, 0.4, 1.1],
        },
    ]
}

fn boxed(center: [f32; 3], size: [f32; 3], color: u32, shadow: bool) -> BoxPrim {
    BoxPrim {
        center,
        size,
        color,
        shadow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_wall_is_thinner_than_solstice_finest_voxels() {
        const { assert!(THIN_WALL < 0.2) };
        let wall = thin_wall();
        assert_eq!(wall.len(), 1);
        assert_eq!(wall[0].size[0], THIN_WALL);
    }

    #[test]
    fn doorway_leaves_a_gap_a_camera_can_see_through() {
        let pieces = door_wall();
        assert_eq!(pieces.len(), 3);
        let opening = DOOR_WIDTH;
        assert!(opening > 1.0);
        assert!(pieces.iter().all(|piece| piece.center[0] == 4.0));
    }

    #[test]
    fn architecture_includes_coloured_walls_and_an_alcove() {
        let boxes = architecture();
        assert!(boxes.iter().any(|b| b.color == 0xb42318));
        assert!(boxes.iter().any(|b| b.color == 0x1f7a3a));
        assert!(boxes.len() > 12);
    }

    #[test]
    fn mover_and_light_change_over_time() {
        let a = mover_pose(0.0);
        let b = mover_pose(1.5);
        assert_ne!(a.0, b.0);
        let light_a = light_pose(0.0);
        let light_b = light_pose(1.5);
        assert_ne!(light_a.2, light_b.2);
        assert_ne!(light_a.1, light_b.1);
    }

    #[test]
    fn viewpoints_cover_the_required_artifacts() {
        let names: Vec<_> = viewpoints().iter().map(|v| v.name).collect();
        assert_eq!(names, ["doorway", "thin-wall", "bleed", "corner", "mover"]);
    }
}
