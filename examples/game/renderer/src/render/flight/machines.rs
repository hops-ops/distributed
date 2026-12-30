use super::*;
use aviation::{attitude, boarding::Ignition, gear, vortex};
use game_sim::mobpit::airfield::{Stand, FULL};

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub pilot: Pilot,
    ignition: Ignition,
    controls: glam::DVec2,
    in_air: bool,
    pub deck: f32,
    pub at: V,
    pub velocity: V,
    pub progress: f64,
}

impl Sample {
    pub fn read(e: &Drawn) -> Option<Self> {
        let pilot = if e.kind == ActorKind::Aircraft && e.slot > 0 && usize::from(e.slot) <= COUNT {
            Pilot {
                slot: e.slot,
                yaw: e.face,
                ..Pilot::default()
            }
        } else {
            Pilot::read(e.flight)
        };
        (pilot.slot > 0).then_some(Self {
            pilot,
            ignition: Ignition::at(pilot),
            controls: attitude::deflection(pilot),
            in_air: e.airborne,
            deck: 0.,
            at: V::new(e.x.into(), e.z.into(), -f64::from(e.y)),
            velocity: V::new(e.vx.into(), e.vz.into(), -f64::from(e.vy)),
            progress: f64::from(pilot.boarding()),
        })
    }
    pub fn occupied(self) -> bool {
        self.pilot.phase != Phase::Walk
    }
    pub fn ride(self) -> Ride {
        Ride {
            pilot: self.pilot,
            ignition: self.ignition,
            rotation: attitude::rotation(self.pilot),
            stick: attitude::stick(self.controls),
            progress: self.progress,
        }
    }
    pub fn velocity(self) -> f64 {
        self.velocity.with_y(0.).length()
    }
    pub fn load(self) -> f64 {
        let speed = self.velocity.length();
        let pull = (self.controls.y.abs() * 1.98 + self.controls.x.abs() * 0.24).min(1.);
        pull * ramp(12., 45., speed)
    }
    pub fn rpm(self) -> f64 {
        f64::from(self.pilot.rpm) / f64::from(FULL)
    }
}

#[derive(Clone, Copy)]
struct Impact {
    at: V,
    seconds: f64,
}

pub(super) struct Aircraft {
    impact: Option<Impact>,
    pub slot: u8,
    root: Object3D,
    nodes: Vec<(Part, Object3D)>,
    spray: Object3D,
    wake: vortex::Trail,
    // Keep the contact response out of the network smoothing loop.
    filtered: Sample,
    pub pose: Sample,
    gear: gear::Gear,
    angle: f64,
    wheels: [f64; 2],
    roll: f64,
    flaps: f64,
    missing: f64,
    seen: bool,
}

impl Aircraft {
    pub fn new(
        gpu: &mut GpuApp,
        home: Stand,
        geometry_set: &[(Part, Arc<BufferGeometry>)],
        program: &Program,
        optics: &Program,
        wake: &Program,
    ) -> Result<Self, String> {
        let root = gpu.insert_group();
        gpu.track_motion(root);
        let slot = usize::from(home.slot);
        let mut nodes = Vec::new();
        for &(part, ref g) in geometry_set {
            let glass = matches!(
                part,
                Part::Glass | Part::DoorGlass | Part::Disc | Part::TailDisc
            );
            let id = spawn(
                gpu,
                root,
                Arc::clone(g),
                if glass { optics } else { program },
                Pass {
                    slot,
                    glass,
                    shadow: !glass,
                    order: if glass { 1 } else { 0 },
                    ..Pass::default()
                },
            )?;
            nodes.push((part, id));
        }
        let mut dust = Surface::default();
        dust.panel(
            [-V::X - V::Y, V::X - V::Y, V::X + V::Y, -V::X + V::Y],
            aviation::mesh::PAINT,
        );
        let mut particles = geometry(dust)?;
        // One extra ribbon of joined quads per tip on the fixed wing.
        particles.instance_count = Some(if kind(home.slot) == Kind::Plane {
            256 + 2 * (vortex::STATIONS as u32 - 1)
        } else {
            256
        });
        let spray_root = gpu.insert_group();
        let spray = spawn(
            gpu,
            spray_root,
            Arc::new(particles),
            wake,
            Pass {
                slot,
                glass: true,
                instanced: true,
                order: 3,
                ..Pass::default()
            },
        )?;
        let pose = Sample {
            at: V::new(home.x.into(), home.z.into(), -f64::from(home.y)),
            velocity: V::ZERO,
            progress: 0.,
            ignition: Ignition::default(),
            controls: glam::DVec2::ZERO,
            in_air: false,
            deck: home.z,
            pilot: Pilot {
                slot: home.slot,
                yaw: home.heading,
                ..Default::default()
            },
        };
        Ok(Self {
            slot: home.slot,
            impact: None,
            root,
            nodes,
            spray,
            wake: vortex::Trail::default(),
            filtered: pose,
            pose,
            gear: gear::Gear::default(),
            angle: 0.,
            wheels: [0.; 2],
            roll: 0.,
            flaps: 0.,
            missing: 0.,
            seen: false,
        })
    }

    pub fn present(&self) -> bool {
        self.missing < 250.
    }

    pub fn follow(&mut self, sample: Option<Sample>, ms: f64, seed: u32) {
        let Some(mut new) = sample else {
            self.missing += ms;
            return;
        };
        let old = self.filtered;
        if self.missing < 200. && old.at.distance(new.at) < 10. && old.occupied() && new.occupied()
        {
            let t = 1. - (-ms.max(0.) / 44.).exp();
            new.ignition = old.ignition.lerp(new.ignition, t);
            new.at = old.at.lerp(new.at, t);
            new.velocity = old.velocity.lerp(new.velocity, t);
            let p = &mut new.pilot;
            attitude::smooth(old.pilot, p, t);
            new.controls = old.controls.lerp(new.controls, t);
            // A seated target must reach exactly 1. The rate limiter
            // below finishes the climb. Repeated exponential smoothing
            // of that endpoint can leave the door camera active forever.
            if p.phase == old.pilot.phase && matches!(p.phase, Phase::Boarding | Phase::Exiting) {
                new.progress = old.progress + (new.progress - old.progress) * t;
            }
        }
        // A joining observer can see a pilot already at cruise. Only
        // bridge an arrival if we actually saw this aircraft on the apron.
        if self.seen
            && self.missing < 200.
            && old.at.distance(new.at) < 1.
            && old.progress < 1.
            && matches!(
                old.pilot.phase,
                Phase::Walk | Phase::Boarding | Phase::Cold | Phase::Running
            )
            && matches!(
                new.pilot.phase,
                Phase::Boarding | Phase::Cold | Phase::Running
            )
        {
            new.progress = aviation::entry_progress(old.progress, new.progress, ms);
            if new.progress < 1. && new.pilot.phase != Phase::Boarding {
                new.pilot.approach = if old.occupied() {
                    old.pilot.approach
                } else {
                    Stand {
                        x: 0.,
                        y: 0.,
                        heading: new.pilot.yaw,
                        ..airfield::HOME[usize::from(self.slot) - 1]
                    }
                    .step()
                };
            }
        }
        let (x, y) = (new.at.x as f32, -new.at.z as f32);
        let wreck = new.pilot.phase == Phase::Wreck;
        new.deck = if wreck {
            islands::wreck_surface(seed, x, y)
        } else {
            self.impact = None;
            islands::terrain(seed, x, y).max(islands::SEA)
        };
        self.filtered = new;
        if wreck {
            self.impact_pose(&mut new, ms);
        } else if kind(new.pilot.slot) == Kind::Plane
            && new.pilot.phase == Phase::Running
            && new.pilot.surfaces.is_none()
            && new.pilot.pitch >= -0.30
            && new.pilot.bank.abs() <= 0.46
        {
            let deck = f64::from(new.deck);
            let stance = self.gear.settle(
                gear::Attitude {
                    height: new.at.y - deck,
                    pitch: f64::from(new.pilot.pitch),
                    bank: f64::from(new.pilot.bank),
                },
                new.in_air,
                new.velocity(),
                new.velocity.y,
                ms * 0.001,
            );
            new.pilot.pitch = stance.pitch as f32;
            new.pilot.bank = stance.bank as f32;
            new.at.y = deck + stance.height;
        } else {
            self.gear = gear::Gear::default();
        }
        self.pose = new;
        self.seen = true;
        self.missing = 0.;
    }

    /// Start the contact effects at the first ground sample. A tree
    /// can trip the engine several metres above the eventual resting
    /// place. Leave the launch point behind as the aircraft slides.
    fn impact_pose(&mut self, sample: &mut Sample, ms: f64) {
        let deck = f64::from(sample.deck);
        if sample.in_air && sample.at.y > deck + 0.12 && self.impact.is_none() {
            return;
        }
        let hit = match self.impact.as_mut() {
            Some(hit) => {
                hit.seconds += ms.max(0.) * 0.001;
                *hit
            }
            None => {
                let hit = Impact {
                    at: sample.at.with_y(deck),
                    seconds: if self.seen {
                        0.
                    } else {
                        f64::from(sample.pilot.ticks) / 30.
                    },
                };
                self.impact = Some(hit);
                hit
            }
        };
        if sample.deck <= islands::SEA + 0.08 {
            // A ditching throws water, then the hull settles into the sea.
            sample.at.y = deck - 0.86 * ramp(0., 1.89, hit.seconds);
        } else if kind(self.slot) == Kind::Plane {
            let a = self
                .gear
                .collapse(f64::from(sample.pilot.bank), hit.seconds);
            sample.at.y = deck + a.height;
            sample.pilot.bank = a.bank as f32;
            sample.pilot.pitch = a.pitch as f32;
        } else {
            // Let the lower shoe arrest the roll before both skids settle.
            let settle = 1. - ramp(0., 1.3, hit.seconds);
            sample.pilot.bank *= (0.59 * settle) as f32;
            sample.pilot.pitch *= (0.42 * settle) as f32;
            sample.at.y = deck
                + 1.046 * f64::from(sample.pilot.bank).abs()
                + 1.9 * f64::from(sample.pilot.pitch).abs();
        }
    }

    /// The flight uniform advances every frame. Save only the changing
    /// inputs used by opaque paint so the motion pass can replay both
    /// poses without copying the frame, weather maps or blade table.
    pub fn save_motion(
        &self,
        gpu: &mut GpuApp,
        info: &[f32],
        seconds: f32,
        reduced: bool,
    ) -> Result<(), String> {
        if !gpu.scene().get(self.root).map_err(error)?.visible {
            return Ok(());
        }
        let helicopter = kind(self.slot) == Kind::Helicopter;
        let wet = if helicopter {
            airfield::Wind::rain(info[0], -info[2])
        } else {
            0.
        };
        for &(part, id) in &self.nodes {
            if !matches!(
                part,
                Part::Hull | Part::Flaps | Part::PortAileron | Part::StarboardAileron
            ) {
                continue;
            }
            let node = gpu.scene_mut().get_mut(id).map_err(error)?;
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                let pose = &mut Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                // Keep the tail number in [0].x for the paint shader.
                pose[0][1] = seconds;
                pose[0][2] = f32::from(reduced);
                pose[1] = [info[30], info[19], wet, info[6]];
            }
        }
        Ok(())
    }

    pub fn animate(
        &mut self,
        gpu: &mut GpuApp,
        eye: V,
        dt: f64,
        info: &mut [f32],
        trails: &mut [f32],
        reduced: bool,
    ) -> Result<(), String> {
        let frame = self.pose;
        let ride = frame.ride();
        let p = frame.pilot;
        let rpm = frame.rpm();
        let rotor = ride.kind() == Kind::Helicopter;
        let deck = frame.deck;
        let speed = frame.velocity();
        let wind = airfield::Wind::at(frame.at.x as f32, -frame.at.z as f32, frame.at.y as f32);
        let airspeed = wind.airspeed(
            p,
            [
                frame.velocity.x as f32,
                -frame.velocity.z as f32,
                frame.velocity.y as f32,
            ],
        );
        let drive = rpm * if rotor { 36.8 } else { 231. };
        self.angle = (self.angle + dt * drive) % TAU;
        let contact = (frame.at.y - f64::from(deck)).max(0.);
        if !rotor {
            // Let the tyres spin down after rotation. The inboard flaps
            // schedule against speed, with a smaller takeoff detent.
            self.roll = if contact < 0.16 {
                speed
            } else {
                self.roll * (-dt * 0.49).exp()
            };
            for (angle, radius) in self.wheels.iter_mut().zip([0.322, 0.255]) {
                *angle = (*angle - dt * self.roll / radius) % TAU;
            }
            let lift = 1. - ramp(31., 42., f64::from(airspeed));
            let takeoff = ramp(0.18, 0.42, f64::from(p.power) / f64::from(FULL));
            let deflection =
                rpm * (0.205 * takeoff + (1. - takeoff) * 0.46 * ramp(7., 23., speed)) * lift;
            self.flaps += (deflection - self.flaps) * (1. - (-dt * 2.4).exp());
        }
        let strength = if p.phase == Phase::Wreck {
            1.
        } else if rotor {
            ramp(0.44, 0.98, rpm) * (1. - ramp(1., 12., contact))
        } else {
            let scrub = if islands::paved(frame.at.x as f32, -frame.at.z as f32) {
                0.145
            } else {
                1.
            };
            ramp(6., 22., speed) * (1. - ramp(0.2, 1.4, contact)) * scrub
        };
        let impact = self.impact.map_or([0., 0., 0., -1.], |hit| {
            [
                hit.at.x as f32,
                hit.at.y as f32,
                hit.at.z as f32,
                hit.seconds as f32,
            ]
        });
        info[..24].copy_from_slice(&[
            frame.at.x as f32,
            frame.at.y as f32,
            frame.at.z as f32,
            p.yaw,
            p.pitch,
            p.bank,
            rpm as f32,
            f32::from(p.power) / f32::from(FULL),
            speed as f32,
            frame.velocity.y as f32,
            deck,
            ride.door() as f32,
            self.angle as f32,
            strength as f32,
            p.phase as u8 as f32,
            if !rotor && p.phase == Phase::Running {
                self.gear.elapsed() as f32
            } else {
                f32::from(p.ticks) / 30.
            },
            f32::from(p.systems.drive) / f32::from(FULL),
            f32::from(p.systems.damage) / f32::from(FULL),
            f32::from(p.systems.impact) / f32::from(FULL),
            f32::from(p.systems.stall) / 127.,
            wind.east,
            -wind.north,
            airspeed,
            f32::from(p.systems.cut),
        ]);
        info[24..28].copy_from_slice(&impact);
        let dist = frame.at.distance(eye);
        let [bank, pitch] = frame.controls.to_array();
        // Trim and stick pressure load the spar. Attitude is a poor
        // proxy for load over the top of a loop or in a knife edge.
        let lift = ramp(0., 1.4, contact) * ramp(7., 22., f64::from(airspeed));
        let bend = lift * (0.073 * (ride.rotation * V::Y).y + 0.34 * pitch)
            - 0.028
            - 0.16 * f64::from(info[17]);
        let vapor = if rotor
            || reduced
            || !self.present()
            || !frame.in_air
            || p.phase != Phase::Running
            || dist > 230.
        {
            self.wake.clear();
            false
        } else {
            let humidity = airfield::Wind::rain(frame.at.x as f32, -frame.at.z as f32);
            let loading = frame.load() + 0.33 * bank.abs();
            let density = ramp(0.32, 0.93, loading)
                * ramp(29., 49., f64::from(airspeed))
                * (0.8 + 0.2 * f64::from(humidity));
            let aft = frame.at + ride.rotation * V::new(-0.48, 2.372 + bend, 0.);
            let span = ride.rotation * (V::Z * 5.43);
            self.wake.update(dt, aft, span, density);
            let start = (usize::from(self.slot) / 2 - 1) * vortex::WORDS;
            self.wake.write(&mut trails[start..start + vortex::WORDS])
        };
        info[28..].copy_from_slice(&[bank as f32, pitch as f32, bend as f32, f32::from(vapor)]);
        let root = gpu.scene_mut().get_mut(self.root).map_err(error)?;
        root.visible = self.present() && dist < 1750.;
        root.position = frame.at;
        root.quaternion = ride.rotation;
        let visible = root.visible;
        gpu.scene_mut().get_mut(self.spray).map_err(error)?.visible =
            visible && (vapor || strength > 0.002 || p.systems.damage > 0) && dist < 230.;
        if !visible {
            return Ok(());
        }
        let blur = drive > 16.;
        for &(part, id) in &self.nodes {
            let node = gpu.scene_mut().get_mut(id).map_err(error)?;
            node.visible = match part {
                Part::Disc => blur,
                Part::TailDisc => drive > 3.3,
                Part::Rotor => !blur,
                Part::TailRotor => drive <= 3.3,
                Part::Stick | Part::Collective | Part::Starter | Part::Interior => dist < 85.,
                _ => true,
            };
            if !node.visible {
                continue;
            }
            if !rotor && matches!(part, Part::Rotor | Part::Disc) {
                // The tips shear off when the failed nose strut drops
                // the spinner too low to clear the strip.
                let clipped = self.impact.is_some() && deck > islands::SEA + 0.08;
                let radius = if clipped { 0.69 } else { 1. };
                node.scale = V::new(1., radius, radius);
            }
            let q = match part {
                Part::Door | Part::DoorGlass => {
                    Q::from_rotation_y(aviation::boarding::SWING * ride.door())
                }
                Part::Rotor | Part::RotorHead if rotor => Q::from_rotation_y(self.angle),
                Part::Rotor => Q::from_rotation_x(self.angle),
                Part::Disc if !rotor => Q::IDENTITY,
                Part::TailRotor => Q::from_rotation_z(self.angle * 5.),
                Part::NoseWheel | Part::NoseFork => {
                    let steer = f64::from(p.turn).clamp(-0.6, 0.6) * (1. - ramp(3., 21., speed));
                    let spin = if part == Part::NoseWheel {
                        self.wheels[1]
                    } else {
                        0.
                    };
                    Q::from_rotation_y(steer) * Q::from_rotation_z(spin)
                }
                Part::MainLegs => {
                    node.scale.y = 1. - self.gear.stroke / (gear::MOUNT - gear::MAIN[1]);
                    Q::from_rotation_x(self.gear.axle_roll)
                }
                Part::MainGear => {
                    Q::from_rotation_x(self.gear.axle_roll) * Q::from_rotation_z(self.wheels[0])
                }
                Part::Flaps => Q::from_rotation_z(self.flaps),
                Part::Rudder => Q::from_rotation_y(-0.42 * f64::from(p.turn)),
                Part::PortAileron => Q::from_rotation_z(bank * 0.31),
                Part::StarboardAileron => Q::from_rotation_z(-bank * 0.31),
                Part::Elevator => Q::from_rotation_z(-pitch * 0.85),
                Part::Starter => Q::from_rotation_x(ride.ignition.angle),
                Part::Collective => Q::from_rotation_z(aviation::lever_angle(p.power)),
                Part::Stick => ride.stick,
                _ => continue,
            };
            let pivot = aviation::pivot(ride.kind(), part);
            node.position = pivot - q * (pivot * node.scale);
            match part {
                Part::MainLegs => {
                    let offset = V::Y * (gear::MOUNT - gear::MAIN[1] - self.gear.stroke);
                    node.position += q * offset - offset;
                }
                Part::MainGear => node.position += V::Y * self.gear.stroke,
                Part::NoseWheel | Part::NoseFork => node.position += V::Y * self.gear.nose,
                _ => {}
            }
            node.quaternion = q;
        }
        Ok(())
    }
}
