//! Workshop observations and exact hammer schedule crossings. The renderer
//! may remount, a view may disappear, and observations may rewind slightly;
//! none can replay an already consumed hammer strike.
use distributed_game_world::{
    combustion::STRIKES,
    sound::{FireSource, ForgeAudio, Soundscape},
};

#[derive(Clone, Copy)]
struct Track {
    id: u32,
    stage: u8,
    cycle: f32,
    high: f32,
    seen: u64,
}

pub(super) struct ForgeMixer {
    tracks: [Option<Track>; 8],
    sequence: u64,
}

impl ForgeMixer {
    pub const fn new() -> Self {
        Self {
            tracks: [None; 8],
            sequence: 0,
        }
    }

    /// Return a mask of fresh authored impacts. A later observer skips
    /// historical strikes. A small rollback retains the prior high water
    /// mark. The modulo stage timestamp detects genuinely new cycles.
    fn strikes(&mut self, input: ForgeAudio) -> u8 {
        let found = self
            .tracks
            .iter()
            .position(|t| t.is_some_and(|t| t.id == input.id));
        let index = found
            .or_else(|| self.tracks.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                self.tracks
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, t)| t.map_or(0, |t| t.seen))
                    .map_or(0, |(i, _)| i)
            });
        let previous = self.tracks[index];
        let same = previous.is_some_and(|track| {
            track.id == input.id
                && track.stage == input.stage
                && ((track.cycle - input.cycle + 32768.).rem_euclid(65536.) - 32768.).abs() < 3.
        });
        let high = if same {
            previous.map_or(input.elapsed, |t| t.high.max(input.elapsed))
        } else {
            input.elapsed
        };
        let old = if same {
            previous.map_or(high, |t| t.high)
        } else {
            high
        };
        self.tracks[index] = Some(Track {
            id: input.id,
            stage: input.stage,
            cycle: if same {
                previous.unwrap().cycle
            } else {
                input.cycle
            },
            high,
            seen: self.sequence,
        });
        if input.stage != 3 || !same || input.elapsed <= old {
            return 0;
        }
        STRIKES.iter().enumerate().fold(0, |mask, (i, strike)| {
            let at = strike[0] as f32;
            // Never burst a backlog after slow or suspended presentation.
            if at > old && at <= input.elapsed && input.elapsed - at <= 0.30 {
                mask | (1 << i)
            } else {
                mask
            }
        })
    }

    pub fn update(
        &mut self,
        synth: &mut Soundscape,
        frames: &[ForgeAudio],
        sources: &mut [FireSource],
        count: &mut usize,
        wind: f32,
    ) {
        self.sequence = self.sequence.wrapping_add(1);
        if frames
            .iter()
            .any(|frame| (1..=3).contains(&frame.stage) && frame.id != 0)
        {
            synth.prepare_hammer();
        }
        for &frame in frames {
            if frame.id == 0 || frame.stage == 0 || frame.stage > 5 {
                continue;
            }
            if let Some(source) = frame.source(wind) {
                if *count < sources.len() && !sources[..*count].iter().any(|s| s.id == source.id) {
                    sources[*count] = source;
                    *count += 1;
                }
            }
            let hits = self.strikes(frame);
            if frame.distance < 48. {
                for i in 0..STRIKES.len() {
                    if hits & (1 << i) != 0 {
                        synth.hammer(i, frame.distance, frame.pan);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(elapsed: f32) -> ForgeAudio {
        ForgeAudio {
            id: 73,
            stage: 3,
            cycle: 300.,
            elapsed,
            ..Default::default()
        }
    }
    #[test]
    fn a_hammer_is_only_played_on_fresh_schedule_crossing() {
        let mut track = ForgeMixer::new();
        assert_eq!(track.strikes(frame(0.)), 0);
        assert_eq!(track.strikes(frame(0.5)), 0);
        assert_eq!(track.strikes(frame(0.6)), 1);
        assert_eq!(track.strikes(frame(0.6)), 0);
        assert_eq!(track.strikes(frame(0.45)), 0);
        assert_eq!(track.strikes(frame(0.65)), 0);
        assert_eq!(track.strikes(frame(1.77)), 2);
        assert_eq!(track.strikes(frame(3.3)), 0, "historical strike skipped");
        assert_eq!(track.strikes(frame(4.0)), 8);
        // A renderer remount may change the estimated cycle start slightly.
        assert_eq!(
            track.strikes(ForgeAudio {
                cycle: 301.,
                ..frame(3.8)
            }),
            0
        );
        assert_eq!(
            track.strikes(ForgeAudio {
                cycle: 301.,
                ..frame(4.15)
            }),
            0
        );
        let next = ForgeAudio {
            cycle: 326.,
            ..frame(0.1)
        };
        assert_eq!(track.strikes(next), 0);
        assert_eq!(
            track.strikes(ForgeAudio {
                elapsed: 0.58,
                ..next
            }),
            1
        );
        // A fresh listener entering a late forging phase doesn't hear past hits.
        let mut fresh = ForgeMixer::new();
        assert_eq!(fresh.strikes(frame(6.6)), 0);
        assert_eq!(fresh.strikes(frame(7.25)), 1 << 6);
    }

    #[test]
    fn workshop_profiles_follow_active_intervals_and_idle_is_quiet() {
        use distributed_game_world::sound::FireProfile;
        let sample = |stage, elapsed| {
            ForgeAudio {
                id: 1,
                stage,
                elapsed,
                heat: 0.8,
                liquid: 0.5,
                ..Default::default()
            }
            .source(0.2)
        };
        assert!(sample(0, 0.).is_none());
        for (stage, elapsed, profile) in [
            (1, 1., FireProfile::Smelt),
            (2, 1., FireProfile::Pour),
            (3, 1., FireProfile::Forge),
            (4, 1., FireProfile::Arc),
            (5, 1., FireProfile::Methalox),
        ] {
            assert_eq!(sample(stage, elapsed).unwrap().profile, profile);
        }
        for (stage, end) in [(2, 3.4), (3, 10.), (4, 4.6), (5, 8.1)] {
            assert!(sample(stage, end).is_none());
        }
    }
}
