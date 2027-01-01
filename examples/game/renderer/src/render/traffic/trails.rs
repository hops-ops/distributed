//! A pair of fixed particle batches, independent of the number of wheels.
//! New puffs are attached to the contact patches. Old ones stay in world
//! space when their car moves or the camera changes rooms.
use super::*;
use game_sim::mobpit::street::{Fitting, Panels, FITTINGS};
use std::collections::VecDeque;

const PER_DRAW: usize = 8;
const CARDS: usize = 38;
const STEP: f32 = 0.104;

pub(super) struct Step {
    pub dt: f32,
    pub reduced: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Cloud {
    Soil = 1,
    Rubber,
    Water,
    Steam,
    Jet,
    Spray,
}

struct Pulse {
    kind: Cloud,
    centre: Vector3,
    angle: f32,
    track: f32,
    power: f32,
    age: f32,
}

pub(in crate::render) struct Trails {
    pub(in crate::render) draws: [Object3D; 2],
    recent: VecDeque<Pulse>,
    next: f32,
    seed: u32,
}

fn geometry() -> Result<BufferGeometry, String> {
    let points = (0..PER_DRAW * CARDS)
        .map(|i| {
            let roll = |salt| game_sim::grid::unit(game_sim::grid::mix(9179, salt, i as i32, 7));
            [(i / CARDS) as f32, roll(19), roll(47)]
        })
        .collect::<Vec<_>>();
    let colours = points
        .iter()
        .flat_map(|&p| [p; 4].into_iter().flatten())
        .collect();
    let mut geom = environment::cards(points)?;
    set_colors(&mut geom, colours)?;
    Ok(geom)
}

impl Trails {
    pub async fn new(gpu: &mut GpuApp, field: &GpuBuffer) -> Result<Self, String> {
        let source = concat!(
            include_str!("../climate.wgsl"),
            "\n",
            include_str!("trails.wgsl")
        );
        let program = ShaderProgram::new(gpu.renderer(), source, &[field])
            .await
            .map_err(|e| e.to_string())?;
        let mut batch = || -> Result<Object3D, String> {
            let node = environment::transparent_mesh(gpu, program.clone(), geometry()?, 13)?;
            let n = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            n.name = "Road spray".into();
            if let NodeKind::Mesh(m) = &mut n.kind {
                Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_colors = true;
            }
            Ok(node)
        };
        Ok(Self {
            draws: [batch()?, batch()?],
            recent: VecDeque::with_capacity(16),
            next: 0.,
            seed: 0,
        })
    }

    pub(super) fn active(&self) -> bool {
        !self.recent.is_empty()
    }

    fn emit(&mut self, kind: Cloud, centre: Vector3, angle: f32, track: f32, power: f32) {
        if power < 0.06 {
            return;
        }
        if self.recent.len() == self.draws.len() * PER_DRAW {
            self.recent.pop_front();
        }
        self.recent.push_back(Pulse {
            kind,
            centre,
            angle,
            track,
            power: power.min(1.),
            age: 0.,
        });
    }

    /// Coordinates at wheel and radiator height include the chassis
    /// attitude. A splash sits on the water plane even on a sloping bed.
    fn wheels(&mut self, f: &Frame, pose: Ride, origin: Vector3) {
        let drive = f.drive;
        let kind = drive.kind().unwrap();
        let dims = kind.chassis();
        let yaw = drive.yaw();
        let speed = f.vx.hypot(f.vy);
        let track = tyres::half_track(kind);
        let world = f.at + origin;
        let along = |d: f32| {
            Quaternion::from_rotation_y(f64::from(yaw)) * f.tilt * Vector3::X * f64::from(d)
        };
        let dir = if pose.speed < 0. { -1. } else { 1. };
        let angle = if dir < 0. {
            yaw + std::f32::consts::PI
        } else {
            yaw
        };
        let rear = world + along(-0.5 * dims.axles * dir);
        if f.depth > 0.02 {
            let mut front = world + along(0.48 * dims.axles * dir);
            front.y = world.y + f64::from(f.depth);
            self.emit(
                Cloud::Water,
                front,
                angle,
                track,
                (speed * 0.17) * (f.depth * 8.).min(1.),
            );
        } else if f.loose {
            let slip = if drive.skid() { 0.30 } else { 0. };
            self.emit(
                Cloud::Soil,
                rear,
                angle,
                track,
                (speed * 0.036 + pose.burnout.abs() * 0.92 + slip) * f.surface.dry,
            );
        } else if f.marks && f.surface.water > 0. {
            self.emit(
                Cloud::Spray,
                rear,
                angle,
                track,
                f.surface.spray(speed, drive.skid()),
            );
        } else if f.marks && drive.skid() {
            self.emit(
                Cloud::Rubber,
                rear,
                angle,
                track,
                (speed - 1.8) * 0.09 * f.surface.dry,
            );
        }
        if kind.enclosed() && f.driver {
            let wear = Panels(f.dents).engine();
            let bonnet = world
                + along(dims.half * 0.8)
                + Vector3::Y * if kind == Kind::Truck { 1.04 } else { 0.79 };
            self.emit(Cloud::Steam, bonnet, yaw, 0., (wear - 0.14) * 1.1);
        }
    }

    pub(super) fn update(
        &mut self,
        gpu: &mut GpuApp,
        street: &Street,
        frames: &[Frame],
        focus: (u32, i32, i32),
        step: Step,
    ) -> Result<(), String> {
        let Step { dt, reduced } = step;
        let (seed, rx, ry) = focus;
        let origin = Vector3::new(rx.into(), 0., -f64::from(ry)) * f64::from(ROOM_SIZE);
        for cloud in &mut self.recent {
            cloud.age += dt;
        }
        self.recent.retain(|p| p.age < 0.96);
        if self.seed != seed || reduced {
            self.recent.clear();
            self.seed = seed;
        }
        self.next -= dt;
        if self.next <= 0. && !reduced {
            self.next = (self.next + STEP).max(0.);
            for f in frames.iter().filter(|f| f.driver).take(2) {
                if let Some(m) = street.models.get(&f.key) {
                    self.wheels(f, m.pose, origin);
                }
            }
            if let Some(at) = street.fountain {
                self.emit(Cloud::Jet, at + origin, 0., 0., 1.);
            }
        }
        for (j, node) in self.draws.iter().enumerate() {
            let n = gpu.scene_mut().get_mut(*node).map_err(|e| e.to_string())?;
            n.visible = self.recent.len() > j * PER_DRAW;
            if !n.visible {
                continue;
            }
            if let NodeKind::Mesh(m) = &mut n.kind {
                let uniforms = &mut Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                uniforms.fill([0.; 4]);
                for (i, p) in self
                    .recent
                    .iter()
                    .skip(PER_DRAW * j)
                    .take(PER_DRAW)
                    .enumerate()
                {
                    let v = p.centre - origin;
                    uniforms[2 * i] = [v.x as f32, v.y as f32, v.z as f32, p.age];
                    uniforms[2 * i + 1] = [p.angle, p.track, p.power, p.kind as u8 as f32];
                }
            }
        }
        Ok(())
    }
}

/// Fresh, material-specific chips reuse the masonry effect pool. The
/// replicated incident remains in view much longer than the impulse.
pub(in crate::render) fn debris(hit: incident::Incident) -> Option<ruin::Blow> {
    if hit.speed < 1.75 || hit.kind < incident::METAL {
        return None;
    }
    use distributed_game_world::masonry::Material::{Iron, Limestone, Oak};
    let of = match hit.kind {
        incident::STONE => Limestone,
        incident::DOOR => Oak,
        k if k >= incident::FIXTURE
            && FITTINGS
                .get((k - incident::FIXTURE) as usize)
                .is_some_and(|f| f.0 == Fitting::Utility) =>
        {
            Oak
        }
        _ => Iron,
    };
    let [a, b] = hit.way;
    let n = a.hypot(b).max(0.01);
    Some(ruin::Blow {
        at: hit.at,
        size: (hit.speed * 0.078).clamp(0.21, 1.05),
        normal: [-a / n * 0.866, -b / n * 0.866, 0.5],
        of: ruin::Hit::Piece(of),
        // Steel strikes sparks, as a blade does.
        blade: of == Iron,
        after: 0.,
        weight: 0.,
    })
}
