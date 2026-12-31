//! A small lookup beside the water material. Only edited rooms need a
//! tile and a write. Mesh indices and the spectral ocean remain resident
//! while a pond drains, a bank gives way or a spring seeps in.
use super::*;
use game_sim::mobpit::earth::Pools;

const LOOKUP: usize = 32 * 32;
const SLOTS: usize = 49;
const SIDE: usize = 81;
const CELLS: usize = SIDE * SIDE;
const WORDS: usize = 1 + CELLS;
pub(super) const SHADER: &str = include_str!("pools.wgsl");

struct Tile {
    ctx: PitRoomContext,
    sample: Pools,
    last: Vec<u16>,
}

impl Tile {
    fn key(&self) -> usize {
        self.ctx.y.rem_euclid(32) as usize * 32 + self.ctx.x.rem_euclid(32) as usize
    }

    fn frame(&mut self, terrain: &RoomTerrain, time: f32) -> Vec<u8> {
        let mut bytes = vec![0; WORDS * 4];
        bytes[0..4].copy_from_slice(&time.to_le_bytes());
        let frame = crate::hydrology::pool_heights(terrain, &self.sample);
        for (i, &next) in frame.iter().enumerate() {
            let old = self.last.get(i).copied().filter(|&v| v > 0).unwrap_or(next);
            let word = u32::from(old) | (u32::from(next) << 16);
            let at = 4 * (1 + i);
            bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        self.last = frame;
        bytes
    }
}

pub(super) struct PoolAtlas {
    pub buffer: GpuBuffer,
    slots: Vec<Option<Tile>>,
}

impl PoolAtlas {
    pub fn new(gpu: &GpuApp) -> Result<Self, String> {
        let buffer = GpuBuffer::zeroed(
            gpu.renderer(),
            (4 * (LOOKUP + SLOTS * WORDS)) as u64,
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            buffer,
            slots: Vec::new(),
        })
    }

    pub fn sync(
        &mut self,
        gpu: &GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        time: f32,
    ) -> Result<(), String> {
        let write = |word: usize, data: &[u8]| {
            self.buffer
                .write(gpu.renderer(), (word * 4) as u64, data)
                .map_err(|e| e.to_string())
        };
        for slot in &mut self.slots {
            if let Some(tile) = slot {
                if rooms
                    .get(&(tile.ctx.x, tile.ctx.y))
                    .is_none_or(|r| r.context != tile.ctx || r.dry.pools().is_empty())
                {
                    write(tile.key(), &0u32.to_le_bytes())?;
                    *slot = None;
                }
            }
        }
        for room in rooms.values().filter(|r| !r.dry.pools().is_empty()) {
            let sample = room.dry.pools();
            let pos = self
                .slots
                .iter()
                .position(|t| t.as_ref().is_some_and(|t| t.ctx == room.context));
            let slot = match pos {
                Some(i) => i,
                None => {
                    let i = self
                        .slots
                        .iter()
                        .position(Option::is_none)
                        .unwrap_or(self.slots.len());
                    if i >= SLOTS {
                        continue;
                    }
                    if i == self.slots.len() {
                        self.slots.push(None);
                    }
                    let tile = Tile {
                        ctx: room.context,
                        sample: Pools::default(),
                        last: Vec::new(),
                    };
                    write(tile.key(), &((LOOKUP + i * WORDS) as u32).to_le_bytes())?;
                    self.slots[i] = Some(tile);
                    i
                }
            };
            let tile = self.slots[slot].as_mut().unwrap();
            if tile.sample.same_observation(sample) {
                continue;
            }
            tile.sample = sample.clone();
            let bed = room.dry.water_bed(&room.terrain);
            let data = tile.frame(&bed, time);
            write(LOOKUP + slot * WORDS, &data)?;
        }
        Ok(())
    }
}
