use super::*;
use crate::architecture::city::fixtures;
use crate::traffic::hinges::{Hinges, Visitor, COTTAGE};
use distributed_game_three::Vec3;
use game_sim::mobpit::street::FITTINGS;

pub(in crate::render) struct Props {
    node: Object3D,
    motion: Hinges,
    ranges: fixtures::Ranges,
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
        let (m, uv, ranges) = fixtures::batch(&motion.buildings, motion.cottage);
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
            ranges,
            pose: [[f32::NAN; 4]; 6],
            cue: None,
            serial: game_sim::grid::mix(room.context.seed, 619, room.context.x, room.context.y),
        })
    }

    // Door leaves and fittings share a static block draw. Only the changed
    // channels need velocity. Their previous bounds cover the frame where a
    // stationary part starts moving or disappears before it can be drawn.
    fn track_changes(&self, gpu: &mut GpuApp, ctx: &PitRoomContext, pose: &crate::pose::Uniforms) {
        if !self.pose[0][0].is_finite() || gpu.temporal_stats().mode == TemporalMode::Off {
            return;
        }
        let side = f64::from(ROOM_SIZE);
        for (i, range) in self.ranges.iter().enumerate() {
            let old = self.pose[i / 4][i % 4];
            let new = pose[i / 4][i % 4];
            if range.is_empty() || old == new {
                continue;
            }
            let ([east, north, base], radius, height) =
                if let Some(&(_, x, y, _, h)) = FITTINGS.get(i) {
                    // Include crossarms on standing poles and the full length
                    // of an already fallen post restored by a later snapshot.
                    ([x, y, 0.], 1.1 + if old == 0. { 0. } else { h }, h)
                } else {
                    let slot = i - FITTINGS.len();
                    let Some(at) = self.motion.centres[slot] else {
                        continue;
                    };
                    // A city entry has two half-width leaves. A cottage has
                    // one full-width leaf swinging around a single jamb.
                    let (reach, height) = self
                        .motion
                        .cottage
                        .filter(|_| slot == COTTAGE)
                        .map_or((city::DOOR, 2.456), |door| (3. * door.half, door.height));
                    (at, reach + 0.2, height)
                };
            let center = Vec3::new(
                f64::from(ctx.x) * side + f64::from(east),
                f64::from(base + height * 0.5),
                -f64::from(ctx.y) * side - f64::from(north),
            );
            let half = Vec3::new(radius.into(), f64::from(height * 0.5 + 0.25), radius.into());
            if i >= FITTINGS.len() && (old > 5. || new > 5.) {
                // A destroyed or rebuilt door has no matching silhouette.
                gpu.invalidate_temporal_region(center, half);
            } else {
                gpu.track_motion_part(self.node, range.clone(), center, half);
            }
        }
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
            props.track_changes(gpu, ctx, &pose);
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
