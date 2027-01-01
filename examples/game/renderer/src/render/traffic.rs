//! The city's wheel meshes and street population. Mobility remains in
//! game_sim. The renderer only owns articulation and the view.
use super::*;
mod acoustics;
pub(super) mod props;
mod seats;
pub(super) mod trails;
use crate::audio_layout as sound;
use crate::sidewalk::{self, Nearby};
use crate::traffic::{
    boarding::ease,
    ground,
    headlights::Headlight,
    neighbours::Traffic,
    presentation::{street_clearance, Sample, Suspension},
    tyres, Ride, Style,
};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};
use game_sim::mobpit::{
    street::{incident, Drive, Kind, Vehicle},
    PitState,
};

pub(super) async fn material(
    gpu: &GpuApp,
    field: local_lights::Bindings<'_>,
) -> Result<Arc<Material>, String> {
    let shader = concat!(
        include_str!("climate.wgsl"),
        "\n",
        include_str!("sight.wgsl"),
        "\n",
        include_str!("sunlight.wgsl"),
        "\n",
        include_str!("ruin/cut.wgsl"),
        "\n",
        include_str!("ruin/rooms.wgsl"),
        "\n",
        include_str!("traffic.wgsl"),
        "\n",
        include_str!("traffic-paint.wgsl")
    );
    let program = ShaderProgram::with_surface(
        gpu.renderer(),
        shader,
        &graphics::guide_surface(&local_lights::surface(
            1,
            include_str!("traffic-surface.wgsl"),
        )),
        &graphics::guide_output(AIR),
        &field,
        &[],
    )
    .await
    .map_err(|e| e.to_string())?;
    let depth = concat!(
        include_str!("traffic.wgsl"),
        "\nfn shade(s:VertexOut,c:vec4<f32>)->vec4<f32>{return c;}"
    );
    let shadow = ShadowProgram::new(gpu.renderer(), depth)
        .await
        .map_err(|e| e.to_string())?;
    let mut m = MeshStandardMaterial::default();
    m.properties.fog = false;
    m.properties.vertex_colors = true;
    m.properties.flat_shading = true;
    m.properties.side = Side::Double;
    m.properties.vertex_program = Some(Arc::new(program));
    m.properties.shadow_program = Some(Arc::new(shadow));
    Ok(Arc::new(Material::Standard(m)))
}

// Keep the same shader, bends and damage on both sides of the door seal.
// Transparent double-sided glass only needs one pass and casts no shadow.
pub(super) fn glazing(paint: &Arc<Material>) -> Arc<Material> {
    let mut glass = paint.as_ref().clone();
    let props = glass.properties_mut();
    props.transparent = true;
    props.depth_write = false;
    props.force_single_pass = true;
    Arc::new(glass)
}

struct Shape {
    body: Arc<BufferGeometry>,
    windows: Option<Arc<BufferGeometry>>,
}

impl Shape {
    fn upload(style: Style) -> Result<Self, String> {
        let geometry = |layer: crate::traffic::Layer| -> Result<_, String> {
            let normals = BufferAttribute::new(layer.normals(), 3, false);
            let mut mesh = attribute_mesh(layer.positions, layer.uv, layer.indices)?;
            mesh.set_attribute(
                "normal",
                Attribute::F32(normals.map_err(|e| e.to_string())?),
            );
            set_colors(&mut mesh, layer.colors)?;
            Ok(Arc::new(mesh))
        };
        let parts = style.build();
        Ok(Self {
            body: geometry(parts.body)?,
            windows: parts.windows.map(geometry).transpose()?,
        })
    }
}

struct Model {
    node: Object3D,
    windows: Option<Object3D>,
    style: Style,
    pose: Ride,
    present: bool,
}

#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Local,
    Driver(String),
    Bay(i32, i32, usize),
    Taxi(i32, i32),
}

struct Frame {
    key: Key,
    cabin: seats::Cabin,
    tilt: Quaternion,
    travel: [f32; 4],
    throttle: f32,
    hand: bool,
    dents: u32,
    loose: bool,
    depth: f32,
    marks: bool,
    surface: tyres::Surface,
    drive: Drive,
    at: Vector3,
    driver: bool,
    mine: bool,
    vx: f32,
    vy: f32,
}

#[derive(Default)]
pub(super) struct Street {
    root: Option<Object3D>,
    shapes: HashMap<Style, Shape>,
    models: HashMap<Key, Model>,
    suspension: HashMap<Key, Suspension>,
    pub telemetry: [f64; 32],
    pub targets: Vec<f32>,
    pub seconds: f64,
    seats: seats::Seating,
    pub widen: f64,
    bank: Option<Quaternion>,
    rubber: tyres::Marks,
    acoustic: acoustics::Acoustics,
    fountain: Option<Vector3>,
    /// Vehicle poses survive repeated draws and adjacent room handoffs.
    pub headlights: Vec<Headlight>,
    pub(super) people: Vec<u64>,
    beams: Vec<Lamp>,
    pub current: Drive,
    pub name: Option<&'static str>,
    pub stats: [u32; 6],
    pub manual: f64,
    saved: Option<(f64, f64)>,
}

impl Street {
    pub(super) fn beams(
        &mut self,
        rooms: &HashMap<(i32, i32), RoomChunk>,
        focus: Option<(u32, i32, i32)>,
    ) -> &[Lamp] {
        self.beams.clear();
        let Some((_, rx, ry)) = focus else { return &[] };
        let blocks = rooms.iter().map(|(&key, room)| {
            (
                key,
                room.layout.city.as_slice(),
                graphics::Graphics::visible_damage(room),
            )
        });
        self.beams.extend(
            self.headlights
                .iter()
                .map(|lamp| lamp.cast((rx, ry), blocks.clone())),
        );
        &self.beams
    }

    // The normal weather clock observes only whole seconds. Use the room
    // connection's subsecond clock for an approaching person or a vehicle.
    pub(super) fn time(&self, fallback: f64) -> f64 {
        if self.seconds.is_finite() && self.seconds > 0. {
            self.seconds
        } else {
            fallback
        }
    }

    pub(super) fn audio(&self, right: Vector3, packet: &mut [f32]) {
        self.acoustic.write(right, packet);
    }

    fn upload(
        &mut self,
        gpu: &mut GpuApp,
        paint: &Arc<Material>,
        f: &Frame,
        range: f64,
        dt: f32,
        first: bool,
    ) -> Result<(), String> {
        let id = &f.key;
        let detail = f.cabin.mask != 0
            || range
                < if self.models.get(id).is_some_and(|m| m.style.detail) {
                    22.
                } else {
                    18.
                };
        let style = Style::new(f.drive, detail, f.cabin.mask != 0);
        if self.models.get(id).is_none_or(|m| m.style != style) {
            if let std::collections::hash_map::Entry::Vacant(entry) = self.shapes.entry(style) {
                entry.insert(Shape::upload(style)?);
            }
            let shape = &self.shapes[&style];
            let root = *self.root.get_or_insert_with(|| {
                let root = gpu.insert_group();
                gpu.track_motion(root);
                root
            });
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::clone(&shape.body),
                    Arc::clone(paint),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            // Parenting the glazing to its body keeps the transforms and
            // lifetime together through room changes and detail switches.
            let windows = shape
                .windows
                .as_ref()
                .map(|geometry| {
                    gpu.spawn_with_material(
                        node,
                        Arc::clone(geometry),
                        glazing(paint),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())
                })
                .transpose()?;
            let old = self.models.insert(
                id.clone(),
                Model {
                    node,
                    windows,
                    style,
                    pose: Ride::default(),
                    present: true,
                },
            );
            if let Some(old) = old {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
        }
        let model = self.models.get_mut(id).unwrap();
        model.present = true;
        if f.driver {
            model.pose.advance(
                f.drive,
                f.vx,
                f.vy,
                dt,
                crate::traffic::Road {
                    hand: f.hand,
                    throttle: f.throttle,
                    loose: f.loose,
                },
            );
        } else {
            model.pose = Ride::default();
        }
        let n = gpu
            .scene_mut()
            .get_mut(model.node)
            .map_err(|e| e.to_string())?;
        n.position = f.at;
        n.quaternion = Quaternion::from_rotation_y(f64::from(f.drive.yaw())) * f.tilt;
        n.cast_shadow = detail;
        n.receive_shadow = true;
        n.matrix_world_needs_update = true;
        if let NodeKind::Mesh(m) = &mut n.kind {
            apply_pose(
                m,
                &model
                    .pose
                    .uniform(f.drive, f.cabin.mask != 0, f.mine && first),
            );
            let panels = game_sim::mobpit::street::Panels(f.dents);
            let uniforms = &mut Arc::make_mut(&mut m.materials[0])
                .properties_mut()
                .vertex_uniforms;
            for i in 0..8 {
                uniforms[6 + i / 4][i % 4] = f32::from(panels.grade(i)) / 15.;
            }
            let shape = f.drive.kind().unwrap().chassis();
            uniforms[8] = [
                shape.half,
                shape.width,
                shape.height,
                f32::from(f.dents != 0),
            ];
            uniforms[10] = f.cabin.angles;
            uniforms[12] = f.travel;
            uniforms[13] = panels.tyres().map(|flat| flat * 0.067);
            uniforms[14][..2].copy_from_slice(&crate::traffic::lamps(panels));
            uniforms[11] = [
                f32::from(f.cabin.mask),
                f32::from(f.driver),
                f32::from(model.windows.is_some()),
                0.,
            ];
            uniforms[9] = [
                model.pose.burnout,
                f32::from(f.loose),
                f32::from(f.hand),
                model.pose.speed,
            ];
            if let Some(id) = model.windows {
                let pose = *uniforms;
                let pane = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
                pane.receive_shadow = true;
                pane.visible = !(f.mine && first);
                if let NodeKind::Mesh(window) = &mut pane.kind {
                    Arc::make_mut(&mut window.materials[0])
                        .properties_mut()
                        .vertex_uniforms = pose;
                }
            }
        }
        Ok(())
    }

    pub fn lift(&self) -> f64 {
        let up = match self.current.kind() {
            Some(Kind::Truck) => 0.95,
            Some(_) => 0.27,
            _ => 0.,
        };
        self.seats.local.map_or(up, |p| up * ease(0., 0.69, p.t))
    }

    pub fn eye(&self) -> Vector3 {
        let (nose, height, offset) = match self.current.kind() {
            Some(kind @ (Kind::Truck | Kind::Car)) => {
                let Some(p) = self.seats.local else {
                    return Vector3::ZERO;
                };
                let [a, b, c] = p.chair(kind);
                let k = crate::traffic::boarding::ease(0.24, 0.82, p.t);
                (
                    p.along * (1. - k) + (a + 0.027) * k,
                    1.55 + (b + 0.67 - 1.55) * k - 0.27 * (p.t * std::f64::consts::PI).sin(),
                    p.right * (1. - k) + c * k,
                )
            }
            Some(Kind::Bicycle) => (0.061, 1.507, 0.),
            Some(Kind::Moped | Kind::Motorcycle) => (0.052, 1.439, 0.),
            Some(_) => (0., 1.55, 0.),
            None => return Vector3::ZERO,
        };
        Quaternion::from_rotation_y(self.current.yaw().into())
            * (self.bank.unwrap_or(Quaternion::IDENTITY) * Vector3::new(nose, height, offset)
                - Vector3::Y * EYE)
    }
}

impl Inner {
    fn street_attention(
        &self,
        crowd: &mut [(f64, Drawn)],
        local: Option<&Drawn>,
        (rx, ry): (i32, i32),
    ) {
        let nearby = |e: &Drawn, key| Nearby {
            key,
            at: [
                f64::from(e.rx - rx) * 40. + f64::from(e.x),
                f64::from(e.ry - ry) * 40. + f64::from(e.y),
            ],
            height: f64::from(e.z),
            face: f64::from(e.face),
            speed: f64::from(e.vx.hypot(e.vy)),
        };
        let visitor = local
            .filter(|e| {
                !e.dead
                    && !e.airborne
                    && e.drive == 0
                    && e.travel & game_sim::mobpit::living::MODE == 0
                    && e.dash == 0
                    && e.swing == 0
                    && e.shot == 0
                    && e.defense == 0
                    && e.pulling == 0
                    && e.tumble == 0.
                    && crate::firearms::carry::Carry::read(e.arms, e.ammo).is_none()
                    && self.rooms.get(&(e.rx, e.ry)).is_some_and(|room| {
                        room.shelter(Vector3::new(
                            e.x.into(),
                            f64::from(e.z) + 1.2,
                            -f64::from(e.y),
                        ))
                        .is_none()
                    })
            })
            .map(|e| nearby(e, u32::MAX));
        // Limit social attention to the same twelve retained walkers
        // and the playable visitor. A stack array avoids allocating a
        // second population or comparing the distant streamed rooms.
        let mut neighbours = [None; sidewalk::LIMIT];
        for (row, (_, entity)) in neighbours.iter_mut().zip(crowd.iter()) {
            *row = entity.sidewalk.map(|cue| nearby(entity, cue.key));
        }
        for ((_, entity), person) in crowd.iter_mut().zip(neighbours) {
            if let (Some(cue), Some(person)) = (&mut entity.sidewalk, person) {
                cue.attention = sidewalk::attention(person, &neighbours, visitor);
            }
        }
    }

    pub(super) fn street_frame(
        &mut self,
        drawn: &mut Vec<Drawn>,
        elapsed_ms: f64,
    ) -> Result<(), String> {
        self.street.targets.clear();
        let street_time = self.street.time(self.clock.seconds);
        // Take the authoritative exceptions out of the replication list.
        // Rejoin them to their original appearance, route and render key.
        let mut diverted: Vec<_> = drawn.extract_if(.., |e| e.walker != 0).collect();
        let Some((seed, rx, ry)) = self.focus else {
            return Ok(());
        };
        let dt = (elapsed_ms * 0.001).clamp(0., 0.25);
        self.street.telemetry = [0.; 32];
        self.street.acoustic = Default::default();
        self.street.fountain = None;
        self.street.headlights.clear();
        let doors = |r: &RoomChunk| {
            !r.layout.city.is_empty() || r.ruin.as_ref().is_some_and(|r| !r.plan.halls.is_empty())
        };
        let active = drawn.iter().any(|e| e.drive != 0)
            || self.rooms.iter().any(|(&(x, y), room)| {
                (x - rx).abs().max((y - ry).abs()) <= 1
                    && (doors(room)
                        || !room.parking.0.is_empty()
                        || !room.incidents.is_empty()
                        || !room.cuts.ruts.is_empty())
            });
        if !active
            && self.street.current.id() == 0
            && self.street.models.is_empty()
            && self.street.rubber.is_empty()
            && !self
                .environment
                .as_ref()
                .is_some_and(|env| env.trails.active())
        {
            // An excavated room can have two walkable levels even when
            // there are no streets, parked cars or tyre marks nearby.
            if let Some(env) = &mut self.environment {
                env.contacts = contacts(
                    &mut [],
                    drawn,
                    rx,
                    ry,
                    self.follow,
                    &self.rooms,
                    &mut self.street.people,
                );
            }
            self.street.name = None;
            self.street.stats = [0; 6];
            self.street.widen = 0.;
            return Ok(());
        }
        for model in self.street.models.values_mut() {
            model.present = false;
        }
        let material = self
            .environment
            .as_ref()
            .map_or(&self.rock, |env| &env.traffic)
            .clone();
        let mut frames = Vec::new();
        let local = drawn
            .iter()
            .position(|e| e.mine && e.kind == ActorKind::Player && !e.dead);
        let mut raw = 0;
        let mut occupied = HashSet::new();
        for cabin in self.street.seats.group(drawn, dt) {
            let e = &mut drawn[cabin.lead()];
            let mine = cabin.mine;
            let driver = cabin.driver() && e.kind == ActorKind::Player;
            let d = Drive(e.drive);
            if d.kind().is_none() {
                continue;
            }
            let key = if mine {
                Key::Local
            } else {
                Key::Driver(e.k.clone())
            };
            if !occupied.insert(key.clone()) {
                continue;
            }
            let [x, y] = [e.rx, e.ry].map(|v| f64::from(v) * 40.);
            let sample = self
                .street
                .suspension
                .entry(key.clone())
                .or_default()
                .update(
                    Sample {
                        point: [x + f64::from(e.x), y + f64::from(e.y), f64::from(e.z)],
                        velocity: [e.vx, e.vy, e.vz].map(f64::from),
                        heading: f64::from(d.yaw()),
                    },
                    dt,
                    e.stretched,
                );
            e.x = (sample.point[0] - x) as f32;
            e.y = (sample.point[1] - y) as f32;
            e.z = sample.point[2] as f32;
            [e.vx, e.vy] = [sample.velocity[0] as f32, sample.velocity[1] as f32];
            let drive =
                Drive(Drive::new(d.id(), sample.heading as f32, d.steer()).0 | (d.0 & 0xe000_0000));
            let at = Vector3::new(
                (e.rx - rx) as f64 * 40. + f64::from(e.x),
                f64::from(e.z) + 0.018,
                -((e.ry - ry) as f64 * 40. + f64::from(e.y)),
            );
            if mine {
                raw = d.0;
                // Lock the target to the same inter-tick estimate as the
                // car. Smoothing a second time here makes a zooming camera
                // alternately chase and overtake the bumper.
                self.follow = at + Vector3::Y * 1.182;
                // Match the foot camera at both ends. First person already
                // follows the head relative to the centre in Street::eye.
                if !self.first_person {
                    if let Some(p) = self.street.seats.local.filter(|p| p.t < 1.) {
                        let weight = 1. - ease(0., 0.59, p.t);
                        self.follow += Quaternion::from_rotation_y(sample.heading)
                            * Vector3::new(p.along, 0., p.right)
                            * weight;
                    }
                }
                self.street.telemetry[..3].copy_from_slice(&sample.point);
                self.street.telemetry[3] = sample.heading;
                self.street.telemetry[8] = f64::from(e.dents);
            }
            let water = game_sim::mobpit::living::WaterContact::decode(e.ambient);
            let room = self.rooms.get(&(e.rx, e.ry));
            let level = room.map_or(water.level, |r| r.dry.level([e.x, e.y], water.level));
            let wet = e.z < level - 0.012 && !water.solid;
            let ice = water.solid && e.z < level + 0.03;
            let marks = !e.airborne && !ice && !wet;
            let loose = marks
                && room.is_some_and(|r| {
                    !tracks::paved_at(r, [e.x, e.y])
                        && r.terrain
                            .surface(e.x, e.y)
                            .is_some_and(|(h, _)| (e.z - h).abs() < 0.32)
                });
            let depth = if wet { (level - e.z).min(1.) } else { 0. };
            if mine {
                self.street.telemetry[14] = f64::from(depth);
                self.street.telemetry[15] = f64::from(loose);
            }
            frames.push(Frame {
                key,
                cabin,
                tilt: Quaternion::IDENTITY,
                travel: [0.; 4],
                throttle: e.throttle,
                hand: e.hand,
                dents: e.dents,
                loose,
                depth,
                marks,
                surface: self
                    .environment
                    .as_ref()
                    .map(|env| tyres::Surface::new(env.surface_air(at)))
                    .unwrap_or_default(),
                drive,
                at,
                driver,
                mine,
                vx: e.vx,
                vy: e.vy,
            });
        }
        let player_drivers = frames.iter().filter(|f| f.driver).count() as u32;
        let me = frames.iter().find(|f| f.mine);
        let drive = me.map_or(Drive(0), |f| f.drive);
        let speed = me.map_or(0., |f| f.vx.hypot(f.vy)) as f64;
        self.street.name = drive.kind().map(Kind::name);
        self.street.bank = None;
        if self.street.name.is_none() {
            if let Some(e) = local.map(|i| &drawn[i]) {
                self.street.name = self
                    .rooms
                    .get(&(e.rx, e.ry))
                    .and_then(|room| {
                        room.parking.nearby(PitState {
                            x: e.x,
                            y: e.y,
                            z: e.z,
                            air: u8::from(e.airborne),
                            travel: e.travel,
                            ..Default::default()
                        })
                    })
                    .map(|v| {
                        if v.taxi.is_some() {
                            "Taxi"
                        } else {
                            v.drive.kind().unwrap().name()
                        }
                    });
            }
        }
        let mut crowd = Vec::new();
        if active {
            let mut traffic = Vec::new();
            let driving = frames.len();
            for (&(x, y), room) in &mut self.rooms {
                if (x - rx).abs().max((y - ry).abs()) > 1 {
                    continue;
                }
                let base = Vector3::new((x - rx) as f64 * 40., 0.018, -((y - ry) as f64 * 40.));
                if doors(room) && self.environment.is_some() {
                    let (fallen, open, cue) = props::Props::animate(
                        &mut self.gpu,
                        room,
                        &material,
                        drawn,
                        dt as f32,
                        self.clock.reduced,
                    )?;
                    self.street.telemetry[11] += fallen as f64;
                    self.street.telemetry[12] += open as f64;
                    if let Some(sound) = cue {
                        let [a, b, z] = sound.at.map(f64::from);
                        let offset = base + Vector3::new(a, z + 1., -b) - self.follow;
                        self.street.acoustic.door(sound, offset);
                    }
                }
                for hit in &room.incidents {
                    if hit.kind >= incident::FIXTURE
                        && game_sim::mobpit::street::FITTINGS
                            .get(usize::from(hit.kind - incident::FIXTURE))
                            .is_some_and(|f| f.0 == game_sim::mobpit::street::Fitting::Hydrant)
                    {
                        let at = base + Vector3::new(hit.at[0].into(), 0., -f64::from(hit.at[1]));
                        if at.distance(self.follow) < 24.
                            && self
                                .street
                                .fountain
                                .is_none_or(|v| v.distance(self.follow) > at.distance(self.follow))
                        {
                            self.street.fountain = Some(at);
                        }
                    }
                }
                for &hit in room.incidents.iter().filter(|i| i.age(street_time) < 0.51) {
                    let [a, b, z] = hit.at.map(f64::from);
                    self.street.acoustic.hit(
                        hit,
                        (x, y),
                        base + Vector3::new(a, z, -b) - self.follow,
                    );
                }
                traffic.clear();
                for f in &frames[..driving] {
                    let offset = f.at - base;
                    let v = Vehicle {
                        taxi: None,
                        drive: f.drive,
                        locals: f.cabin.locals,
                        dents: f.dents,
                        x: offset.x as f32,
                        y: -offset.z as f32,
                        z: offset.y as f32,
                    };
                    if v.z.abs() < 1.5 {
                        traffic.push(Traffic::new(v, f.vx, f.vy));
                    }
                }
                for (slot, v) in room.parking.0.iter().enumerate() {
                    let pos = base + Vector3::new(v.x.into(), v.z.into(), -f64::from(v.y));
                    if pos.distance(self.follow) >= 45. {
                        continue;
                    }
                    if let Some(frame) = frames[..driving]
                        .iter_mut()
                        .find(|f| f.drive.id() == v.drive.id() && pos.distance(f.at) < 3.2)
                    {
                        if !frame.driver {
                            frame.cabin.locals = v.locals;
                            frame.cabin.taxi = v.taxi;
                            frame.driver = v.taxi.is_some();
                        }
                    } else {
                        let [vx, vy] = v.road_velocity();
                        if v.z.abs() < 1.5 {
                            traffic.push(Traffic::new(*v, vx, vy));
                        }
                        let key = if v.taxi.is_some() {
                            Key::Taxi(x, y)
                        } else {
                            Key::Bay(x, y, slot)
                        };
                        let mut frame =
                            Frame::parked(key.clone(), *v, pos, room.layout.city.is_empty());
                        if v.taxi.is_some() {
                            occupied.insert(key.clone());
                            let sample = self.street.suspension.entry(key).or_default().update(
                                Sample {
                                    point: [
                                        f64::from(x) * 40. + f64::from(v.x),
                                        f64::from(y) * 40. + f64::from(v.y),
                                        f64::from(v.z),
                                    ],
                                    velocity: [f64::from(vx), f64::from(vy), 0.],
                                    heading: f64::from(v.drive.yaw()),
                                },
                                dt,
                                false,
                            );
                            frame.driver = true;
                            frame.at.x = sample.point[0] - f64::from(rx) * 40.;
                            frame.at.z = -sample.point[1] + f64::from(ry) * 40.;
                            frame.drive = Drive(
                                Drive::new(v.drive.id(), sample.heading as f32, v.drive.steer()).0
                                    | (v.drive.0 & 0xe000_0000),
                            );
                            frame.vx = sample.velocity[0] as f32;
                            frame.vy = sample.velocity[1] as f32;
                            frame.throttle = if v.drive.power() { 0.42 } else { 0. };
                        }
                        frames.push(frame);
                    }
                }
                if self.environment.is_none() || self.avatars.is_none() {
                    continue;
                }
                for (i, citizen) in room.residents.iter_mut().enumerate() {
                    let time = street_time;
                    let fall = room
                        .incidents
                        .iter()
                        .find(|hit| hit.resident(i) && time - hit.time < incident::LIFE);
                    let slot = i as u16 + 1;
                    let mut row = diverted
                        .iter()
                        .position(|e| e.walker == slot && (x, y) == (e.rx, e.ry))
                        .map(|index| diverted.swap_remove(index));
                    let mut walk = citizen.step(
                        time,
                        &traffic,
                        row.is_some() || fall.is_some_and(|e| time - e.time < incident::REST),
                    );
                    if let Some(r) = &row {
                        walk.x = r.x;
                        walk.y = r.y;
                        walk.vx = r.vx;
                        walk.vy = r.vy;
                        walk.yaw = r.face;
                    }
                    let (mut lift, mut tumble, mut tilt) = (0., 0., None);
                    if let Some(hit) = fall {
                        let ([px, py, z], roll) = hit.tumble(time, [walk.x, walk.y]);
                        walk.x = px;
                        walk.y = py;
                        lift = z;
                        tumble = roll;
                        let direction = f64::from(hit.way[1].atan2(hit.way[0]));
                        if roll > 0.01 {
                            let q = Quaternion::from_rotation_y(direction);
                            tilt = Some(
                                q * Quaternion::from_rotation_z(-1.405 * f64::from(roll))
                                    * q.conjugate(),
                            );
                            walk.vx = 0.;
                            walk.vy = 0.;
                        }
                        self.street.telemetry[10] += 1.;
                    }
                    let location = base + Vector3::new(walk.x.into(), 0., -f64::from(walk.y));
                    let distance = location.distance(self.follow);
                    if distance > 26. {
                        continue;
                    }
                    let key = format!("street/{x}/{y}/{i}");
                    let known = self.bodies.contains_key(&key);
                    if !known && distance > 22. {
                        continue;
                    }
                    crowd.push((
                        distance
                            - if row.is_some() {
                                12.
                            } else if known {
                                3.
                            } else {
                                0.
                            },
                        Drawn {
                            k: key,
                            walker: if fall.is_none() { slot } else { 0 },
                            street_facing: row.as_ref().is_some_and(|r| r.street_facing),
                            street_ready: row.as_ref().is_some_and(|r| r.street_ready),
                            stumble: row.as_ref().map_or(0, |r| r.stumble),
                            knockdown: row.as_ref().map_or(0, |r| r.knockdown),
                            fight: row.as_mut().and_then(|r| r.fight.take()),
                            dead: row.as_ref().is_some_and(|r| r.dead),
                            kind: ActorKind::Resident,
                            avatar: (citizen.look & 1) as u8,
                            look: Some(citizen.look),
                            gear: Some(citizen.gear),
                            physique: citizen.physique,
                            rx: x,
                            ry: y,
                            x: walk.x,
                            y: walk.y,
                            z: 0.018 + row.as_ref().map_or(0., |r| r.z) + lift + 0.12 * tumble,
                            tilt,
                            tumble,
                            face: walk.yaw,
                            vx: walk.vx,
                            vy: walk.vy,
                            hp: row.as_ref().map_or(100., |r| r.hp),
                            sidewalk: (row.is_none() && fall.is_none()).then(|| {
                                let block = game_sim::grid::mix(seed, 0x51de, x, y);
                                sidewalk::Cue::new(
                                    game_sim::grid::hash32(block ^ i as u32),
                                    time,
                                    f64::from(walk.vx.hypot(walk.vy)),
                                    i >= 8,
                                    [walk.x, walk.y],
                                )
                            }),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        let pending_exit = local.map_or(0, |i| drawn[i].pending_exit);
        self.street
            .seats
            .bridge(&mut frames, rx, ry, dt, pending_exit);
        seats::residents(&mut frames, drawn, seed, (rx, ry), self.follow);
        let local = local.map(|i| &drawn[i]);
        crowd.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.k.cmp(&b.1.k)));
        crowd.truncate(sidewalk::LIMIT);
        if !crowd.is_empty() && !self.clock.reduced {
            self.street_attention(&mut crowd, local, (rx, ry));
        }
        if let Some(e) = local.filter(|e| e.drive == 0) {
            self.street.telemetry[31] = f64::from(e.pulling);
            if let Some(name) = self.street.seats.prompt(e, &frames, rx, ry) {
                self.street.name = Some(name);
                self.street.telemetry[18] = f64::from(self.street.seats.nearby);
            }
            // Nearest physical parked chassis for inspection, including
            // the frames between predicted exit and confirmed parking.
            let here = Vector3::new(
                f64::from(e.rx - rx) * 40. + f64::from(e.x),
                f64::from(e.z),
                -f64::from(e.ry - ry) * 40. - f64::from(e.y),
            );
            if let Some(f) = frames
                .iter()
                .filter(|f| !f.driver)
                .min_by(|a, b| a.at.distance(here).total_cmp(&b.at.distance(here)))
            {
                self.street.telemetry[21..26].copy_from_slice(&[
                    f64::from(f.drive.id()),
                    f.at.x + 40. * f64::from(rx),
                    -f.at.z + 40. * f64::from(ry),
                    f.at.y - 0.018,
                    f64::from(f.dents),
                ]);
            }
        }
        self.street
            .suspension
            .retain(|key, _| occupied.contains(key));
        for frame in &mut frames {
            let base = frame.at.y;
            self.road_attitude(frame, dt);
            if frame.mine {
                self.follow.y += frame.at.y - base;
            }
            self.street
                .seats
                .hear(frame, drawn, &mut self.street.acoustic, self.follow);
            if frame.mine {
                self.street.bank = Some(frame.tilt);
            }
            self.street.upload(
                &mut self.gpu,
                &material,
                frame,
                frame.at.distance(self.follow),
                dt as f32,
                self.first_person,
            )?;
        }
        self.street.headlights.extend(
            frames
                .iter()
                .filter(|f| f.cabin.mask != 0)
                .flat_map(Self::headlights),
        );
        let stale: Vec<_> = self
            .street
            .models
            .iter()
            .filter(|(_, m)| !m.present)
            .map(|(k, _)| k.clone())
            .collect();
        for id in stale {
            if let Some(m) = self.street.models.remove(&id) {
                self.gpu.dispose(m.node).map_err(|e| e.to_string())?;
            }
        }
        for f in frames.iter().filter(|f| f.cabin.mask != 0) {
            if let Some(model) = self.street.models.get(&f.key) {
                for &idx in f.cabin.actors.iter().flatten() {
                    let e = &mut drawn[idx];
                    e.ride = model.pose;
                    e.face = f.drive.yaw();
                    let yaw = Quaternion::from_rotation_y(f64::from(e.face));
                    e.tilt = Some(yaw * f.tilt * yaw.conjugate());
                    e.x = (f.at.x - 40. * f64::from(e.rx - rx)) as f32;
                    e.y = (-f.at.z - 40. * f64::from(e.ry - ry)) as f32;
                    e.z = f.at.y as f32;
                    if e.mine {
                        if let Some(p) = e.passage {
                            self.street.telemetry[16..21].copy_from_slice(&[
                                p.t,
                                p.angle,
                                f64::from(f.cabin.mask),
                                p.seat.index() as f64,
                                f64::from(p.pulled),
                            ]);
                        }
                        self.street.telemetry[4..8]
                            .copy_from_slice(&model.pose.spins().map(f64::from));
                        self.street.telemetry[9] = f64::from(model.pose.burnout);
                    }
                }
                seats::pulling(f, drawn, rx, ry);
                for (i, angle) in f.cabin.angles.iter().enumerate() {
                    self.street.telemetry[26 + i] =
                        self.street.telemetry[26 + i].max(f64::from(*angle));
                }
                self.street.telemetry[30] += f64::from(f.cabin.mask.count_ones());
            }
        }
        self.street.stats = [
            frames.iter().filter(|f| !f.driver).count() as u32,
            player_drivers,
            crowd.len() as u32,
            crowd
                .iter()
                .filter(|(_, e)| e.vx != 0. || e.vy != 0.)
                .count() as u32,
            raw,
            crowd
                .iter()
                .filter_map(|(_, e)| e.gear)
                .collect::<HashSet<_>>()
                .len() as u32,
        ];
        if let Some(me) = drawn
            .iter()
            .find(|e| e.mine && e.kind == ActorKind::Player && !e.dead && e.drive == 0)
        {
            // Only soften a bystander actually between the third-person
            // camera and one of its subjects. Their shadow, traffic and
            // interactions remain intact. Never cut away the opponent.
            if !self.first_person && me.street_target != 0 {
                if let Some((_, opponent)) = crowd
                    .iter()
                    .find(|(_, e)| (e.rx, e.ry, e.walker) == (me.rx, me.ry, me.street_target))
                {
                    let eye = self
                        .gpu
                        .scene_mut()
                        .get(self.camera)
                        .map_err(|e| e.to_string())?
                        .position;
                    let point = |r: &Drawn| {
                        self.world(
                            f64::from(r.rx) * f64::from(ROOM_SIZE) + f64::from(r.x),
                            f64::from(r.z),
                            f64::from(r.ry) * f64::from(ROOM_SIZE) + f64::from(r.y),
                        )
                        .to_array()
                    };
                    let subjects = [point(me), point(opponent)];
                    for (_, bystander) in &mut crowd {
                        if (bystander.rx, bystander.ry, bystander.walker)
                            != (me.rx, me.ry, me.street_target)
                            && bystander.fight.is_none()
                            && !bystander.street_ready
                        {
                            bystander.cutaway = crate::traffic::presentation::bystander_cutaway(
                                eye.to_array(),
                                subjects,
                                point(bystander),
                            );
                        }
                    }
                }
            }
            let from = [me.x, me.y, me.z + 1.18];
            for (_, r) in &crowd {
                if r.walker == 0
                    || (r.rx, r.ry) != (me.rx, me.ry)
                    || (me.x - r.x).hypot(me.y - r.y) > 11.
                {
                    continue;
                }
                let clear = game_sim::mobpit::fight::in_sight(
                    PitRoomContext {
                        seed,
                        x: r.rx,
                        y: r.ry,
                    },
                    from,
                    [r.x, r.y, r.z + 1.18],
                );
                self.street.targets.extend_from_slice(&[
                    r.rx as f32,
                    r.ry as f32,
                    f32::from(r.walker),
                    r.x,
                    r.y,
                    r.z,
                    r.vx,
                    r.vy,
                    f32::from(clear),
                ]);
            }
        }
        drawn.extend(crowd.into_iter().map(|(_, e)| e));
        if let Some(env) = &mut self.environment {
            env.contacts = if active || !self.street.rubber.is_empty() {
                let x = f64::from(rx) * f64::from(ROOM_SIZE);
                let z = -f64::from(ry) * f64::from(ROOM_SIZE);
                self.street.rubber.update(
                    seed,
                    dt as f32,
                    frames.iter().filter(|f| f.driver && f.marks).map(|f| {
                        use std::hash::{Hash, Hasher};
                        let mut key = std::hash::DefaultHasher::new();
                        f.key.hash(&mut key);
                        tyres::Contact {
                            key: key.finish(),
                            drive: f.drive,
                            x: x + f.at.x,
                            z: z + f.at.z,
                            loose: f.loose,
                            wet: f.surface.water > 0.,
                            hand: f.hand,
                        }
                    }),
                );
                let eye = [self.follow.x as f32, self.follow.z as f32];
                for (&(i, j), room) in &self.rooms {
                    if (i - rx).abs().max((j - ry).abs()) <= 1 && !room.cuts.ruts.is_empty() {
                        self.street.rubber.survey(
                            &room.cuts.ruts,
                            [(i - rx) as f32 * ROOM_SIZE, (ry - j) as f32 * ROOM_SIZE],
                            eye,
                        );
                    }
                }
                let mut rows = contacts(
                    &mut frames,
                    drawn,
                    rx,
                    ry,
                    self.follow,
                    &self.rooms,
                    &mut self.street.people,
                );
                rows[0][2] = self.street.rubber.write(
                    &mut rows[ground::TREAD_START..ground::TREAD_END],
                    x,
                    z,
                );
                rows[0][3] = f32::from(
                    rows[ground::TREAD_START..ground::TREAD_END]
                        .iter()
                        .step_by(3)
                        .any(|v| v[3] < 0.),
                );
                self.street.telemetry[13] = f64::from(rows[0][2]);
                rows
            } else {
                self.street.rubber = tyres::Marks::default();
                contacts(
                    &mut [],
                    drawn,
                    rx,
                    ry,
                    self.follow,
                    &self.rooms,
                    &mut self.street.people,
                )
            };
            env.trails.update(
                &mut self.gpu,
                &self.street,
                &frames,
                (seed, rx, ry),
                trails::Step {
                    dt: dt as f32,
                    reduced: self.clock.reduced,
                },
            )?;
        }
        self.street
            .acoustic
            .motors(&frames, &self.street.models, self.follow);
        self.chase(drive, speed, dt);
        Ok(())
    }

    /// Sample all four tyre contacts in their owning rooms so a vehicle
    /// can crest a ridge or cross the seam on a banked hillside.
    fn road_attitude(&mut self, f: &mut Frame, dt: f64) {
        let Some((_, rx, ry)) = self.focus else {
            return;
        };
        let kind = f.drive.kind().unwrap();
        let shape = kind.chassis();
        let [u, w] = f.drive.axis().map(f64::from);
        let half = 0.5 * f64::from(shape.axles);
        let track = if kind.enclosed() {
            f64::from(tyres::half_track(kind))
        } else {
            f64::from(shape.width) * 0.84
        };
        let height = |ahead: f64, right: f64| {
            let x = f.at.x + u * ahead + w * right;
            let y = -f.at.z + w * ahead - u * right;
            let i = ((x + 20.) / 40.).floor() as i32;
            let j = ((y + 20.) / 40.).floor() as i32;
            let bed = self.rooms.get(&(rx + i, ry + j)).and_then(|room| {
                let x = (x - 40. * i as f64) as f32;
                let y = (y - 40. * j as f64) as f32;
                let h = room.living.support(&room.terrain, x, y)?;
                let raised = kind.enclosed()
                    && !room.layout.city.is_empty()
                    && !room.cuts.disturbed(x, y)
                    && f.at.y.abs() < 0.3;
                Some(if raised {
                    h + crate::traffic::springs::kerb(x, y)
                } else if room.cuts.ruts.is_empty() {
                    h
                } else {
                    // Sample the single track down the spine of a bicycle,
                    // even though its body still banks with the cross slope.
                    let offset = if kind.enclosed() { 0. } else { right };
                    let wheel = [x - (w * offset) as f32, y + (u * offset) as f32];
                    h - room.cuts.ruts.depth(wheel[0], wheel[1])
                })
            });
            let floor = f.at.y - 0.018;
            bed.map(f64::from)
                .filter(|v| (v - floor).abs() < 1.4)
                .unwrap_or(floor)
        };
        let bed = [
            height(half, -track),
            height(half, track),
            height(-half, -track),
            height(-half, track),
        ];
        if kind.enclosed() {
            let sink = game_sim::mobpit::street::Panels(f.dents).tyres();
            let bed = std::array::from_fn(|i| bed[i] - 0.067 * f64::from(sink[i]));
            let mut parked = crate::traffic::springs::Springs::default();
            let springs = self
                .street
                .suspension
                .get_mut(&f.key)
                .map_or(&mut parked, |v| &mut v.springs);
            let contact = springs.support(kind, f.at.y - 0.018, bed, half, track, dt);
            f.tilt = Quaternion::from_rotation_z(contact.pitch)
                * Quaternion::from_rotation_x(contact.bank);
            f.at.y += contact.rise;
            f.travel = contact.travel;
            return;
        }
        let [fl, fr, rl, rr] = bed;
        let pitch = ((fl + fr - rl - rr) * 0.25).atan2(half).clamp(-0.64, 0.64);
        let bank = ((fl + rl - fr - rr) * 0.25).atan2(track).clamp(-0.55, 0.55);
        f.tilt = Quaternion::from_rotation_z(pitch) * Quaternion::from_rotation_x(bank);
        let offset = ((fl + fr + rl + rr) * 0.25 + 0.018 - f.at.y).clamp(-0.075, 0.24);
        f.at.y += offset;
    }

    fn headlights(f: &Frame) -> impl Iterator<Item = Headlight> {
        let (places, half, power) = crate::traffic::headlamps(f.drive.kind().unwrap());
        let turn = Quaternion::from_rotation_y(f.drive.yaw().into()) * f.tilt;
        let lenses = crate::traffic::lamps(game_sim::mobpit::street::Panels(f.dents));
        let origin = f.at;
        places.into_iter().filter_map(move |at| {
            let power = power * lenses[usize::from(at[2] > 0.)];
            (power > 0.).then(|| Headlight {
                at: origin + turn * Vector3::from_array(at.map(f64::from)),
                turn,
                half,
                power,
            })
        })
    }

    pub(super) fn street_clearance(&self, target: Vector3, offset: Vector3) -> f64 {
        let Some(room) = self.focus.and_then(|(_, x, y)| self.rooms.get(&(x, y))) else {
            return 1.;
        };
        if self.street.name.is_none() || room.layout.city.is_empty() {
            return 1.;
        }
        let point = |v: Vector3| [v.x as f32, -v.z as f32, v.y as f32];
        f64::from(street_clearance(
            point(target),
            point(offset),
            &room.layout.city,
            &room.city.damage,
        ))
    }

    fn chase(&mut self, drive: Drive, speed: f64, dt: f64) {
        self.street.widen +=
            (0.109 * (speed / 15.).min(1.).powi(2) - self.street.widen) * (1. - (-dt * 3.6).exp());
        let prev = self.street.current;
        self.street.current = drive;
        self.street.manual = (self.street.manual - dt).max(0.);
        let Some(kind) = drive.kind() else {
            if let Some((distance, pitch)) = self.street.saved.take() {
                self.distance = distance;
                self.orbit_pitch = pitch;
            }
            return;
        };
        let initial = prev.id() != drive.id();
        let yaw = f64::from(drive.yaw());
        let rear = yaw - std::f64::consts::FRAC_PI_2;
        let motion = self.street.seats.local.filter(|p| p.t < 1.);
        let distance = match kind {
            Kind::Truck => 9.2,
            Kind::Car => 7.34,
            _ => 5.21,
        };
        let pitch = if kind == Kind::Truck { 0.49 } else { 0.36 };
        if initial {
            self.street.saved = Some((self.distance, self.orbit_pitch));
            if motion.is_none() {
                self.distance = distance;
                self.orbit_pitch = pitch;
                self.orbit_yaw = rear;
                self.look_yaw = yaw;
                self.look_pitch = -0.057;
            }
            self.orbit_pending = Vector3::ZERO;
            self.street.manual = 0.;
        }
        if self.dragging.is_some() || self.street.manual > 0. {
            return;
        }
        let angle = |d: f64| d.sin().atan2(d.cos());
        if self.first_person {
            self.look_yaw += angle(yaw - self.look_yaw) * (1. - (-dt * 12.).exp());
        }
        if let Some(p) = motion {
            // Arc around the door in use. Zoom out again as the latch
            // closes. The same curve runs backwards on the way out.
            let (walk, start) = self.street.saved.unwrap_or((distance, pitch));
            let inside = ease(0.58, 0.98, p.t);
            let near = ease(0., 0.32, p.t) * (1. - inside);
            let far = 1. - inside - near;
            let side = if kind.enclosed() { 1.23 } else { 0.81 };
            let target = rear + f64::from(p.door.side()) * side * (1. - inside);
            // A sidewalk can be narrower than the orbit. Look along the
            // flank from behind instead of through a shop window.
            let offset = Vector3::new(target.sin(), 0.27, target.cos()) * 4.1;
            let room = self.street_clearance(self.follow, offset);
            let target = rear + (target - rear) * room.clamp(0.24, 1.);
            let response = if room < 0.9 { 14. } else { 9. };
            self.orbit_yaw += angle(target - self.orbit_yaw) * (1. - (-dt * response).exp());
            self.distance = walk * far
                + distance * inside
                + near * if kind == Kind::Truck { 5.8 } else { 4.48 };
            self.orbit_pitch = start * far + pitch * inside + near * 0.263;
        } else if speed > 0.17 {
            self.orbit_yaw += angle(rear - self.orbit_yaw) * (1. - (-dt * 6.).exp());
        }
    }
}

// The material uses only the nearest contact patches. The sun shadow
// still uses the full geometry. Coordinates share the terrain's floating
// origin so there is no discontinuity when a car changes rooms.
pub(super) use ground::{Contacts, EMPTY};

fn contacts(
    frames: &mut [Frame],
    drawn: &[Drawn],
    rx: i32,
    ry: i32,
    eye: Vector3,
    rooms: &HashMap<(i32, i32), RoomChunk>,
    people: &mut Vec<u64>,
) -> Contacts {
    let mut rows = EMPTY;
    frames.sort_by(|a, b| {
        b.driver.cmp(&a.driver).then_with(|| {
            a.at.distance_squared(eye)
                .total_cmp(&b.at.distance_squared(eye))
        })
    });
    for (i, f) in frames.iter().take(ground::VEHICLES).enumerate() {
        let kind = f.drive.kind().unwrap();
        let shape = kind.chassis();
        let [dx, dy] = f.drive.axis();
        let lamps = if !f.driver {
            0.
        } else {
            match kind {
                Kind::Car | Kind::Truck => 1.,
                Kind::Moped | Kind::Motorcycle => 0.72,
                Kind::Bicycle => 0.25,
                _ => 0.,
            }
        };
        rows[1 + 2 * i] = [f.at.x as f32, f.at.z as f32, dx, -dy];
        rows[2 + 2 * i] = [
            shape.half,
            shape.width,
            shape.axles * 0.5,
            if f.drive.braking() { -lamps } else { lamps },
        ];
        let rotation = Quaternion::from_rotation_y(f64::from(f.drive.yaw())) * f.tilt;
        let flat = game_sim::mobpit::street::Panels(f.dents)
            .tyres()
            .map(|v| 0.067 * v);
        let wheels = ground::wheel_points(kind, f.at, rotation, f.travel, flat);
        ground::vehicle(&mut rows, i, wheels, |point| {
            let x = point.x;
            let y = -point.z;
            let i = (x / 40.).round() as i32;
            let j = (y / 40.).round() as i32;
            let room = rooms.get(&(rx + i, ry + j))?;
            let x = (x - f64::from(i) * 40.) as f32;
            let y = (y - f64::from(j) * 40.) as f32;
            let raised = kind.enclosed()
                && !room.layout.city.is_empty()
                && !room.cuts.disturbed(x, y)
                && f.at.y.abs() < 0.3;
            let terrain = room.living.support(&room.terrain, x, y).map(|bed| {
                if raised {
                    bed + crate::traffic::springs::kerb(x, y)
                } else {
                    bed - room.cuts.ruts.depth(x, y)
                }
            });
            let stone = room
                .ruin
                .as_ref()
                .and_then(|r| r.tread([x, y], point.y as f32 + game_sim::mobpit::STONE_STEP));
            let surface = terrain
                .into_iter()
                .chain(stone)
                .filter(|h| f64::from(*h) <= point.y + 0.1)
                .reduce(f32::max)?;
            Some(f64::from(surface))
        });
    }
    rows[0][0] = frames.len().min(ground::VEHICLES) as f32;
    people.clear();
    let mut nearest = ground::Nearest::default();
    for e in drawn.iter().filter(|e| {
        matches!(
            e.kind,
            ActorKind::Player | ActorKind::Resident | ActorKind::Mob
        ) && !e.dead
            && e.drive == 0
            && e.travel & game_sim::mobpit::living::MODE == 0
    }) {
        let at = Vector3::new(
            (e.rx - rx) as f64 * 40. + f64::from(e.x),
            f64::from(e.z),
            -((e.ry - ry) as f64 * 40. + f64::from(e.y)),
        );
        let distance = at.distance_squared(eye);
        if !distance.is_finite() || distance > 26. * 26. {
            continue;
        }
        let creature = e.kind == ActorKind::Mob && e.raider.is_none();
        let key = if e.mine && e.kind == ActorKind::Player {
            "controlled"
        } else {
            &e.k
        };
        let identity = ground::identity(key);
        let radius = if creature {
            0.429 + 0.103 * f32::from(e.tier)
        } else {
            0.334
        };
        nearest.insert(
            ground::Rank {
                mine: e.mine,
                creature,
                distance,
                identity,
            },
            [at.x as f32, at.z as f32, radius, e.z],
        );
    }
    for (i, (rank, row)) in nearest.into_iter().enumerate() {
        rows[ground::PERSON_START + i] = row;
        people.push(rank.identity);
    }
    let count = people.len();
    rows[0][1] = count as f32;
    rows
}
