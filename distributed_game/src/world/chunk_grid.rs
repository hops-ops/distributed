//! Content-agnostic open-world chunk grid: coordinates, sizes, neighbour
//! observer sets and seamless border handoffs between adjacent zones.
//!
//! A game tiles the plane into square chunks of [`ChunkGrid::chunk_size`]
//! world units. Chunk `(x, y)` covers
//! `[origin_x + x·size, origin_x + (x+1)·size)` on X and the same on Y.
//! Each chunk is one zone (`{prefix}.{x}.{y}` by default, e.g. `chunk.3.-1`)
//! so a `celld_zone` host can place, hibernate and recover it independently.
//!
//! Nothing here knows about meshes, physics or biomes: a zone asks
//! [`ChunkGrid::observe`] which neighbour chunks a player should watch, and
//! [`ChunkGrid::border_handoff`] when the player has walked far enough into
//! the next chunk to move without a doorway or portal.

use serde::{Deserialize, Serialize};

/// Default Chebyshev radius of a 3×3 observer neighbourhood.
pub const DEFAULT_OBSERVE_RADIUS: u32 = 1;
/// Default distance past a border before a handoff (world units).
pub const DEFAULT_HYSTERESIS: f32 = 0.5;
/// Largest observer radius the grid will expand (caps the neighbour set).
pub const MAX_OBSERVE_RADIUS: u32 = 8;

/// Integer chunk coordinates.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ChunkCoord {
    /// Column.
    pub x: i32,
    /// Row.
    pub y: i32,
}

impl ChunkCoord {
    /// Chunk `(x, y)`.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Chebyshev distance to `other`.
    pub fn chebyshev(self, other: Self) -> u32 {
        self.x.abs_diff(other.x).max(self.y.abs_diff(other.y))
    }
}

/// Axis-aligned square chunk grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChunkGrid {
    /// Edge length of one chunk, in world units. Must be finite and > 0.
    pub chunk_size: f32,
    /// World X of chunk `(0, 0)`'s west edge.
    pub origin_x: f32,
    /// World Y of chunk `(0, 0)`'s south edge.
    pub origin_y: f32,
    /// Zone-id prefix (`chunk` → `chunk.3.-1`).
    pub zone_prefix: String,
}

impl ChunkGrid {
    /// A grid of `chunk_size` with origin `(0, 0)` and prefix `chunk`.
    pub fn new(chunk_size: f32) -> Result<Self, ChunkGridError> {
        Self::with_origin(chunk_size, 0.0, 0.0)
    }

    /// A grid of `chunk_size` whose `(0, 0)` chunk starts at `(origin_x, origin_y)`.
    pub fn with_origin(
        chunk_size: f32,
        origin_x: f32,
        origin_y: f32,
    ) -> Result<Self, ChunkGridError> {
        if !chunk_size.is_finite() || chunk_size <= 0.0 {
            return Err(ChunkGridError::InvalidChunkSize);
        }
        if !origin_x.is_finite() || !origin_y.is_finite() {
            return Err(ChunkGridError::InvalidOrigin);
        }
        Ok(Self {
            chunk_size,
            origin_x,
            origin_y,
            zone_prefix: "chunk".to_string(),
        })
    }

    /// Set the zone-id prefix (`pit` → `pit.0.0`).
    pub fn with_zone_prefix(mut self, prefix: impl Into<String>) -> Result<Self, ChunkGridError> {
        let prefix = prefix.into();
        if prefix.is_empty() || prefix.contains('.') {
            return Err(ChunkGridError::InvalidPrefix);
        }
        self.zone_prefix = prefix;
        Ok(self)
    }

    /// Chunk that contains world point `(x, y)`.
    ///
    /// The axis math runs in `f64` so a finite `f32` position cannot overflow
    /// the divide. A floored index outside `i32` is rejected: Rust's
    /// float-to-int cast would otherwise saturate and map distinct
    /// out-of-range positions onto the same extreme chunk.
    pub fn chunk_at(&self, x: f32, y: f32) -> Result<ChunkCoord, ChunkGridError> {
        if !x.is_finite() || !y.is_finite() {
            return Err(ChunkGridError::InvalidPosition);
        }
        Ok(ChunkCoord {
            x: axis_chunk(x, self.origin_x, self.chunk_size)?,
            y: axis_chunk(y, self.origin_y, self.chunk_size)?,
        })
    }

    /// World position of `chunk`'s origin (west-south corner).
    pub fn origin_of(&self, chunk: ChunkCoord) -> (f32, f32) {
        (
            self.origin_x + chunk.x as f32 * self.chunk_size,
            self.origin_y + chunk.y as f32 * self.chunk_size,
        )
    }

    /// `(x, y)` in `chunk`'s local frame (origin at the west-south corner).
    pub fn local_of(&self, chunk: ChunkCoord, x: f32, y: f32) -> (f32, f32) {
        // Keep the same precision as axis_chunk until the final cast.
        let local = |world: f32, origin: f32, index: i32| {
            let size = f64::from(self.chunk_size);
            let offset = f64::from(world) - f64::from(origin) - f64::from(index) * size;
            if offset < size && offset as f32 == self.chunk_size {
                self.chunk_size.next_down()
            } else {
                offset as f32
            }
        };
        (
            local(x, self.origin_x, chunk.x),
            local(y, self.origin_y, chunk.y),
        )
    }

    /// Zone id of `chunk` (`{prefix}.{x}.{y}`).
    pub fn zone_id(&self, chunk: ChunkCoord) -> String {
        format!("{}.{}.{}", self.zone_prefix, chunk.x, chunk.y)
    }

    /// Parse `{prefix}.{x}.{y}` into a chunk. Other zone ids return `None`.
    pub fn parse_zone_id(&self, zone_id: &str) -> Option<ChunkCoord> {
        let rest = zone_id.strip_prefix(&self.zone_prefix)?.strip_prefix('.')?;
        let (x, y) = rest.split_once('.')?;
        if y.contains('.') {
            return None;
        }
        Some(ChunkCoord {
            x: x.parse().ok()?,
            y: y.parse().ok()?,
        })
    }

    /// Every chunk in the Chebyshev square of `radius` around `center`,
    /// including `center`. Radius is clamped to [`MAX_OBSERVE_RADIUS`].
    pub fn neighborhood(&self, center: ChunkCoord, radius: u32) -> Vec<ChunkCoord> {
        let radius = radius.min(MAX_OBSERVE_RADIUS) as i32;
        let mut out = Vec::with_capacity(((radius * 2 + 1) as usize).pow(2));
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (Some(x), Some(y)) = (center.x.checked_add(dx), center.y.checked_add(dy))
                else {
                    continue;
                };
                out.push(ChunkCoord { x, y });
            }
        }
        out
    }

    /// Neighbour chunks a player in `center` should observe (the
    /// neighbourhood without `center` itself). Radius 1 is the 3×3 ring of
    /// eight adjacent chunks, including diagonals.
    pub fn observe(&self, center: ChunkCoord, radius: u32) -> Vec<ChunkCoord> {
        self.neighborhood(center, radius)
            .into_iter()
            .filter(|chunk| *chunk != center)
            .collect()
    }

    /// Zone ids [`observe`](Self::observe) would subscribe to.
    pub fn observe_zone_ids(&self, center: ChunkCoord, radius: u32) -> Vec<String> {
        self.observe(center, radius)
            .into_iter()
            .map(|chunk| self.zone_id(chunk))
            .collect()
    }

    /// How far `(x, y)` sits outside `chunk` (0 when inside or on the edge).
    pub fn distance_outside(&self, chunk: ChunkCoord, x: f32, y: f32) -> f32 {
        let (ox, oy) = self.origin_of(chunk);
        let dx = if x < ox {
            ox - x
        } else if x >= ox + self.chunk_size {
            x - (ox + self.chunk_size)
        } else {
            0.0
        };
        let dy = if y < oy {
            oy - y
        } else if y >= oy + self.chunk_size {
            y - (oy + self.chunk_size)
        } else {
            0.0
        };
        dx.max(dy)
    }

    /// When a player currently hosted by `current` should move to the chunk
    /// that contains `(x, y)`. `None` while they are still inside `current`
    /// or have not yet cleared `hysteresis` past its border, so a player
    /// oscillating on the line does not bounce between zones. Crossing
    /// needs no doorway: any border of the square is a handoff edge.
    pub fn border_handoff(
        &self,
        current: ChunkCoord,
        x: f32,
        y: f32,
        hysteresis: f32,
    ) -> Result<Option<BorderHandoff>, ChunkGridError> {
        if !hysteresis.is_finite() || hysteresis < 0.0 {
            return Err(ChunkGridError::InvalidHysteresis);
        }
        let target = self.chunk_at(x, y)?;
        if target == current {
            return Ok(None);
        }
        if self.distance_outside(current, x, y) < hysteresis {
            return Ok(None);
        }
        let (local_x, local_y) = self.local_of(target, x, y);
        Ok(Some(BorderHandoff {
            from: current,
            to: target,
            source_zone: self.zone_id(current),
            target_zone: self.zone_id(target),
            local_x,
            local_y,
        }))
    }

    /// Observer set and optional handoff for a player at `(x, y)` hosted by
    /// `current`. Combines [`observe`](Self::observe) around the chunk that
    /// contains the player (so the subscription follows them before the
    /// handoff) with [`border_handoff`](Self::border_handoff).
    pub fn follow(
        &self,
        current: ChunkCoord,
        x: f32,
        y: f32,
        radius: u32,
        hysteresis: f32,
    ) -> Result<ChunkFollow, ChunkGridError> {
        let at = self.chunk_at(x, y)?;
        Ok(ChunkFollow {
            at,
            observe: self.observe(at, radius),
            handoff: self.border_handoff(current, x, y, hysteresis)?,
        })
    }
}

/// A seamless border crossing: the player leaves `from` for `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BorderHandoff {
    /// Chunk the player is leaving.
    pub from: ChunkCoord,
    /// Chunk that now contains the player.
    pub to: ChunkCoord,
    /// Zone id of [`from`](Self::from).
    pub source_zone: String,
    /// Zone id of [`to`](Self::to).
    pub target_zone: String,
    /// Player X in the target chunk's local frame.
    pub local_x: f32,
    /// Player Y in the target chunk's local frame.
    pub local_y: f32,
}

/// What a zone should do for a player at a world position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChunkFollow {
    /// Chunk that contains the player.
    pub at: ChunkCoord,
    /// Neighbour chunks to observe around [`at`](Self::at).
    pub observe: Vec<ChunkCoord>,
    /// Handoff to run, if the player has cleared the current border.
    pub handoff: Option<BorderHandoff>,
}

/// Why a [`ChunkGrid`] operation refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkGridError {
    /// `chunk_size` is not a finite number greater than 0.
    InvalidChunkSize,
    /// Origin is not finite.
    InvalidOrigin,
    /// Zone-id prefix is empty or contains `.`.
    InvalidPrefix,
    /// World position is not finite.
    InvalidPosition,
    /// The floored chunk index does not fit in `i32`.
    OutOfRange,
    /// Hysteresis is negative or not finite.
    InvalidHysteresis,
}

impl std::fmt::Display for ChunkGridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidChunkSize => "chunk_size must be a finite number greater than 0",
            Self::InvalidOrigin => "chunk origin must be finite",
            Self::InvalidPrefix => "zone prefix must be non-empty and contain no '.'",
            Self::InvalidPosition => "world position must be finite",
            Self::OutOfRange => "world position is outside the representable chunk grid",
            Self::InvalidHysteresis => "hysteresis must be a finite number >= 0",
        })
    }
}

impl std::error::Error for ChunkGridError {}

/// Chunk index of one axis. `f64` keeps the divide finite; the result must
/// land in `i32` so later casts cannot saturate.
fn axis_chunk(world: f32, origin: f32, size: f32) -> Result<i32, ChunkGridError> {
    let index = ((f64::from(world) - f64::from(origin)) / f64::from(size)).floor();
    if !index.is_finite() || index < f64::from(i32::MIN) || index > f64::from(i32::MAX) {
        return Err(ChunkGridError::OutOfRange);
    }
    Ok(index as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> ChunkGrid {
        ChunkGrid::new(32.0)
            .unwrap()
            .with_zone_prefix("pit")
            .unwrap()
    }

    #[test]
    fn chunk_at_maps_world_points_onto_half_open_squares() {
        let grid = grid();
        assert_eq!(grid.chunk_at(0.0, 0.0).unwrap(), ChunkCoord::new(0, 0));
        assert_eq!(grid.chunk_at(31.9, 31.9).unwrap(), ChunkCoord::new(0, 0));
        assert_eq!(grid.chunk_at(32.0, 0.0).unwrap(), ChunkCoord::new(1, 0));
        assert_eq!(grid.chunk_at(-0.1, -0.1).unwrap(), ChunkCoord::new(-1, -1));
    }

    #[test]
    fn zone_ids_round_trip_through_the_prefix() {
        let grid = grid();
        let chunk = ChunkCoord::new(3, -1);
        assert_eq!(grid.zone_id(chunk), "pit.3.-1");
        assert_eq!(grid.parse_zone_id("pit.3.-1"), Some(chunk));
        assert_eq!(grid.parse_zone_id("chunk.3.-1"), None);
        assert_eq!(grid.parse_zone_id("pit.3"), None);
    }

    #[test]
    fn observe_radius_one_is_the_eight_adjacent_chunks() {
        let observed = grid().observe(ChunkCoord::new(0, 0), DEFAULT_OBSERVE_RADIUS);
        assert_eq!(observed.len(), 8);
        assert!(observed.contains(&ChunkCoord::new(-1, -1)));
        assert!(observed.contains(&ChunkCoord::new(1, 0)));
        assert!(!observed.contains(&ChunkCoord::new(0, 0)));
        assert_eq!(grid().neighborhood(ChunkCoord::new(0, 0), 1).len(), 9);
    }

    #[test]
    fn observe_zone_ids_name_the_neighbour_zones() {
        let ids = grid().observe_zone_ids(ChunkCoord::new(0, 0), 1);
        assert!(ids.contains(&"pit.1.0".to_string()));
        assert!(ids.contains(&"pit.-1.1".to_string()));
        assert!(!ids.iter().any(|id| id == "pit.0.0"));
    }

    #[test]
    fn border_handoff_waits_for_hysteresis_then_crosses_without_a_doorway() {
        let grid = grid();
        let current = ChunkCoord::new(0, 0);
        assert_eq!(
            grid.border_handoff(current, 31.0, 16.0, DEFAULT_HYSTERESIS)
                .unwrap(),
            None
        );
        // Just past the east edge, still inside the hysteresis band.
        assert_eq!(
            grid.border_handoff(current, 32.2, 16.0, DEFAULT_HYSTERESIS)
                .unwrap(),
            None
        );
        let hop = grid
            .border_handoff(current, 32.5, 16.0, DEFAULT_HYSTERESIS)
            .unwrap()
            .expect("cleared the border");
        assert_eq!(hop.to, ChunkCoord::new(1, 0));
        assert_eq!(hop.target_zone, "pit.1.0");
        assert!((hop.local_x - 0.5).abs() < f32::EPSILON);
        assert!((hop.local_y - 16.0).abs() < f32::EPSILON);
    }

    #[test]
    fn follow_subscribes_around_the_chunk_the_player_is_in() {
        let follow = grid()
            .follow(
                ChunkCoord::new(0, 0),
                32.5,
                16.0,
                DEFAULT_OBSERVE_RADIUS,
                DEFAULT_HYSTERESIS,
            )
            .unwrap();
        assert_eq!(follow.at, ChunkCoord::new(1, 0));
        assert_eq!(follow.observe.len(), 8);
        assert!(follow.handoff.is_some());
    }

    #[test]
    fn rejects_non_positive_chunk_size_and_dotted_prefix() {
        assert_eq!(
            ChunkGrid::new(0.0).unwrap_err(),
            ChunkGridError::InvalidChunkSize
        );
        assert_eq!(
            ChunkGrid::new(32.0)
                .unwrap()
                .with_zone_prefix("pit.room")
                .unwrap_err(),
            ChunkGridError::InvalidPrefix
        );
    }

    #[test]
    fn rejects_positions_whose_chunk_index_does_not_fit_in_i32() {
        let grid = ChunkGrid::new(1.0e-20).unwrap();
        assert_eq!(
            grid.chunk_at(1.0, 0.0).unwrap_err(),
            ChunkGridError::OutOfRange
        );
        assert_eq!(
            grid.chunk_at(-1.0, 0.0).unwrap_err(),
            ChunkGridError::OutOfRange
        );
        let wide = ChunkGrid::new(32.0).unwrap();
        assert_eq!(
            wide.chunk_at(f32::MAX, 0.0).unwrap_err(),
            ChunkGridError::OutOfRange
        );
        assert_eq!(
            wide.chunk_at(f32::MIN, 0.0).unwrap_err(),
            ChunkGridError::OutOfRange
        );
        // A representable extreme still maps, and the local frame stays inside.
        let x = (32.0 * i32::MAX as f32).next_down();
        let last = wide.chunk_at(x, 0.0).unwrap();
        assert_eq!(last.x, i32::MAX - 127);
        assert_eq!(wide.local_of(last, x, 0.0), (0., 0.));
    }

    #[test]
    fn fractional_chunks_keep_local_positions_inside_the_selected_chunk() {
        let grid = ChunkGrid::new(0.1).unwrap();
        let chunk = grid.chunk_at(2., -2.).unwrap();
        assert_eq!(chunk, ChunkCoord::new(19, -20));
        let (x, y) = grid.local_of(chunk, 2., -2.);
        assert!((0.0..grid.chunk_size).contains(&x));
        assert!((0.0..grid.chunk_size).contains(&y));
    }

    #[test]
    fn neighborhoods_skip_unrepresentable_offsets_instead_of_duplicating() {
        let grid = grid();
        let east = grid.neighborhood(ChunkCoord::new(i32::MAX, 0), 1);
        assert_eq!(east.len(), 6);
        assert!(east.contains(&ChunkCoord::new(i32::MAX, 0)));
        assert!(east.contains(&ChunkCoord::new(i32::MAX - 1, 0)));
        assert!(!east.iter().any(|c| c.x < i32::MAX - 1));
        let mut unique = east.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), east.len());

        let corner = grid.observe(ChunkCoord::new(i32::MAX, i32::MAX), 1);
        assert_eq!(corner.len(), 3);
        let observed = grid.observe_zone_ids(ChunkCoord::new(i32::MIN, 0), 1);
        assert_eq!(observed.len(), 5);
        assert!(!observed
            .iter()
            .any(|id| id.contains(&format!("{}", i32::MIN as i64 - 1))));
    }
}
