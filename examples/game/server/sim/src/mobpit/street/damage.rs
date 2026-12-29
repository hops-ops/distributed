//! Eight sectors in body space. Each notch represents another crease;
//! the first two are paint transfer and scratches. Corner hits also
//! buckle the adjacent panel. Wear is part of the car, not its driver.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panels(pub u32);

impl Panels {
    /// Front, front left, left door, rear left, tail, rear right, right
    /// door, front right. The same order is used to deform the body shell.
    pub fn grade(self, sector: usize) -> u8 {
        ((self.0 >> (4 * (sector % 8))) & 15) as u8
    }
    fn add(&mut self, sector: usize, damage: u8) {
        let i = 4 * (sector % 8);
        let grade = (self.grade(sector) + damage).min(15);
        self.0 = (self.0 & !(15 << i)) | (u32::from(grade) << i);
    }
    pub fn engine(self) -> f32 {
        let front = self
            .grade(0)
            .max(self.grade(1).max(self.grade(7)).saturating_sub(3));
        f32::from(front.saturating_sub(5)) * 0.1
    }
    /// Severe corner damage reaches a tyre. Front left and right, then
    /// rear left and right, matching the four contact patches in the rig.
    pub fn tyres(self) -> [f32; 4] {
        [1, 7, 3, 5].map(|i| f32::from(self.grade(i).saturating_sub(8)) / 7.)
    }

    pub fn alignment(self) -> f32 {
        let bent = |i| f32::from(self.grade(i).saturating_sub(8));
        (bent(1) - bent(7)) * 0.006
    }
    pub fn worst(self) -> u8 {
        (0..8).map(|i| self.grade(i)).max().unwrap_or(0)
    }
}

impl Vehicle {
    pub fn damage(self, at: [f32; 3], speed: f32, travel: f32) -> u32 {
        let s = self.drive.kind().unwrap().chassis();
        let [u, w] = self.drive.axis();
        let [x, y] = [at[0] - self.x, at[1] - self.y];
        let forward = (x * u + y * w) / s.half;
        let left = (y * u - x * w) / s.width;
        let sector = (libm::atan2f(left, forward) * 8. / TAU).round() as i32;
        let sector = sector.rem_euclid(8) as usize;
        let mut panels = Panels(self.dents);
        let force = if speed >= 1.45 {
            (speed * speed * 0.074).round().clamp(1., 13.) as u8
        } else if travel > 2.8 && panels.grade(sector) < 2 {
            1
        } else {
            0
        };
        if force > 0 {
            panels.add(sector, force);
            if force >= 7 {
                panels.add(sector + 7, force / 3);
                panels.add(sector + 1, force / 3);
            }
        }
        panels.0
    }
}

impl RoomMovement {
    /// A strike ends on the same rounded hull used for walking and
    /// vehicle sweeps. Damage does not change its collider footprint.
    pub fn strike_parked(&mut self, at: [f32; 3], force: u8) -> Option<[f32; 2]> {
        let [x, y, z] = at;
        let vehicle = self.parking.0.iter_mut().find(|v| {
            let top = v.z + v.drive.kind().unwrap().chassis().height;
            z >= v.z - 0.025 && z <= top + 0.025 && v.nearest(x, y) < 0.035
        })?;
        let speed = match force {
            0 => return None,
            1 => 3.6,
            2 => 5.2,
            _ => 6.4,
        };
        vehicle.dents = vehicle.damage(at, speed, speed);
        vehicle.end_service();
        let length = length(vehicle.x - x, vehicle.y - y).max(0.01);
        Some([(vehicle.x - x) / length, (vehicle.y - y) / length])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratches_are_local_and_severe_impacts_buckle_adjacent_panels() {
        let mut car = Vehicle {
            taxi: None,
            drive: Drive::new(1, FRAC_PI_2, 0.),
            x: 0.,
            y: 0.,
            z: 0.,
            locals: 0,
            dents: 0,
        };
        car.dents = car.damage([-0.9, 0., 0.6], 0.12, 12.);
        assert_eq!(Panels(car.dents).grade(2), 1);
        assert_eq!(Panels(car.dents).engine(), 0.);
        car.dents = car.damage([0., -2., 0.6], 9., 9.);
        assert_eq!(Panels(car.dents).grade(4), 6);
        assert_eq!(Panels(car.dents).grade(0), 0);
        car.dents = car.damage([0., 2.15, 0.6], 14., 14.);
        assert_eq!(Panels(car.dents).grade(1), 4);
        assert_eq!(Panels(car.dents).grade(2), 1);
        assert!(Panels(car.dents).engine() > 0.7);
        let state = PitState {
            drive: car.drive.0,
            dents: car.dents,
            ..Default::default()
        };
        let mut parked = Parking::default();
        parked.put(state, 0);
        let ctx = PitRoomContext {
            seed: 7,
            x: 21,
            y: -58,
        };
        let parked = Parking::read(&ctx, &parked.pack());
        assert_eq!(parked.0, [car]);
    }
}
