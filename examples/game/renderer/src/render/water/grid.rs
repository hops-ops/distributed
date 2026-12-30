//! The classic combat grid shares its light water shader with Babylon.
//! Keep this view independent of the habitat sky, FFT and shoreline atlas.
use super::*;
use std::collections::VecDeque;

const CONTACTS: usize = 12;
const STORAGE: usize = 16 * (2 + 2 * CONTACTS);

pub(in crate::render) struct Grid {
    pub texture: Arc<Texture>,
    pub surface: Arc<Material>,
    pub weather: u8,
    parameters: GpuBuffer,
    pools: pools::PoolAtlas,
    walker: Walker,
    wakes: VecDeque<Impact>,
    elapsed: f32,
    reduced_motion: bool,
    time: f32,
    wind: f32,
    rain: f32,
}

impl Grid {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let pools = pools::PoolAtlas::new(gpu)?;
        let parameters = GpuBuffer::zeroed(gpu.renderer(), STORAGE as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        // The shader receives the original (pre-deformation) position
        // here. Interpolate depth exactly as the former color attribute.
        let shader = ShaderProgram::with_projection(
            gpu.renderer(),
            &format!(
                "{}\n{}",
                pools::SHADER.replace("@binding(5)", "@binding(1)"),
                include_str!("grid.wgsl")
            ),
            &[&parameters, &pools.buffer],
            &[],
            "fn project_vertex(s:VertexOut,p:vec3<f32>)->VertexOut {
                var vertex=s;
                vertex.color.r=p.y+s.position.y-u.custom[0].x;
                vertex.color.g=max(0.,pool_height(s.uv,grid_conditions[25].x,u.custom[0].x).y-1.);
                return vertex;
            }",
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        material.properties.vertex_program = Some(Arc::new(shader));
        material.properties.transparent = true;
        material.properties.force_single_pass = true;
        material.properties.depth_write = false;
        material.properties.side = Side::Double;
        material.properties.vertex_uniforms[0][0] = game_sim::mobpit::drainage::BASIN.level();
        material.properties.fog = true;
        Ok(Self {
            texture: Arc::new(grid_texture()?),
            surface: Arc::new(Material::Basic(material)),
            parameters,
            pools,
            walker: Walker::default(),
            wakes: VecDeque::with_capacity(CONTACTS),
            elapsed: 0.,
            reduced_motion: false,
            weather: 0,
            time: 0.,
            wind: 0.2,
            rain: 0.,
        })
    }

    pub fn clear(&mut self) {
        self.walker = Walker::default();
        self.wakes.clear();
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.clear();
        }
    }

    pub fn player(&mut self, room: &RoomChunk, actor: &Drawn) {
        if self.reduced_motion || actor.dead {
            self.walker = Walker::default();
            return;
        }
        let ground = sample_height(&room.terrain, actor.x, actor.y);
        let sample = WalkerSample {
            position: hydrology::phase(&room.context, actor.x, actor.y).map(|v| v * ROOM_SIZE),
            depth: room.dry.level_at_feet(
                [actor.x, actor.y],
                actor.z,
                game_sim::mobpit::drainage::BASIN.level(),
            ) - ground,
            lift: (actor.z - ground).max(0.),
            radius: 0.34,
            time: self.elapsed,
            priority: Priority::Local,
        };
        if let Some(impact) = self.walker.observe(sample, PHASE_PERIOD) {
            if self.wakes.len() == CONTACTS {
                self.wakes.pop_front();
            }
            self.wakes.push_back(impact);
        }
    }

    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        dt_ms: f64,
        sky: Sky,
        rooms: &HashMap<(i32, i32), RoomChunk>,
    ) -> Result<(), String> {
        let dt = (dt_ms * 0.001).clamp(0., 0.1) as f32;
        let k = 1. - (-dt * 1.8).exp();
        let rain = match self.weather {
            0 => 1.,
            1 => 0.63,
            2 => 0.07,
            _ => 0.,
        };
        self.rain += (rain - self.rain) * k;
        self.wind += (0.22 + 0.65 * self.rain - self.wind) * k;
        self.time = (self.time + dt * (0.65 + 0.5 * self.wind)) % (40. * std::f32::consts::PI);
        self.elapsed += dt;
        self.wakes.retain(|impact| self.elapsed - impact.born < 3.2);
        // The first blank contact terminates the shader's wake loop.
        let mut bytes = [0; STORAGE];
        for (i, impact) in self.wakes.iter().enumerate() {
            let [x, y] = impact.position;
            let [vx, vy] = impact.velocity;
            encode(
                &mut bytes,
                1 + i * 2,
                [x, y, self.elapsed - impact.born, impact.strength],
            );
            encode(&mut bytes, 2 + i * 2, [vx, vy, 0., 0.]);
        }
        encode(
            &mut bytes,
            0,
            [self.time, self.wind, self.rain, sky.light as f32],
        );
        self.pools.sync(gpu, rooms, self.elapsed)?;
        encode(&mut bytes, 1 + 2 * CONTACTS, [self.elapsed, 0., 0., 0.]);
        self.parameters
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())
    }
}
