//! The city's wheel meshes and street population. Mobility remains in
//! game_sim. The renderer only owns articulation and the view.
use super::*;
use crate::audio_layout as sound;
use crate::traffic::{neighbours::Traffic, tyres, Ride, Style};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};
use game_sim::mobpit::{
    street::{Drive, Kind, Vehicle},
    PitState,
};

pub(super) async fn material(gpu: &GpuApp, field: &GpuBuffer) -> Result<Arc<Material>, String> {
    let shader = concat!(
        include_str!("climate.wgsl"),
        "\n",
        include_str!("traffic.wgsl"),
        r#"
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // The driver's eye is behind the windscreen, looking out over the bonnet.
    if u.custom[2].z>.5 && (s.uv.y==3. || length(s.view_position)<.32) {discard;}
    return base;
}"#
    );
    let program = ShaderProgram::with_surface(
        gpu.renderer(),
        shader,
        concat!(
            include_str!("cavern.wgsl"),
            "\n",
            include_str!("traffic-surface.wgsl")
        ),
        "fn transform_output(c:vec4<f32>)->vec4<f32>{return cave_air(c);}",
        &[field],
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
    m.properties.vertex_colors = true;
    m.properties.flat_shading = true;
    m.properties.side = Side::Double;
    m.properties.vertex_program = Some(Arc::new(program));
    m.properties.shadow_program = Some(Arc::new(shadow));
    Ok(Arc::new(Material::Standard(m)))
}

struct Model {
    node: Object3D,
    style: Style,
    pose: Ride,
    present: bool,
}

struct Frame {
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
    shapes: HashMap<Style, Arc<BufferGeometry>>,
    models: HashMap<u8, Model>,
    rubber: tyres::Marks,
    acoustic: [(Drive, Vector3, f32); sound::ROAD_SLOTS],
    pub current: Drive,
    pub name: Option<&'static str>,
    pub seam: bool,
    pub stats: [u32; 6],
    pub manual: f64,
    saved: Option<(f64, f64)>,
}

impl Street {
    pub(super) fn audio(&self, right: Vector3, packet: &mut [f32]) {
        for ((drive, offset, speed), dst) in self.acoustic.into_iter().zip(
            packet[sound::ROAD_START..]
                .as_chunks_mut::<{ sound::ROAD_WIDTH }>()
                .0,
        ) {
            let Some(kind) = drive.kind() else { continue };
            let code = match kind {
                Kind::Car => sound::CAR,
                Kind::Truck => sound::TRUCK,
                Kind::Motorcycle => sound::MOTORCYCLE,
                Kind::Moped => sound::MOPED,
                Kind::Bicycle => sound::BICYCLE,
                Kind::Skateboard => sound::BOARD,
                Kind::Skates => sound::SKATES,
            };
            *dst = [
                drive.id() as f32,
                code as f32,
                speed,
                drive.power() as u8 as f32,
                drive.braking() as u8 as f32,
                drive.skid() as u8 as f32,
                offset.length() as f32,
                right.dot(offset.normalize_or_zero()) as f32,
            ];
        }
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
        let id = f.drive.id();
        let detail = f.driver
            || range
                < if self.models.get(&id).is_some_and(|m| m.style.detail) {
                    22.
                } else {
                    18.
                };
        let style = Style::new(f.drive, detail, f.driver);
        if self.models.get(&id).is_none_or(|m| m.style != style) {
            if let std::collections::hash_map::Entry::Vacant(entry) = self.shapes.entry(style) {
                let parts = style.build();
                let mut mesh = mesh_from(parts.positions, parts.uv, parts.indices)?;
                set_colors(&mut mesh, parts.colors)?;
                entry.insert(Arc::new(mesh));
            }
            let root = *self.root.get_or_insert_with(|| gpu.insert_group());
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::clone(&self.shapes[&style]),
                    Arc::clone(paint),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let old = self.models.insert(
                id,
                Model {
                    node,
                    style,
                    pose: Ride::default(),
                    present: true,
                },
            );
            if let Some(old) = old {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
        }
        let model = self.models.get_mut(&id).unwrap();
        model.present = true;
        if f.driver {
            model.pose.tick(f.drive, f.vx, f.vy, dt);
        } else {
            model.pose = Ride::default();
        }
        let n = gpu
            .scene_mut()
            .get_mut(model.node)
            .map_err(|e| e.to_string())?;
        n.position = f.at;
        n.quaternion = Quaternion::from_rotation_y(f64::from(f.drive.yaw()));
        n.cast_shadow = detail;
        n.receive_shadow = true;
        n.matrix_world_needs_update = true;
        if let NodeKind::Mesh(m) = &mut n.kind {
            apply_pose(m, &model.pose.uniform(f.drive, f.driver, f.mine && first));
        }
        Ok(())
    }

    pub fn eye(&self) -> Vector3 {
        let (nose, height, offset) = match self.current.kind() {
            Some(Kind::Truck) => (1.762, 1.792, -0.39),
            Some(Kind::Car) => (0.099, 1.169, -0.361),
            Some(Kind::Bicycle) => (0.061, 1.507, 0.),
            Some(Kind::Moped | Kind::Motorcycle) => (0.052, 1.439, 0.),
            Some(_) => (0., 1.55, 0.),
            None => return Vector3::ZERO,
        };
        Quaternion::from_rotation_y(self.current.yaw().into())
            * Vector3::new(nose, height - EYE, offset)
    }
}

impl Inner {
    pub(super) fn street_frame(
        &mut self,
        drawn: &mut Vec<Drawn>,
        elapsed_ms: f64,
    ) -> Result<(), String> {
        let Some((seed, rx, ry)) = self.focus else {
            return Ok(());
        };
        let at = (rx, ry);
        let dt = (elapsed_ms * 0.001).clamp(0., 0.14);
        let active = game_sim::mobpit::city::block(seed, at).is_some();
        if !active && self.street.current.id() == 0 && self.street.models.is_empty() {
            self.street.name = None;
            self.street.stats = [0; 6];
            return Ok(());
        }
        for model in self.street.models.values_mut() {
            model.present = false;
        }
        let material = self
            .environment
            .as_ref()
            .map_or(&self.rock, |env| &env.traffic);
        let mut frames = Vec::new();
        let mut local = None;
        let mut taken = HashSet::new();
        for e in drawn.iter().filter(|e| e.kind == "player" && !e.dead) {
            if e.mine {
                local = Some(e);
            }
            let drive = Drive(e.drive);
            if drive.kind().is_none() || !taken.insert(drive.id()) {
                continue;
            }
            frames.push(Frame {
                drive,
                at: Vector3::new(
                    (e.rx - rx) as f64 * 40. + f64::from(e.x),
                    0.018,
                    -((e.ry - ry) as f64 * 40. + f64::from(e.y)),
                ),
                driver: true,
                mine: e.mine,
                vx: e.vx,
                vy: e.vy,
            });
        }
        let me = frames.iter().find(|f| f.mine);
        let drive = me.map_or(Drive(0), |f| f.drive);
        let speed = me.map_or(0., |f| f.vx.hypot(f.vy)) as f64;
        self.street.name = drive.kind().map(Kind::name);
        self.street.seam = local.is_some_and(|e| {
            drive.kind().is_some()
                && !Vehicle {
                    drive,
                    x: e.x,
                    y: e.y,
                }
                .can_park()
        });
        if self.street.name.is_none() {
            if let Some(e) = local {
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
                    .and_then(|v| v.drive.kind())
                    .map(Kind::name);
            }
        }
        let mut crowd = Vec::new();
        if active {
            let mut traffic = Vec::new();
            let driving = frames.len();
            for (&(x, y), room) in &mut self.rooms {
                if room.layout.city.is_empty() || (x - rx).abs().max((y - ry).abs()) > 1 {
                    continue;
                }
                let base = Vector3::new((x - rx) as f64 * 40., 0.018, -((y - ry) as f64 * 40.));
                traffic.clear();
                for f in &frames[..driving] {
                    let offset = f.at - base;
                    let v = Vehicle {
                        drive: f.drive,
                        x: offset.x as f32,
                        y: -offset.z as f32,
                    };
                    traffic.push(Traffic::new(v, f.vx, f.vy));
                }
                for v in &room.parking.0 {
                    let pos = base + Vector3::new(v.x.into(), 0., -f64::from(v.y));
                    if !taken.contains(&v.drive.id()) && pos.distance(self.follow) < 45. {
                        traffic.push(Traffic::new(*v, 0., 0.));
                        frames.push(Frame {
                            drive: v.drive,
                            at: pos,
                            driver: false,
                            mine: false,
                            vx: 0.,
                            vy: 0.,
                        });
                    }
                }
                if self.environment.is_none() || self.avatars.is_none() {
                    continue;
                }
                for (i, citizen) in room.residents.iter_mut().enumerate() {
                    let walk = citizen.walk(self.clock.seconds, &traffic);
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
                        distance - if known { 3. } else { 0. },
                        Drawn {
                            k: key,
                            kind: "resident".into(),
                            avatar: (citizen.look & 1) as u8,
                            look: Some(citizen.look),
                            gear: Some(citizen.gear),
                            physique: citizen.physique,
                            rx: x,
                            ry: y,
                            x: walk.x,
                            y: walk.y,
                            z: 0.018,
                            face: walk.yaw,
                            vx: walk.vx,
                            vy: walk.vy,
                            hp: 100.,
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        for frame in &frames {
            self.street.upload(
                &mut self.gpu,
                material,
                frame,
                frame.at.distance(self.follow),
                dt as f32,
                self.first_person,
            )?;
        }
        let stale: Vec<_> = self
            .street
            .models
            .iter()
            .filter_map(|(&k, m)| (!m.present).then_some(k))
            .collect();
        for id in stale {
            if let Some(m) = self.street.models.remove(&id) {
                self.gpu.dispose(m.node).map_err(|e| e.to_string())?;
            }
        }
        for e in drawn.iter_mut().filter(|e| e.drive != 0) {
            let d = Drive(e.drive);
            if let Some(ride) = self.street.models.get(&d.id()) {
                e.ride = ride.pose;
                e.face = d.yaw();
            }
        }
        crowd.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.k.cmp(&b.1.k)));
        crowd.truncate(12);
        self.street.stats = [
            (frames.len() - taken.len()) as u32,
            taken.len() as u32,
            crowd.len() as u32,
            crowd
                .iter()
                .filter(|(_, e)| e.vx != 0. || e.vy != 0.)
                .count() as u32,
            drive.0,
            crowd
                .iter()
                .filter_map(|(_, e)| e.gear)
                .collect::<HashSet<_>>()
                .len() as u32,
        ];
        drawn.extend(crowd.into_iter().map(|(_, e)| e));
        if let Some(env) = &mut self.environment {
            env.contacts = if active {
                let x = f64::from(rx) * f64::from(ROOM_SIZE);
                let z = -f64::from(ry) * f64::from(ROOM_SIZE);
                self.street.rubber.update(
                    seed,
                    dt as f32,
                    frames
                        .iter()
                        .filter(|f| f.driver)
                        .map(|f| (f.drive, x + f.at.x, z + f.at.z)),
                );
                let mut rows = contacts(&mut frames, drawn, rx, ry, self.follow);
                rows[0][2] = self.street.rubber.write(&mut rows[CONTACTS..], x, z);
                rows
            } else {
                self.street.rubber = tyres::Marks::default();
                EMPTY
            };
        }
        self.street.acoustic = Default::default();
        for (slot, driver) in self
            .street
            .acoustic
            .iter_mut()
            .zip(frames.iter().filter(|f| f.driver))
        {
            let [x, y] = driver.drive.axis();
            let relative = if driver.mine {
                Vector3::ZERO
            } else {
                driver.at - self.follow
            };
            *slot = (driver.drive, relative, x * driver.vx + y * driver.vy);
        }
        self.chase(drive, speed, dt);
        Ok(())
    }

    fn chase(&mut self, drive: Drive, speed: f64, dt: f64) {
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
        if initial {
            self.street.saved = Some((self.distance, self.orbit_pitch));
            self.distance = match kind {
                Kind::Truck => 9.2,
                Kind::Car => 7.34,
                _ => 5.21,
            };
            self.orbit_pitch = if kind == Kind::Truck { 0.49 } else { 0.36 };
            self.orbit_yaw = rear;
            self.look_yaw = yaw;
            self.look_pitch = -0.057;
            self.orbit_pending = Vector3::ZERO;
            self.street.manual = 0.;
        }
        if self.dragging.is_some() || self.street.manual > 0. {
            return;
        }
        let angle = |d: f64| d.sin().atan2(d.cos());
        if self.first_person {
            self.look_yaw += angle(yaw - self.look_yaw) * (1. - (-dt * 20.).exp());
        } else if speed > 0.17 {
            self.orbit_yaw += angle(rear - self.orbit_yaw) * (1. - (-dt * 6.).exp());
        }
    }
}

// The material uses only the nearest contact patches. The sun shadow
// still uses the full geometry. Coordinates share the terrain's floating
// origin so there is no discontinuity when a car changes rooms.
const VEHICLES: usize = 16;
const PEOPLE: usize = 16;
const CONTACTS: usize = 1 + 2 * VEHICLES + PEOPLE;
pub(super) type Contacts = [[f32; 4]; CONTACTS + tyres::ROWS];
pub(super) const EMPTY: Contacts = [[0.; 4]; CONTACTS + tyres::ROWS];

fn contacts(frames: &mut [Frame], drawn: &[Drawn], rx: i32, ry: i32, eye: Vector3) -> Contacts {
    let mut rows = EMPTY;
    frames.sort_by(|a, b| {
        b.driver.cmp(&a.driver).then_with(|| {
            a.at.distance_squared(eye)
                .total_cmp(&b.at.distance_squared(eye))
        })
    });
    for (i, f) in frames.iter().take(VEHICLES).enumerate() {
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
    }
    rows[0][0] = frames.len().min(VEHICLES) as f32;
    let mut count = 0;
    for actors in [true, false] {
        for e in drawn
            .iter()
            .filter(|e| (e.kind != "mob") == actors && !e.dead && e.drive == 0 && e.z.abs() < 0.5)
        {
            if count == PEOPLE {
                break;
            }
            let at = Vector3::new(
                (e.rx - rx) as f64 * 40. + f64::from(e.x),
                0.,
                -((e.ry - ry) as f64 * 40. + f64::from(e.y)),
            );
            if at.distance_squared(eye) > 26. * 26. {
                continue;
            }
            let radius = if actors {
                0.334
            } else {
                0.429 + 0.103 * f32::from(e.tier)
            };
            rows[1 + 2 * VEHICLES + count] =
                [at.x as f32, at.z as f32, radius, 1. - 2. * e.z.abs()];
            count += 1;
        }
    }
    rows[0][1] = count as f32;
    rows
}
