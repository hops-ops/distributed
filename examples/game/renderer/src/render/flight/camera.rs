//! The pilot's eye and the pursuit camera both follow the same filtered
//! rigid transform. The walk-up, climb, turn and settle form one camera move.
use super::*;

mod boom;

/// A single camera-space draw during rescue, after glass and particles.
pub(super) fn cover(gpu: &mut GpuApp) -> Result<Object3D, String> {
    use distributed_game_three::three_rs_wasm::geometry::PlaneGeometry;
    let mut material = MeshBasicMaterial::default();
    let props = &mut material.properties;
    props.color = Color::from_hex(0x070b10);
    props.transparent = true;
    props.depth_test = false;
    props.depth_write = false;
    props.fog = false;
    let id = gpu
        .spawn_with_material(
            gpu.camera_node(),
            Arc::new(PlaneGeometry::build(8., 2., 1, 1).map_err(error)?),
            Arc::new(Material::Basic(material)),
            Default::default(),
        )
        .map_err(error)?;
    let panel = gpu.scene_mut().get_mut(id).map_err(error)?;
    panel.position = -V::Z * 0.25;
    panel.render_order = 100;
    panel.frustum_culled = false;
    panel.cast_shadow = false;
    panel.receive_shadow = false;
    panel.visible = false;
    Ok(id)
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub follow: V,
    pub orbit: f64,
    pub pitch: f64,
    pub distance: f64,
    pub first: bool,
    pub rear: bool,
    pub blur: bool,
    pub look: f64,
    pub tilt: f64,
    pub reduced: bool,
}

#[derive(Default)]
pub(super) struct Rig {
    pursuit: aviation::attitude::Pursuit,
    last_look: Option<[f64; 2]>,
    manual: f64,
    rush: f64,
    clearance: f64,
    base: Option<View>,
    last_first: bool,
    last_rear: bool,
    change: bool,
    last_eye: Option<V>,
    last_rotation: Option<Q>,
    transition: f64,
    exit: bool,
    phase: f64,
    buffet: f64,
    extension: Option<f64>,
    acceleration: V,
    velocity: Option<V>,
}

fn camera_rotation(heading: f64, pitch: f64, roll: f64) -> Q {
    Q::from_rotation_y(heading - FRAC_PI_2) * Q::from_rotation_x(pitch) * Q::from_rotation_z(-roll)
}
fn toward(from: V, to: V) -> Q {
    let d = (to - from).normalize_or(V::X);
    camera_rotation((-d.z).atan2(d.x), d.y.clamp(-1., 1.).asin(), 0.)
}

impl Rig {
    pub fn transfer(&mut self, entering: bool) {
        self.change = true;
        self.exit = !entering;
        self.base = None;
        self.pursuit = Default::default();
        self.last_look = None;
        self.manual = 0.;
        self.rush = 0.;
        self.clearance = 0.;
        self.velocity = None;
        self.acceleration = V::ZERO;
        self.extension = None;
    }

    pub fn apply(
        &mut self,
        gpu: &mut GpuApp,
        seed: u32,
        v: View,
        fleet: &[Aircraft],
        own: Option<usize>,
        dt: f64,
    ) -> Result<(V, V, bool), String> {
        if v.first != self.last_first {
            self.base = Some(v);
            self.last_first = v.first;
            self.extension = None;
        }
        if v.rear != self.last_rear {
            self.last_rear = v.rear;
            self.extension = None;
            self.transition = 0.;
        }
        let craft = own.map(|i| fleet[i].pose);
        let reference = self.base.get_or_insert(v);
        // Let go of free look at speed and the camera returns to the
        // flight path. At rest the pilot can keep looking out a window.
        let current = if v.first {
            [v.look, v.tilt]
        } else {
            [v.orbit, v.pitch]
        };
        if self.last_look.replace(current) != Some(current) {
            self.manual = 1.36;
        } else {
            self.manual = (self.manual - dt).max(0.);
        }
        if let Some(craft) = craft.filter(|_| self.manual == 0. && !v.reduced) {
            let restore = (1. - (-dt * 2.9).exp()) * ramp(3., 11., craft.velocity.length());
            let delta = v.orbit - reference.orbit;
            reference.orbit += delta.sin().atan2(delta.cos()) * restore;
            reference.pitch += (v.pitch - reference.pitch) * restore;
            reference.look += (v.look - reference.look) * restore;
            reference.tilt += (v.tilt - reference.tilt) * restore;
        }
        // Keep the stick responsive coming back from a head stop.
        if v.first && craft.is_some() {
            reference.look = reference.look.clamp(v.look - 1.77, v.look + 1.77);
            reference.tilt = reference.tilt.clamp(v.tilt - 1.05, v.tilt + 1.01);
        }
        let base = *reference;
        let mut focus = v.follow;
        let mut target = focus;
        let (width, height) = gpu.size();
        let aspect = f64::from(width) / f64::from(height.max(1));
        let widen = (1.4 - aspect).max(0.) * 22.;
        let mut fov = if v.first { 75. } else { 60. };
        let mut cockpit = false;
        let floor =
            |at: V| f64::from(islands::terrain(seed, at.x as f32, -at.z as f32).max(islands::SEA));
        let orbit = |at: V, h: f64, p: f64, r: f64| {
            let (sin, cos) = h.sin_cos();
            let mut eye = at + V::new(-cos * p.cos(), p.sin(), sin * p.cos()) * r;
            eye.y = eye.y.max(floor(eye) + 0.40);
            eye
        };
        let (mut eye, mut rotation) = if let Some(craft) = craft {
            let ride = craft.ride();
            let frame = self
                .pursuit
                .track(ride.pilot, ride.rotation, craft.velocity, dt);
            let bank = -(ride.rotation * V::Z).y;
            let t = ride.progress;
            focus = craft.at + ride.rotation * V::new(-0.34, 1.38, 0.);
            let zoom = (v.distance / base.distance.max(1.)).clamp(0.64, 3.);
            let amount = ramp(0.634, 1., t);
            let engine = craft.rpm();
            let speed = craft.velocity.length();
            let rotor = ride.kind() == Kind::Helicopter;
            // Open the shot once on entry, before the tail sweeps
            // beneath the cabin. Hold that space through linked moves.
            let spinning = ride.pilot.surfaces.is_some();
            self.clearance =
                (self.clearance + dt * if spinning { 2.46 } else { -1.09 }).clamp(0., 1.);
            let accel = ramp(
                if rotor { 4. } else { 12. },
                if rotor { 33. } else { 63. },
                speed,
            );
            let dive = ramp(12., 59., -craft.velocity.y);
            let ground = 1. - ramp(6., 72., craft.at.y - f64::from(craft.deck));
            let rush = (0.88 + 0.12 * ground) * accel + 0.21 * dive;
            self.rush = if v.reduced {
                0.
            } else {
                self.rush + (rush - self.rush) * (1. - (-dt * 3.6).exp())
            };
            let vibration = if v.reduced {
                0.
            } else {
                engine * (1. - 0.50 * engine)
            };
            self.phase = (self.phase + dt * engine * if rotor { 36.8 } else { 83.1 }) % TAU;
            let systems = ride.pilot.systems;
            self.buffet = (self.buffet + dt * 28.) % (TAU * 10.);
            let sway = if v.reduced {
                0.
            } else {
                let stall = f64::from(systems.stall) / 127.;
                let contact = f64::from(systems.impact) / f64::from(airfield::FULL);
                let rattle = self.buffet.sin() + 0.41 * (self.buffet * 1.9).sin();
                vibration * (0.0035 * self.phase.sin() + 0.0012 * (self.phase * 3.).sin())
                    + 0.019 * stall * rattle
                    - contact * contact * (0.031 + 0.017 * rattle)
            };
            // Low-pass acceleration in the cabin frame. This is a small
            // compliant head movement, independent of camera look input.
            let delta = craft.velocity - self.velocity.unwrap_or(craft.velocity);
            self.velocity = Some(craft.velocity);
            let acceleration = if dt > 0. && !v.reduced {
                ride.rotation.inverse() * delta / dt
            } else {
                V::ZERO
            };
            self.acceleration = self.acceleration.lerp(acceleration, 1. - (-dt * 4.5).exp());
            let over_step = ramp(0.255, 0.61, t);
            let sill = if rotor { 0.184 } else { -0.145 };
            let board_at = craft.at
                + ride.rotation
                    * V::new(
                        sill + 0.217 * over_step,
                        1.133 + 0.091 * over_step,
                        1.102 - 0.376 * over_step,
                    );
            // Stay aft of the helicopter door, and ahead of the plane's
            // starboard wing strut so the step, rail and pilot stay in view.
            let offset = if rotor {
                -2.19 - 0.226 * over_step
            } else {
                0.638 - 1.183 * over_step
            };
            let board_eye =
                craft.at + ride.rotation * V::new(offset, 1.68, if rotor { 4.16 } else { 4.071 });
            let board_pitch = if rotor { 0.146 } else { 0.106 };
            if v.first && !v.rear {
                cockpit = t > 0.54;
                let (head, gaze, down) = ride.path().view();
                let seated = ramp(0.79, 1., t);
                fov = (if rotor { 84. } else { 86. }) + 9.5 * self.rush;
                // Follow the pilot's glance at the starter. Free look is
                // additive and motion reduction keeps the usual eyeline.
                let start = if v.reduced {
                    0.
                } else {
                    ride.ignition.reach * ramp(0.837, 0.993, t)
                };
                let look = gaze + (v.look - base.look) * seated + start * 0.316;
                // Lift and lean forward a little over the glare shield
                // when lining up the runway. Keep the pedals and map in
                // reach of look-down without cropping the sky at cruise.
                let scan = if rotor { 0. } else { ramp(9., 25., speed) };
                let pitch = down + (v.tilt - base.tilt) * seated
                    - if rotor { 0.048 } else { 0.077 } * seated
                    - 0.011 * scan
                    - 0.316 * start;
                let inertia = self.acceleration * (-0.046 / (17. + self.acceleration.length()));
                let neck = (Q::from_rotation_y(look) * V::X - V::X) * (0.061 * seated)
                    + V::new(-0.051, 0., -0.037) * seated
                    + V::new(0.023, 0.039, 0.) * scan
                    + V::new(0.067, -0.033, -0.061) * start;
                let eye = craft.at + ride.rotation * (head + neck + inertia + V::Y * sway);
                let lean = if v.reduced { 0. } else { 0.073 * bank };
                let orientation = ride.rotation * camera_rotation(look + lean, pitch, -lean);
                (eye, orientation)
            } else {
                let offset = if ride.kind() == Kind::Helicopter {
                    // A little shoulder room exposes the tail rotor in hover.
                    0.315 - 0.158 * ramp(1., 28., speed)
                } else if v.reduced {
                    0.
                } else {
                    // A shallow quarter view at altitude. Ease back onto
                    // the runway axis for the flare and ground roll.
                    0.196 * ramp(9., 49., craft.at.y - f64::from(craft.deck))
                };
                // Keep the airframe in sight as smoke crosses the tail.
                let slide = if ride.pilot.phase == Phase::Wreck && !v.reduced {
                    0.82 * ramp(0., 56., f64::from(ride.pilot.ticks))
                } else {
                    0.
                };
                // Hold to check behind. The view lives on the nose
                // without moving either the cockpit or orbit reference.
                let (angle, p) = if v.rear {
                    (std::f64::consts::PI - 0.108, 0.158)
                } else {
                    (
                        v.orbit - base.orbit + offset + slide,
                        (0.235 + v.pitch - base.pitch - 0.048 * self.rush).clamp(-0.26, 1.27),
                    )
                };
                // Widen the periphery without shrinking the aircraft into
                // a speck. Move closer to the tail as the lens opens.
                fov = if v.reduced {
                    54.
                } else {
                    50. + 19. * self.rush
                };
                let fit = if v.reduced {
                    1.
                } else {
                    ramp(0., 1., self.clearance).max(1. - ramp(0.82, 1.2, aspect))
                };
                let (centre, minimum) =
                    aviation::attitude::clearance(ride.kind(), aspect, fov + widen);
                focus = focus.lerp(craft.at + ride.rotation * centre, fit);
                let normal = (if rotor { 13.2 } else { 13.45 }) - 1.72 * self.rush;
                let r = (normal + (minimum - normal).max(0.) * fit) * zoom;
                let boom = frame * Q::from_rotation_y(angle) * Q::from_rotation_z(-p);
                let mut chase = focus - boom * V::X * r + V::Y * sway;
                chase.y = chase.y.max(floor(chase) + 0.40);
                let roll = if v.reduced {
                    0.
                } else if v.rear {
                    -0.16 * bank
                } else {
                    0.16 * bank
                };
                target = focus + frame * V::Y * ((0.67 + 0.59 * accel) * (1. - fit));
                let tail = frame
                    * toward(V::ZERO, frame.inverse() * (target - chase))
                    * Q::from_rotation_z(-roll);
                // The move to the tail describes an arc around the door.
                if t < 1. {
                    let a = board_eye - board_at;
                    let start = (-a.z).atan2(a.x) + std::f64::consts::PI;
                    let delta = f64::from(ride.pilot.yaw) + angle - start;
                    let yaw = start + delta.sin().atan2(delta.cos()) * amount;
                    let center = board_at.lerp(focus, amount);
                    let eye = orbit(
                        center,
                        yaw,
                        board_pitch + (p - board_pitch) * amount,
                        a.length() + (r - a.length()) * amount,
                    );
                    target = center + V::Y * 0.67 * amount;
                    let rotation = toward(eye, target);
                    (eye, rotation)
                } else {
                    (chase, tail)
                }
            }
        } else if v.first {
            (v.follow, camera_rotation(v.look, v.tilt, 0.))
        } else {
            focus += V::Y * 0.22;
            target = focus;
            let eye = orbit(focus, FRAC_PI_2 + v.orbit, v.pitch, v.distance);
            (eye, toward(eye, focus))
        };
        if !v.first || v.rear {
            let open = boom::fraction(seed, target, eye, fleet, own);
            let previous = self.extension.unwrap_or(open);
            let extend = (open - previous) * (-dt * 6.8).exp();
            let limit = open - extend.max(0.);
            self.extension = Some(limit);
            eye = target.lerp(eye, limit);
            eye.y = eye.y.max(floor(eye) + 0.27);
        }
        if self.change {
            self.transition = if self.exit { 0.46 } else { 0.36 };
            self.change = false;
        }
        if self.transition > 0. && !cockpit {
            self.transition = (self.transition - dt).max(0.);
            if let (Some(was), Some(facing)) = (self.last_eye, self.last_rotation) {
                let k = 1. - (-dt * 15.).exp();
                if was.distance(eye) < 28. {
                    eye = was.lerp(eye, k);
                    rotation = facing.slerp(rotation, k);
                }
            }
        }
        self.last_eye = Some(eye);
        self.last_rotation = Some(rotation);
        let id = gpu.camera_node();
        let node = gpu.scene_mut().get_mut(id).map_err(error)?;
        if let NodeKind::Camera(Camera::Perspective(c)) = &mut node.kind {
            c.near = if v.first && !v.rear && craft.is_some() {
                0.042
            } else if v.first && !v.rear {
                0.070
            } else {
                0.155
            };
            c.far = 7800.;
            c.aspect = aspect;
            c.fov = fov + widen;
        }
        node.position = eye;
        node.quaternion = rotation;
        Ok((focus, eye, cockpit))
    }
}
