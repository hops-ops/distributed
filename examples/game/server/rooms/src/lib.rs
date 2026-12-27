//! **Mob Pit rooms**: a near-infinite seeded grid of rooms (`pit.<x>.<y>`)
//! joined by doorways, one zone per room ([`zone`]).
//!
//! On celld every room is a Durable Object (`celld` feature: [`celld`]
//! implements `distributed_game::celld_zone::CelldZone` for the zone; the
//! cells worker declares the class). celld decides where each room runs;
//! the rooms neither know nor care. A room that empties goes dormant, then
//! hibernates with its mobs; coming back restores them. Kills settle as
//! facts in the killer's Crawler cell from any room.
//!
//! The room contents (biome, danger, mobs) come from
//! `game_sim::mobpit::pit_room`, the same code the browser runs as
//! WebAssembly.

#[cfg(all(feature = "celld", target_arch = "wasm32"))]
pub mod celld;
pub mod seams;
pub mod zone;

pub use game_sim::mobpit::{
    arms::yard::practice as training_room, parse_room, pit_room, room_zone, PitRoomContext,
    PitRoomLayout, DEFAULT_SEED, DOOR_HALF,
};
pub use zone::*;

/// The room every player starts in.
pub const ENTRANCE: &str = "pit.0.0";

/// Mob Pit rooms as a [`distributed_game::world::chunk_grid::ChunkGrid`].
///
/// Room `(x, y)` is chunk `(x, y)` with prefix `pit`, so `pit.0.0` is the
/// entrance. Doorway handoff stays on the room walls; this grid names the
/// same zones and the 3×3 streaming neighbourhood.
pub fn room_grid() -> distributed_game::world::chunk_grid::ChunkGrid {
    let size = game_sim::mobpit::ROOM_SIZE;
    distributed_game::world::chunk_grid::ChunkGrid::with_origin(size, -size / 2., -size / 2.)
        .and_then(|grid| grid.with_zone_prefix("pit"))
        .expect("pit room grid")
}

/// Zone ids of `zone_id` and its Chebyshev neighbourhood, including itself.
pub fn streaming_rooms(zone_id: &str, radius: u32) -> Vec<String> {
    let Some((x, y)) = parse_room(zone_id) else {
        return Vec::new();
    };
    let grid = room_grid();
    let center = distributed_game::world::chunk_grid::ChunkCoord::new(x, y);
    let mut rooms = vec![grid.zone_id(center)];
    rooms.extend(
        grid.observe_zone_ids(center, radius)
            .into_iter()
            .filter(|id| parse_room(id).is_some()),
    );
    rooms
}
/// Env var / CLI name of the rooms' world seed.
pub const SEED_VAR: &str = "MOBPIT_SEED";
