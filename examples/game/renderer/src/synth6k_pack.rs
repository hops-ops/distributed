//! Packed Synth-6K upload layout shared by the WebGPU renderer and native tests.
//!
//! The browser baker writes one blob: a 24-byte header followed by terrain
//! arrays and the masonry / cobble maps, then the same maps in half, quarter and
//! eighth size. Compressed maps are tightly packed
//! 4×4 blocks (16 bytes each). Uncompressed maps are RGBA8.

/// Terrain layers, in shader order: grass, sand, mud, moss, rock, snow.
pub const TERRAIN_LAYERS: u32 = 6;
/// Header: magic, side, format, terrain layers, flags, reserved.
pub const HEADER_BYTES: usize = 24;
pub const MAGIC: &[u8; 4] = b"S6K1";
pub const FORMAT_RGBA8: u32 = 0;
pub const FORMAT_BC7: u32 = 1;
pub const FORMAT_ASTC: u32 = 2;
/// wall albedo, wall normal, floor albedo, floor normal.
pub const HERO_MAPS: u32 = 4;
/// Sizes of every map, each half as wide as the one before.
pub const LEVELS: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub side: u32,
    pub format: u32,
    pub terrain_layers: u32,
    pub flags: u32,
}

impl Header {
    pub fn map_bytes(self) -> Result<usize, &'static str> {
        map_bytes(self.side, self.format)
    }

    pub fn payload_bytes(self) -> Result<usize, &'static str> {
        let map = self.map_bytes()?;
        let layers = self.terrain_layers as usize;
        let full = map
            .checked_mul(layers * 2 + HERO_MAPS as usize)
            .ok_or("Synth-6K pack is too large")?;
        Ok((0..LEVELS).map(|level| full >> (2 * level)).sum())
    }

    pub fn total_bytes(self) -> Result<usize, &'static str> {
        HEADER_BYTES
            .checked_add(self.payload_bytes()?)
            .ok_or("Synth-6K pack is too large")
    }
}

pub fn map_bytes(side: u32, format: u32) -> Result<usize, &'static str> {
    if !side.is_power_of_two() || !(64..=1024).contains(&side) {
        return Err("Synth-6K map side must be a power of two in 64..=1024");
    }
    match format {
        FORMAT_RGBA8 => Ok(side as usize * side as usize * 4),
        FORMAT_BC7 | FORMAT_ASTC => {
            if !side.is_multiple_of(4) {
                return Err("Compressed Synth-6K maps must be 4×4 aligned");
            }
            let blocks = (side / 4) as usize;
            Ok(blocks * blocks * 16)
        }
        _ => Err("Unknown Synth-6K texture format"),
    }
}

pub fn parse(data: &[u8]) -> Result<Header, &'static str> {
    if data.len() < HEADER_BYTES {
        return Err("Synth-6K pack is truncated");
    }
    if &data[..4] != MAGIC {
        return Err("Synth-6K pack magic mismatch");
    }
    let read = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let header = Header {
        side: read(4),
        format: read(8),
        terrain_layers: read(12),
        flags: read(16),
    };
    if header.terrain_layers != TERRAIN_LAYERS {
        return Err("Synth-6K terrain layer count mismatch");
    }
    if data.len() != header.total_bytes()? {
        return Err("Synth-6K pack length mismatch");
    }
    Ok(header)
}

pub fn format_name(format: u32) -> &'static str {
    match format {
        FORMAT_BC7 => "bc7",
        FORMAT_ASTC => "astc",
        _ => "rgba8",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(side: u32, format: u32) -> Vec<u8> {
        let header = Header {
            side,
            format,
            terrain_layers: TERRAIN_LAYERS,
            flags: 1,
        };
        let mut data = vec![0; header.total_bytes().unwrap()];
        data[..4].copy_from_slice(MAGIC);
        data[4..8].copy_from_slice(&side.to_le_bytes());
        data[8..12].copy_from_slice(&format.to_le_bytes());
        data[12..16].copy_from_slice(&TERRAIN_LAYERS.to_le_bytes());
        data[16..20].copy_from_slice(&1u32.to_le_bytes());
        data
    }

    #[test]
    fn rgba_and_bc7_packs_round_trip() {
        let rgba = pack(64, FORMAT_RGBA8);
        let header = parse(&rgba).unwrap();
        assert_eq!(header.side, 64);
        assert_eq!(header.format, FORMAT_RGBA8);
        assert_eq!(header.map_bytes().unwrap(), 64 * 64 * 4);

        let bc7 = pack(64, FORMAT_BC7);
        let header = parse(&bc7).unwrap();
        assert_eq!(header.format, FORMAT_BC7);
        assert_eq!(header.map_bytes().unwrap(), 16 * 16 * 16);
        assert_eq!(format_name(FORMAT_ASTC), "astc");
    }

    #[test]
    fn rejects_truncated_or_mismatched_packs() {
        assert!(parse(b"S6K1").is_err());
        let mut bad = pack(64, FORMAT_RGBA8);
        bad[0] = b'X';
        assert!(parse(&bad).is_err());
        let mut short = pack(64, FORMAT_RGBA8);
        short.pop();
        assert!(parse(&short).is_err());
        assert!(map_bytes(48, FORMAT_RGBA8).is_err());
    }
}
