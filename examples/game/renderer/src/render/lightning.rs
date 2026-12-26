//! A world-anchored bidirectional stepped leader and return stroke. A single
//! instanced ribbon batch is reused between rare discharges; all geometry is
//! the shared Rust channel, and optical timing is the shared Strike timeline.
use super::*;
use distributed_game_world::weather::channel::MAX_CHANNEL_SEGMENTS;
mod model;
use model::{Channel, RECORD_BYTES};

const SEED: u32 = 0x9df5c12b;
const FRAME_BYTES: usize = 48;

pub(super) struct Lightning {
    channel: Option<Channel>,
    node: Object3D,
    lamp: Object3D,
    segments: GpuBuffer,
    frame: GpuBuffer,
    bytes: Vec<u8>,
    pub ground_from_listener: Vector3,
}

impl Lightning {
    pub async fn prepare(
        gpu: &GpuApp,
        climate: &GpuBuffer,
        clouds: &GpuBuffer,
    ) -> Result<Attach<Self>, String> {
        let segments = GpuBuffer::zeroed(
            gpu.renderer(),
            (MAX_CHANNEL_SEGMENTS * RECORD_BYTES) as u64,
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        let frame = GpuBuffer::zeroed(gpu.renderer(), FRAME_BYTES as u64, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let source = format!(
            "{}\n{}\n{}",
            include_str!("climate.wgsl"),
            clouds::PANORAMA,
            include_str!("lightning/channel.wgsl")
        );
        let shader = ShaderProgram::new(
            gpu.renderer(),
            &source,
            &[climate, &frame, clouds, &segments],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        let p = &mut mat.properties;
        p.transparent = true;
        p.depth_write = false;
        p.force_single_pass = true;
        p.side = Side::Double;
        // Physical atmospheric extinction is applied in the custom material.
        p.fog = false;
        p.vertex_program = Some(Arc::new(shader));
        let mut mesh = environment::cards([[0., 0., 0.]])?;
        mesh.instance_count = Some(MAX_CHANNEL_SEGMENTS as u32);
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::new(mesh),
                    Arc::new(Material::Basic(mat)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.frustum_culled = false;
            item.visible = false;
            item.instance_count = Some(0);
            item.render_order = 7;
            // The distant channel illuminates facades from its actual bearing.
            // Keep a zero-energy light between strokes to keep pipelines stable.
            let lamp = gpu.scene_mut().insert(NodeKind::Light(Light::Directional {
                color: palette(0xb8d5ff),
                intensity: 0.,
                target: Vector3::ZERO,
            }));
            Ok(Self {
                channel: None,
                node,
                lamp,
                segments,
                frame,
                bytes: Vec::with_capacity(MAX_CHANNEL_SEGMENTS * RECORD_BYTES),
                ground_from_listener: Vector3::ZERO,
            })
        }))
    }

    /// Returns the actual bearing from the current eye to the anchored cloud.
    /// The cloud panorama and aquatic reflections use this same direction.
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        cycle: &atmosphere::SkyCycle,
        origin: Vector3,
        listener: Vector3,
        eye: Vector3,
        storm: Option<&environment::StormFrame>,
    ) -> Result<Vector3, String> {
        let stroke = cycle.weather.stroke;
        if !cycle.weather.flashes || stroke.source.id == 0 {
            if self.channel.take().is_some() {
                self.ground_from_listener = Vector3::ZERO;
                self.hide(gpu)?;
            }
            return Ok(Vector3::ZERO);
        }
        let ground = storm.map(|storm| storm.strike_ground_y);
        if self
            .channel
            .as_ref()
            .is_none_or(|c| !c.matches(stroke.source, ground))
        {
            let channel = if let Some(storm) = storm {
                Channel::directed(stroke.source, storm.strike_ground_y, SEED)
            } else {
                Channel::new(stroke.source, listener + origin, SEED)
            }
            .map_err(|e| e.to_string())?;
            channel.write(&mut self.bytes);
            self.segments
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
            self.channel = Some(channel);
        }
        let channel = self.channel.as_ref().unwrap();
        self.ground_from_listener = channel.ground_from(origin + listener);
        let direction = channel.direction(origin + eye);
        let light_direction = channel.direction(origin + listener);
        let lamp = gpu
            .scene_mut()
            .get_mut(self.lamp)
            .map_err(|e| e.to_string())?;
        lamp.position = listener + light_direction * 140.;
        if let NodeKind::Light(Light::Directional {
            intensity, target, ..
        }) = &mut lamp.kind
        {
            *target = listener;
            *intensity = stroke.return_stroke * 0.88 + stroke.afterglow * 0.23;
        }
        let active = stroke.bolt > 0.001;
        let mesh = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        mesh.visible = active;
        mesh.instance_count = Some(if active {
            channel.segments.len() as u32
        } else {
            0
        });
        if active {
            let offset = channel.offset(origin);
            let values = [
                offset.x,
                offset.y,
                offset.z,
                stroke.leader,
                stroke.bolt,
                stroke.return_stroke,
                stroke.afterglow,
                stroke.impact,
                channel.segments.len() as f64,
                storm.map_or(cycle.weather.elapsed, |s| s.elapsed) - stroke.source.time,
                channel.source.cloud.y,
                if channel.directed {
                    -channel.source.strength
                } else {
                    channel.source.strength
                },
            ];
            let mut bytes = [0u8; FRAME_BYTES];
            for (value, dst) in values.iter().zip(bytes.as_chunks_mut::<4>().0) {
                dst.copy_from_slice(&(*value as f32).to_le_bytes());
            }
            self.frame
                .write(gpu.renderer(), 0, &bytes)
                .map_err(|e| e.to_string())?;
        }
        Ok(direction)
    }

    fn hide(&self, gpu: &mut GpuApp) -> Result<(), String> {
        let mesh = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        mesh.visible = false;
        mesh.instance_count = Some(0);
        if let NodeKind::Light(Light::Directional { intensity, .. }) = &mut gpu
            .scene_mut()
            .get_mut(self.lamp)
            .map_err(|e| e.to_string())?
            .kind
        {
            *intensity = 0.;
        }
        Ok(())
    }
}
