use super::*;
use crate::traffic::hinges::{Hinges, Visitor};

pub(in crate::render) struct Props {
    node: Object3D,
    motion: Hinges,
    pose: crate::pose::Uniforms,
    cue: Option<DoorSound>,
    serial: u32,
}

#[derive(Clone, Copy)]
pub(super) struct DoorSound {
    pub id: u32,
    pub at: [f32; 3],
    pub opening: bool,
    life: f32,
}

impl Props {
    fn install(
        gpu: &mut GpuApp,
        room: &RoomChunk,
        material: &Arc<Material>,
    ) -> Result<Self, String> {
        let ctx = &room.context;
        let cottage = room.ruin.as_ref().filter(|_| {
            game_sim::mobpit::ruin::building(ctx.seed, (ctx.x, ctx.y))
                .is_some_and(|s| s.what == distributed_game_world::masonry::Building::Cottage)
        });
        let motion = Hinges::new(ctx, &room.city.damage).with_cottage(cottage.map(|r| &r.plan));
        let (m, uv) = crate::architecture::city::fixtures::batch(&motion.buildings, motion.cottage);
        let mut mesh = mesh_from(m.positions, uv, m.indices)?;
        set_colors(&mut mesh, m.colors)?;
        let node = gpu
            .spawn_with_material(
                room.root,
                Arc::new(mesh),
                Arc::clone(material),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let n = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        n.cast_shadow = true;
        n.receive_shadow = true;
        Ok(Self {
            node,
            motion,
            pose: [[f32::NAN; 4]; 6],
            cue: None,
            serial: game_sim::grid::mix(room.context.seed, 619, room.context.x, room.context.y),
        })
    }

    pub(super) fn animate(
        gpu: &mut GpuApp,
        room: &mut RoomChunk,
        material: &Arc<Material>,
        drawn: &[Drawn],
        dt: f32,
        reduced: bool,
    ) -> Result<(usize, usize, Option<DoorSound>), String> {
        if room.props.is_none() {
            room.props = Some(Self::install(gpu, room, material)?);
        }
        let props = room.props.as_mut().unwrap();
        if let Some(cottage) = props.motion.cottage {
            props.motion.header_stands = room
                .ruin
                .as_ref()
                .is_some_and(|r| r.has_seat(cottage.lintel));
        }
        let ctx = &room.context;
        let visitors = drawn
            .iter()
            .filter(|e| !e.dead && (e.kind == ActorKind::Player || e.kind == ActorKind::Mob))
            .map(|e| Visitor {
                at: [
                    (e.rx - ctx.x) as f32 * 40. + e.x,
                    (e.ry - ctx.y) as f32 * 40. + e.y,
                ],
                velocity: [e.vx, e.vy],
                height: e.z,
                nose: Drive(e.drive).kind().map_or(0., |kind| kind.chassis().half),
            })
            .collect::<Vec<_>>();
        let pose = props
            .motion
            .advance(&room.city.damage, &visitors, dt, reduced);
        if let Some(cue) = &mut props.cue {
            cue.life -= dt;
            if cue.life <= 0. {
                props.cue = None;
            }
        }
        if props.pose != pose {
            for (slot, centre) in props.motion.centres.iter().enumerate() {
                let Some(&at) = centre.as_ref() else {
                    continue;
                };
                let was = props.pose[2 + slot / 4][slot % 4].abs();
                let now = pose[2 + slot / 4][slot % 4].abs();
                let opening = was <= 0.12 && now > 0.12;
                let closed = was >= 0.04 && now < 0.04;
                if was < 2. && now < 2. && (opening || closed) {
                    props.serial = props.serial.wrapping_add(1);
                    props.cue = Some(DoorSound {
                        id: game_sim::grid::hash32(props.serial),
                        at,
                        opening,
                        life: 0.24,
                    });
                }
            }
            let n = gpu
                .scene_mut()
                .get_mut(props.node)
                .map_err(|e| e.to_string())?;
            if let NodeKind::Mesh(m) = &mut n.kind {
                apply_pose(m, &pose);
            }
            props.pose = pose;
        }
        let broken = pose[..2].iter().flatten().filter(|&&x| x > 0.).count();
        let open = pose[2..]
            .iter()
            .flatten()
            .filter(|&&x| x.abs() > 0.15 && x < 2.)
            .count();
        Ok((broken, open, props.cue))
    }
}
