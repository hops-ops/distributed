//! A fixed-capacity trail draw for the authority's active ember flights.
//! Each particle is reconstructed from a room-relative source and landing.
//! There is no simulation step or separate gameplay event in this pass.
use super::*;

const PATHS: usize = 48;
const FRAGMENTS: u32 = 7;
const BYTES: usize = 48;

struct Flight {
    from: Vector3,
    to: Vector3,
    progress: f32,
    heat: f32,
    wind: [f32; 2],
    seed: u32,
    distance: f64,
}

pub(super) struct Trails {
    batch: Object3D,
    buffer: GpuBuffer,
    visible: bool,
    flights: Vec<Flight>,
    bytes: Vec<u8>,
}

impl Trails {
    pub(super) async fn new(gpu: &mut GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let buffer = GpuBuffer::zeroed(gpu.renderer(), (PATHS * BYTES) as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let shader = ShaderProgram::new(
            gpu.renderer(),
            concat!(
                include_str!("../climate.wgsl"),
                "\n",
                include_str!("firebrands.wgsl")
            ),
            &[climate, &buffer],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mesh = environment::cards([[0.; 3]])?;
        mesh.instance_count = Some(PATHS as u32 * FRAGMENTS);
        let batch = environment::transparent_mesh(gpu, shader, mesh, 9)?;
        Ok(Self {
            batch,
            buffer,
            visible: false,
            flights: Vec::with_capacity(PATHS),
            bytes: vec![0; BYTES * PATHS],
        })
    }

    pub(super) fn advance(
        &mut self,
        gpu: &mut GpuApp,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        listener: Vector3,
        clock: &life::Clock,
    ) -> Result<(), String> {
        let now = clock.seconds;
        self.flights.clear();
        if !clock.reduced && now > 0. {
            for (key, room) in rooms
                .iter()
                .filter(|(_, r)| r.landscape.is_some() && !r.living.airborne.is_empty())
            {
                let origin = gpu
                    .scene()
                    .get(room.root)
                    .map_err(|e| e.to_string())?
                    .position;
                if origin.distance(listener) > 74. {
                    continue;
                }
                for (event, progress) in room.living.airborne.live(now) {
                    let ((dx, dy), target) = event.landing();
                    let Some(other) = rooms.get(&(key.0 + dx, key.1 + dy)) else {
                        continue;
                    };
                    let Some((p, tree)) = burn_point(room, event.from) else {
                        continue;
                    };
                    let Some((q, _)) = burn_point(other, target) else {
                        continue;
                    };
                    let Some((launch, _)) = room.terrain.surface(p[0], p[1]) else {
                        continue;
                    };
                    let Some((landing, _)) = other.terrain.surface(q[0], q[1]) else {
                        continue;
                    };
                    let bed = other.living.field.at(living::uv(q));
                    let wind = Front::at(room.context.seed, living::world(&room.context, p), now);
                    let rise = if tree { 1.48 } else { 0.74 };
                    let from = origin
                        + Vector3::new(p[0].into(), f64::from(launch) + rise, -f64::from(p[1]));
                    let to = origin
                        + Vector3::new(
                            f64::from(q[0] + dx as f32 * ROOM_SIZE),
                            f64::from(landing.max(bed)) + 0.1,
                            -f64::from(q[1] + dy as f32 * ROOM_SIZE),
                        );
                    let distance = listener.distance(from).min(listener.distance(to));
                    if distance > 48. {
                        continue;
                    }
                    let wet = (wind.rain
                        + if bed > landing {
                            progress * progress
                        } else {
                            0.
                        })
                    .min(1.);
                    let heat = event.heat * (1. - wet * 0.84);
                    let seed = grid::mix(
                        room.context.seed,
                        17_000 + (event.from * 128 + target) as u32,
                        key.0,
                        key.1,
                    );
                    let path = Flight {
                        from,
                        to,
                        distance,
                        progress,
                        heat,
                        wind: [wind.wind[0], -wind.wind[1]],
                        seed,
                    };
                    if self.flights.len() < PATHS {
                        self.flights.push(path);
                    } else if let Some(far) = self
                        .flights
                        .iter_mut()
                        .max_by(|a, b| a.distance.total_cmp(&b.distance).then(a.seed.cmp(&b.seed)))
                    {
                        if (distance, seed) < (far.distance, far.seed) {
                            *far = path;
                        }
                    }
                }
            }
        }
        let count = self.flights.len();
        if count == 0 && !self.visible {
            return Ok(());
        }
        self.visible = count > 0;
        for (slice, path) in self
            .bytes
            .as_chunks_mut::<BYTES>()
            .0
            .iter_mut()
            .zip(&self.flights)
        {
            let record = [
                path.from.x as f32,
                path.from.y as f32,
                path.from.z as f32,
                path.progress,
                path.to.x as f32,
                path.to.y as f32,
                path.to.z as f32,
                path.heat,
                path.wind[0],
                path.wind[1],
                grid::unit(path.seed) * 211.,
                path.distance as f32,
            ];
            for (out, value) in slice.as_chunks_mut::<4>().0.iter_mut().zip(record) {
                out.copy_from_slice(&value.to_le_bytes());
            }
        }
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes[..count * BYTES])
                .map_err(|e| e.to_string())?;
        }
        let item = gpu
            .scene_mut()
            .get_mut(self.batch)
            .map_err(|e| e.to_string())?;
        item.visible = self.visible;
        item.instance_count = Some(count as u32 * FRAGMENTS);
        Ok(())
    }
}
