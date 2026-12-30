//! Shared control record for the separate renderer and sound Wasm modules.
//! The original 45 weather, thunder, fire and footfall values stay fixed.
// In airfield mode the control stream is 3 listener values followed by
// four sources in tail-number order, precipitation and airflow. The
// airfield shares the normal allocation. No worklet ABI change.
pub const ENGINE_START: usize = 3;
pub const ENGINE_WIDTH: usize = 16;
pub const CABIN_RAIN: usize = ENGINE_START + 4 * ENGINE_WIDTH;
pub const WING_LOAD: usize = CABIN_RAIN + 1;
pub const PASS_HEIGHT: usize = WING_LOAD + 1;
pub const SLIP: usize = PASS_HEIGHT + 1;
pub const FIRE_END: usize = 40;
pub const CONTACT_END: usize = FIRE_END + 5;
// Contact IDs remain exact positive u16 values. The top two bits describe
// the gait and the low 14 bits cycle through 1..=16383. Zero means idle.
pub const STROKE: u16 = 1 << 14;
pub const LANDING: u16 = 1 << 15;
pub const CONTACT_KIND: u16 = STROKE | LANDING;
pub const FALL_END: usize = CONTACT_END + 6;
pub const SURF_END: usize = FALL_END + 2;
pub const SKIFF_END: usize = SURF_END + 2;
pub const WATER_END: usize = SKIFF_END + 2;
pub const FORGE_SLOTS: usize = 2;
pub const FORGE_WIDTH: usize = 9;
pub const ROAD_START: usize = WATER_END + FORGE_SLOTS * FORGE_WIDTH;
pub const ROAD_SLOTS: usize = 2;
pub const ROAD_WIDTH: usize = 12;
pub const IMPACT_START: usize = ROAD_START + ROAD_SLOTS * ROAD_WIDTH;
pub const IMPACT_WIDTH: usize = 5;
pub const IMPACT_SLOTS: usize = 3;
pub const FRAME_LEN: usize = IMPACT_START + IMPACT_SLOTS * IMPACT_WIDTH;

// Contact timbres. The wire format doesn't depend on a particular block's
// ordering of pedestrians or props.
pub const BODY: u8 = 1;
pub const PANEL: u8 = 2;
pub const WALL: u8 = 3;
pub const WOOD: u8 = 4;
pub const POST: u8 = 5;
pub const PIPE: u8 = 6;
pub const HINGE: u8 = 7;
pub const LATCH: u8 = 8;
pub const HANDLE: u8 = 9;
pub const SLAM: u8 = 10;

pub const CAR: u8 = 1;
pub const TRUCK: u8 = 2;
pub const MOTORCYCLE: u8 = 3;
pub const MOPED: u8 = 4;
pub const BICYCLE: u8 = 5;
pub const BOARD: u8 = 6;
pub const SKATES: u8 = 7;

// Negative impact materials belong to the local companion. Existing
// receivers clamp them to silence. Low three bits identify the surface.
pub mod paw {
    pub const DOG: u8 = 8;
    pub const CAT: u8 = 16;
    pub const GOAT: u8 = 24;
    pub const SURFACE: u8 = 7;
    pub const FIRM: u8 = 0;
    pub const LOOSE: u8 = 1;
    pub const SNOW: u8 = 2;
    pub const WADE: u8 = 3;
    pub const SHAKE: u8 = 4;
}
