//! Camera-independent discharge state. The channel vertices remain relative
//! to the strike's original observer, even when rooms have been rebased.
use super::Vector3;
use distributed_game_world::weather::{
    channel::{build_channel, ChannelError, Segment},
    storm::Strike,
};

pub const RECORD_BYTES: usize = 48;

pub struct Channel {
    pub source: Strike,
    pub anchor: Vector3,
    pub segments: Vec<Segment>,
}

impl Channel {
    pub fn new(source: Strike, observer: Vector3, seed: u32) -> Result<Self, ChannelError> {
        Ok(Self {
            source,
            anchor: Vector3::new(observer.x, 0., observer.z),
            // The atmospheric strike is far outside the streamed boroughs;
            // the reference world uses sea-level ground for these events.
            segments: build_channel(source, seed, 0.)?,
        })
    }

    pub fn offset(&self, origin: Vector3) -> Vector3 {
        self.anchor - origin
    }

    pub fn direction(&self, observer: Vector3) -> Vector3 {
        (self.anchor + self.source.cloud - observer).normalize_or_zero()
    }

    pub fn ground_from(&self, observer: Vector3) -> Vector3 {
        self.anchor + Vector3::new(self.source.ground.x, 0., self.source.ground.y)
            - Vector3::new(observer.x, 0., observer.z)
    }

    pub fn write(&self, bytes: &mut Vec<u8>) {
        bytes.clear();
        for segment in &self.segments {
            for value in [
                segment.a.x,
                segment.a.y,
                segment.a.z,
                segment.t0,
                segment.b.x,
                segment.b.y,
                segment.b.z,
                segment.t1,
                segment.power,
                f64::from(segment.level),
                0.,
                0.,
            ] {
                bytes.extend_from_slice(&(value as f32).to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strike() -> Strike {
        Strike {
            id: 6,
            time: 8.,
            cloud: Vector3::new(1100., 430., -530.),
            ground: [1000., -460.].into(),
            strength: 0.91,
        }
    }

    #[test]
    fn world_anchor_does_not_follow_camera_or_rebase() {
        let observer = Vector3::new(-72., 1.6, 118.);
        let old_origin = Vector3::new(-80., 0., 120.);
        let origin = Vector3::new(-40., 0., 160.);
        let c = Channel::new(strike(), observer, 71).unwrap();
        let a = c.segments[0].a;
        assert_eq!(
            a + c.offset(old_origin) + old_origin,
            a + c.offset(origin) + origin
        );
        let new_observer = observer + Vector3::new(8., 0., 11.);
        assert_ne!(c.direction(observer), c.direction(new_observer));
        assert_eq!(c.anchor, Vector3::new(observer.x, 0., observer.z));
        assert_eq!(c.ground_from(observer), Vector3::new(1000., 0., -460.));
        assert_eq!(c.ground_from(new_observer), Vector3::new(992., 0., -471.));
    }

    #[test]
    fn packed_branches_and_leader_times_match_the_shared_channel() {
        let c = Channel::new(strike(), Vector3::ZERO, 71).unwrap();
        let mut bytes = Vec::new();
        c.write(&mut bytes);
        assert_eq!(bytes.len(), c.segments.len() * RECORD_BYTES);
        assert!(c.segments.iter().any(|s| s.level > 1));
        assert_eq!(c.segments[0].t0, 0.);
        assert_eq!(
            c.segments
                .iter()
                .take_while(|s| s.level == 0)
                .last()
                .unwrap()
                .t1,
            1.
        );
        let decode =
            |index: usize| f32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap());
        assert_eq!(decode(0), c.source.cloud.x as f32);
        assert_eq!(decode(3), 0.);
        assert_eq!(decode(8), 1.);
        let copy = Channel::new(strike(), Vector3::ZERO, 71).unwrap();
        assert_eq!(c.segments, copy.segments);
    }
}
