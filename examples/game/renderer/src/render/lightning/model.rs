//! Camera-independent discharge state. The channel vertices remain relative
//! to the strike's original observer, even when rooms have been rebased.
use super::Vector3;
use distributed_game_world::weather::{
    channel::{
        build_channel, build_strike, ChannelError, Segment, StrikeGeometry, MAX_CHANNEL_SEGMENTS,
    },
    storm::Strike,
};

pub const RECORD_BYTES: usize = 48;

pub struct Channel {
    pub source: Strike,
    pub anchor: Vector3,
    pub segments: Vec<Segment>,
    ground_y: f64,
    pub directed: bool,
}

impl Channel {
    pub fn new(source: Strike, observer: Vector3, seed: u32) -> Result<Self, ChannelError> {
        Ok(Self {
            source,
            anchor: Vector3::new(observer.x, 0., observer.z),
            // The atmospheric strike is far outside the streamed boroughs;
            // the reference world uses sea-level ground for these events.
            segments: build_channel(source, seed, 0.)?,
            ground_y: 0.,
            directed: false,
        })
    }

    /// Anchor at the exact server contact so f32 ribbon positions stay small
    /// even in signed rooms far from the pit's original centre.
    pub fn directed(mut source: Strike, ground_y: f64, seed: u32) -> Result<Self, ChannelError> {
        let anchor = Vector3::new(source.ground.x, 0., source.ground.y);
        source.cloud -= anchor;
        source.ground = [0., 0.].into();
        let channel = build_strike(
            &StrikeGeometry {
                start: source.cloud,
                end: Vector3::new(0., ground_y, 0.),
                seed: seed ^ source.id,
                ground: true,
                sway: 0.09,
                ..StrikeGeometry::default()
            },
            None,
        )?;
        let segments = channel
            .paths
            .iter()
            .flat_map(|path| {
                path.points.windows(2).enumerate().map(|(i, pair)| Segment {
                    a: pair[0],
                    b: pair[1],
                    level: path.level,
                    power: path.power[i],
                    t0: path.times[i],
                    t1: path.times[i + 1],
                })
            })
            .take(MAX_CHANNEL_SEGMENTS)
            .collect();
        Ok(Self {
            source,
            anchor,
            segments,
            ground_y,
            directed: true,
        })
    }
    /// Directed geometry is seeded by the strike identifier and endpoints,
    /// rather than the observer clock. A slight clock correction must not
    /// rebuild the same channel, but an equally timed strike in another
    /// room must replace it.
    pub fn matches(&self, source: Strike, directed_ground: Option<f64>) -> bool {
        if self.source.id != source.id {
            return false;
        }
        match directed_ground {
            Some(y) => {
                self.directed
                    && self.anchor.x == source.ground.x
                    && self.anchor.z == source.ground.y
                    && self.ground_y == y
                    && self.source.cloud + self.anchor == source.cloud
            }
            None => !self.directed && self.source.time == source.time,
        }
    }

    pub fn offset(&self, origin: Vector3) -> Vector3 {
        self.anchor - origin
    }

    pub fn direction(&self, observer: Vector3) -> Vector3 {
        (self.anchor + self.source.cloud - observer).normalize_or_zero()
    }

    pub fn ground_from(&self, observer: Vector3) -> Vector3 {
        self.anchor + Vector3::new(self.source.ground.x, self.ground_y, self.source.ground.y)
            - Vector3::new(
                observer.x,
                if self.directed { observer.y } else { 0. },
                observer.z,
            )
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
    fn directed_cache_follows_endpoint_changes_without_clock_jitter() {
        let source = Strike {
            id: 42,
            time: 27.,
            cloud: Vector3::new(-46., 60., 84.),
            ground: [-32., 72.].into(),
            strength: 1.,
        };
        let channel = Channel::directed(source, 0.8, 79).unwrap();
        let drifted = Strike {
            time: 27.002,
            ..source
        };
        assert!(channel.matches(drifted, Some(0.8)));
        let next_room = Strike {
            ground: [8., 72.].into(),
            ..source
        };
        assert!(!channel.matches(next_room, Some(0.8)));
        assert!(!channel.matches(source, Some(0.81)));
    }

    #[test]
    fn directed_channel_reaches_exact_elevated_world_target_across_rebases() {
        let source = Strike {
            id: 71,
            time: 9.2,
            cloud: Vector3::new(-4075., 73., 860.),
            ground: [-4060., 865.].into(),
            strength: 0.97,
        };
        let target = Vector3::new(-4060., 4.8, 865.);
        let c = Channel::directed(source, target.y, 79).unwrap();
        let last = c
            .segments
            .iter()
            .take_while(|segment| segment.level == 0)
            .last()
            .unwrap();
        assert_eq!(c.segments[0].a + c.anchor, source.cloud);
        assert_eq!(last.b + c.anchor, target);
        assert_eq!(last.t1, 1.);
        for origin in [
            Vector3::new(-4080., 0., 840.),
            Vector3::new(-4040., 0., 880.),
        ] {
            assert_eq!(last.b + c.offset(origin) + origin, target);
        }
        assert!(c.segments.iter().any(|segment| segment.level > 0));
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
