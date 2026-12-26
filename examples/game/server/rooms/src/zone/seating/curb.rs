//! A resident costs one bit while seated. Only a person stepping out needs
//! an independent position. Keep the same appearance and physical body
//! through the door, onto the pavement and in subsequent traffic.
use super::*;
use rooms::street::{
    crowd,
    incident::{self, Incident},
};

#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "rider", id = 8)]
pub struct RiderView {
    #[field_type(rooms::POS)]
    pub x: f32,
    #[field_type(rooms::POS)]
    pub y: f32,
    pub z: f32,
    #[field_type(movement::VEL)]
    pub vx: f32,
    #[field_type(movement::VEL)]
    pub vy: f32,
    #[angle(bits = 8)]
    pub face: f32,
    pub handle: u16,
    pub drive: u32,
    pub dents: u32,
    pub dash: u8,
    pub approach: u16,
    pub look: u32,
    pub gear: u32,
    pub physique: u32,
    pub tumble: u8,
}

pub(in crate::zone) struct Rider {
    pub state: MoveState,
    pub handle: u16,
    pub hit: Option<Incident>,
    look: crowd::Person,
    face: f32,
    tumble: u8,
    wait: u64,
    goal: [f32; 2],
}

impl Rider {
    pub fn new(state: MoveState, tick: u64, seed: u32) -> Self {
        let drive = Drive(state.drive);
        let seat = Seat::of(state.travel);
        let handle = seat.handle(drive);
        let axis = drive.axis();
        Self {
            handle,
            state,
            look: crowd::passenger(seed, handle),
            hit: None,
            face: drive.yaw(),
            tumble: 0,
            wait: tick + u64::from(state.dash & 63) + 12,
            // Walk away along the vehicle, instead of through an open door.
            goal: axis.map(|v| v * if seat.rear() { -1. } else { 1. }),
        }
    }

    pub fn replicate(&self, out: &mut WorldView) {
        let s = self.state;
        out.add(
            0x10000 + u32::from(self.handle),
            &RiderView {
                x: s.x,
                y: s.y,
                z: s.z,
                vx: s.vx,
                vy: s.vy,
                face: self.face,
                handle: self.handle,
                drive: s.drive,
                dents: s.dents,
                dash: s.dash,
                approach: u16::from_le_bytes([s.cd, s.buf]),
                look: self.look.look,
                gear: self.look.gear,
                physique: self.look.physique,
                tumble: self.tumble,
            },
        );
    }

    fn walk(&mut self, movement: &RoomMovement, tick: u64, now: f64) {
        if let Some(hit) = self.hit {
            if now - hit.time <= incident::REST {
                let end = [hit.at[0] + hit.way[0], hit.at[1] + hit.way[1]];
                let ([x, y, z], roll) = hit.tumble(now, end);
                self.state = MoveState {
                    x,
                    y,
                    z,
                    ..Default::default()
                };
                self.tumble = (roll * 255.) as u8;
                self.face = hit.way[1].atan2(hit.way[0]);
                return;
            }
            self.hit = None;
            self.tumble = 0;
            self.wait = tick + 7;
        }
        if tick < self.wait {
            return;
        }
        let [u, v] = self.goal;
        let start = self.state;
        let step = movement.step(
            start,
            PitInput {
                mx: (u * 33.) as i8,
                my: (v * 33.) as i8,
                ..Default::default()
            },
        );
        let dx = step.x - start.x;
        let dy = step.y - start.y;
        let blocked = step.x.abs().max(step.y.abs()) > 19.4 || dx * u + dy * v < 0.001;
        if blocked {
            // Walk around a lamp or building. Stay on this room's pavement.
            self.goal = if self.handle & 1 == 0 {
                [v, -u]
            } else {
                [-v, u]
            };
            self.state.vx = 0.;
            self.state.vy = 0.;
            self.wait = tick + 5;
        } else {
            self.state = step;
            self.face = dy.atan2(dx);
        }
    }
}

impl MobPit {
    pub(in crate::zone) fn step_riders(&mut self, ctx: &Ctx<'_, Self>) {
        self.street.alighting.retain_mut(|r| {
            let Some(car) = Vehicle::under(r.state) else {
                r.state.ambient = self.landscape.ambient(r.state);
                r.walk(&self.movement, ctx.tick(), ctx.unix_ms() as f64 * 0.001);
                return true;
            };
            let seat = Seat::of(r.state.travel);
            let driver = self
                .players
                .values_mut()
                .find(|p| !p.leaving && Vehicle::of(p.state).is_some_and(|v| v.same_spot(car)));
            let next = self.movement.step(r.state, PitInput::default());
            // A wall may have come down across both doors after the pull.
            // In that case leave the resident in the original seat.
            if next.drive != 0 && next.dash == 0 {
                return false;
            }
            if next.drive == 0 {
                if let Some(driver) = driver {
                    driver.locals &= !seat.mask();
                } else {
                    self.movement.unseat(car, seat);
                }
                r.face = (car.y - next.y).atan2(car.x - next.x);
            }
            r.state = next;
            true
        });
    }
}
