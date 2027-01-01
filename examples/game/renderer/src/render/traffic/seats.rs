//! Assemble one chassis per vehicle, even if the observer sees an entering
//! passenger before the driver arrives on a neighbouring connection.
use super::*;
use crate::traffic::boarding::{Clock, Passage};
use game_sim::mobpit::street::{Boarding, Seat};

#[derive(Default)]
pub(super) struct Cabin {
    pub actors: [Option<usize>; 4],
    pub angles: [f32; 4],
    pub mine: bool,
    pub mask: u8,
    pub locals: u8,
    pub taxi: Option<game_sim::mobpit::street::taxi::Taxi>,
}

impl Cabin {
    pub fn lead(&self) -> usize {
        *self.actors.iter().flatten().next().unwrap()
    }
    pub fn driver(&self) -> bool {
        self.actors[0].is_some()
    }
}

fn same_car(a: &Drawn, b: &Drawn) -> bool {
    let x = (a.rx - b.rx) as f32 * ROOM_SIZE + a.x - b.x;
    let y = (a.ry - b.ry) as f32 * ROOM_SIZE + a.y - b.y;
    Drive(a.drive).id() == Drive(b.drive).id() && x * x + y * y + (a.z - b.z).powi(2) < 16.
}

struct Vacated {
    rx: i32,
    ry: i32,
    car: Vehicle,
    life: f64,
}

#[derive(Default)]
pub(super) struct Seating {
    clocks: HashMap<Key, Clock>,
    serial: u32,
    leaving: HashMap<Key, Vacated>,
    pub local: Option<Passage>,
    pub nearby: u8,
    pub in_use: bool,
}

impl Seating {
    pub fn group(&mut self, drawn: &mut [Drawn], dt: f64) -> Vec<Cabin> {
        self.local = None;
        self.nearby = 0;
        self.in_use = false;
        let mut groups: Vec<Cabin> = Vec::new();
        let mut present = HashSet::new();
        for i in 0..drawn.len() {
            let e = &drawn[i];
            let drive = Drive(e.drive);
            let Some(kind) = drive.kind() else { continue };
            if (e.kind != ActorKind::Player && e.kind != ActorKind::Resident) || e.dead {
                continue;
            }
            let seat = Seat::of(e.travel);
            let key = if e.mine {
                Key::Local
            } else {
                Key::Driver(e.k.clone())
            };
            if !present.insert(key.clone()) {
                continue;
            }
            let group = groups
                .iter()
                .position(|c| same_car(&drawn[c.lead()], e))
                .unwrap_or_else(|| {
                    groups.push(Cabin::default());
                    groups.len() - 1
                });
            let cabin = &mut groups[group];
            cabin.actors[seat.index()] = Some(i);
            cabin.mask |= seat.mask();
            cabin.locals |= e.locals;
            cabin.mine |= e.mine;
            let [cd, buf] = e.approach.to_le_bytes();
            let b = Boarding::read(e.dash, cd, buf);
            let pose = self.clocks.entry(key.clone()).or_default().sample(
                drive.id(),
                kind,
                seat,
                b,
                dt,
                &mut self.serial,
            );
            let angle = &mut cabin.angles[pose.door.index()];
            *angle = angle.max(pose.angle as f32);
            if e.mine {
                self.local = Some(pose);
            }
            let e = &mut drawn[i];
            if !seat.passenger() && pose.exiting {
                // Position blends onto the pavement before the discrete
                // drive flag clears. The chassis stays where the door
                // started opening, even during that last interpolated tick.
                let stop = self.leaving.entry(key).or_insert_with(|| Vacated {
                    rx: e.rx,
                    ry: e.ry,
                    life: 1.5,
                    car: Vehicle {
                        taxi: None,
                        x: e.x,
                        y: e.y,
                        z: e.z,
                        drive: Drive::new(drive.id(), drive.yaw(), 0.),
                        dents: e.dents,
                        locals: e.locals,
                    },
                });
                stop.life = 1.5;
                stop.car.dents = e.dents;
                e.x = stop.car.x + (stop.rx - e.rx) as f32 * ROOM_SIZE;
                e.y = stop.car.y + (stop.ry - e.ry) as f32 * ROOM_SIZE;
                e.z = stop.car.z;
            } else {
                self.leaving.remove(&key);
            }
            e.passage = Some(pose);
            // The packed movement channel belongs to the boarding motion,
            // not to melee, sprint dust or the regular ankle solver.
            e.dash = 0;
        }
        self.clocks.retain(|k, _| present.contains(k));
        groups
    }

    pub fn hear(&self, f: &Frame, drawn: &[Drawn], audio: &mut acoustics::Acoustics, eye: Vector3) {
        let Some(kind) = f.drive.kind() else { return };
        for &actor in f.cabin.actors.iter().flatten() {
            let e = &drawn[actor];
            let key = if e.mine {
                Key::Local
            } else {
                Key::Driver(e.k.clone())
            };
            if let Some((id, open)) = self.clocks.get(&key).and_then(Clock::cue) {
                let handle = e.passage.unwrap().handle(kind, false);
                let at = f.at
                    + Quaternion::from_rotation_y(f64::from(f.drive.yaw()))
                        * Vector3::from_array(handle);
                audio.car_door(id, open, at - eye);
            }
        }
    }

    /// Predicted dismount can lead the independently replicated parking
    /// patch. Keep the actual car at its last stop until the bay is drawn.
    /// No fabricated collision or new ownership, and no echo on re-entry.
    pub fn bridge(&mut self, frames: &mut Vec<Frame>, rx: i32, ry: i32, dt: f64, pending_exit: u8) {
        self.leaving.retain(|key, last| {
            let v = last.car;
            let at = Vector3::new(
                f64::from(last.rx - rx) * 40. + f64::from(v.x),
                f64::from(v.z) + 0.018,
                -f64::from(last.ry - ry) * 40. - f64::from(v.y),
            );
            // Only start the replication grace period after the authoritative
            // driver has released this car. The parking or re-entry frame
            // below always wins, even during a long interruption.
            if *key != Key::Local || pending_exit != v.drive.id() {
                last.life -= dt;
            }
            if last.life <= 0. || (last.rx - rx).abs().max((last.ry - ry).abs()) > 1 {
                return false;
            }
            if let Some(f) = frames
                .iter()
                .find(|f| f.drive.id() == v.drive.id() && f.at.distance(at) < 2.6)
            {
                return &f.key == key && f.driver;
            }
            frames.push(Frame::parked(key.clone(), v, at, false));
            true
        });
    }

    pub fn prompt(
        &mut self,
        local: &Drawn,
        frames: &[Frame],
        rx: i32,
        ry: i32,
    ) -> Option<&'static str> {
        let feet = PitState {
            x: (local.rx - rx) as f32 * ROOM_SIZE + local.x,
            y: (local.ry - ry) as f32 * ROOM_SIZE + local.y,
            z: local.z,
            air: u8::from(local.airborne),
            travel: local.travel,
            ..Default::default()
        };
        let (v, cabin) = frames
            .iter()
            .filter(|f| f.cabin.mask != 0 && f.vx.hypot(f.vy) <= game_sim::mobpit::street::STOP)
            .find_map(|f| {
                let v = Vehicle {
                    taxi: f.cabin.taxi,
                    x: f.at.x as f32,
                    y: -f.at.z as f32,
                    z: f.at.y as f32,
                    drive: f.drive,
                    dents: f.dents,
                    locals: f.cabin.locals,
                };
                (v.drive.kind()?.enclosed() && v.reachable(feet)).then_some((v, &f.cabin))
            })?;
        self.nearby = cabin.mask;
        self.in_use = cabin.driver();
        Some(if v.taxi.is_some() {
            "Taxi"
        } else {
            v.drive.kind()?.name()
        })
    }
}

/// A resident and their seat share the vehicle transformation. Never add
/// a second body for a seat already occupied by a replicated actor. This
/// covers both ends of an exit while parking and actors arrive separately.
pub(super) fn residents(
    frames: &mut [Frame],
    drawn: &mut Vec<Drawn>,
    seed: u32,
    (rx, ry): (i32, i32),
    eye: Vector3,
) {
    use game_sim::mobpit::street::{crowd, WHEELS};
    for e in drawn
        .iter_mut()
        .filter(|e| e.kind == ActorKind::Resident && e.tumble > 0.)
    {
        let q = Quaternion::from_rotation_y(f64::from(e.face));
        e.tilt =
            Some(q * Quaternion::from_rotation_z(-1.405 * f64::from(e.tumble)) * q.conjugate());
        e.z += 0.12 * e.tumble;
    }
    for f in frames {
        if f.cabin.locals == 0 || f.at.distance(eye) > 24. {
            continue;
        }
        for seat in Seat::ALL {
            if f.cabin.locals & seat.mask() == 0 || f.cabin.mask & seat.mask() != 0 {
                continue;
            }
            let handle = seat.handle(f.drive);
            let key = format!("rider/{handle}");
            if drawn.iter().any(|e| e.k == key) {
                continue;
            }
            let person = crowd::passenger(seed, handle);
            f.cabin.actors[seat.index()] = Some(drawn.len());
            f.cabin.mask |= seat.mask();
            drawn.push(Drawn {
                k: key,
                kind: ActorKind::Resident,
                avatar: (person.look & 1) as u8,
                look: Some(person.look),
                gear: Some(person.gear),
                physique: person.physique,
                hp: 100.,
                rx,
                ry,
                x: f.at.x as f32,
                y: -f.at.z as f32,
                z: f.at.y as f32,
                travel: WHEELS | seat.bits(),
                face: f.drive.yaw(),
                drive: f.drive.0,
                dents: f.dents,
                passage: Some(Passage::seated(seat)),
                ..Default::default()
            });
        }
    }
}

/// Match a two-handed pull to the actual occupant. A bystander beside a
/// second door cannot take the place of the player who pressed the chord.
pub(super) fn pulling(f: &Frame, drawn: &mut [Drawn], rx: i32, ry: i32) {
    let Some(kind) = f.drive.kind() else { return };
    for &i in f.cabin.actors.iter().flatten() {
        let Some(p) = drawn[i].passage.filter(|p| p.pulled) else {
            continue;
        };
        let rot = Quaternion::from_rotation_y(f64::from(f.drive.yaw()));
        let (hip, _, _) = p.pelvis(kind, 1.);
        let shoulder =
            Vector3::from_array(hip) + Vector3::new(0.1, 0.375, f64::from(p.door.side()) * 0.145);
        let handle = Vector3::from_array(p.handle(kind, false));
        let latch = handle.lerp(shoulder, 1. - ease(0.71, 0.857, p.t));
        let catch = f.at + rot * latch;
        let door = f.at + rot * Vector3::new(f64::from(p.door.doorway(kind)), 0.91, 0.);
        let Some(actor) = drawn.iter_mut().find(|e| {
            e.kind == ActorKind::Player
                && !e.dead
                && e.drive == 0
                && e.pulling == p.seat.handle(f.drive)
        }) else {
            continue;
        };
        let origin = Vector3::new(
            f64::from(actor.rx - rx) * 40. + f64::from(actor.x),
            f64::from(actor.z),
            -f64::from(actor.ry - ry) * 40. - f64::from(actor.y),
        );
        if origin.distance(door) > 3.55 {
            continue;
        }
        let dir = door - origin;
        let heading = (-dir.z).atan2(dir.x);
        let delta = catch - origin;
        let (v, u) = heading.sin_cos();
        actor.face = heading as f32;
        actor.reach = Some(crate::traffic::boarding::Reach {
            t: p.t,
            side: f64::from(p.door.side()),
            point: [
                -delta.x * v - delta.z * u,
                delta.y,
                delta.x * u - delta.z * v,
            ],
        });
    }
}

impl Frame {
    pub fn parked(key: Key, v: Vehicle, at: Vector3, loose: bool) -> Self {
        Self {
            key,
            cabin: Cabin {
                locals: v.locals,
                taxi: v.taxi,
                ..Default::default()
            },
            tilt: Quaternion::IDENTITY,
            travel: [0.; 4],
            throttle: 0.,
            hand: false,
            dents: v.dents,
            loose,
            depth: 0.,
            marks: false,
            surface: tyres::Surface::default(),
            drive: v.drive,
            at,
            driver: false,
            mine: false,
            vx: 0.,
            vy: 0.,
        }
    }
}
