//! An adjacent mesh can outlive its interest subscription. Between packets
//! age the last observation with the same bounded recovery as a sleeping
//! authority. A fresh observation always replaces this visual estimate.
use distributed_game_world::ecology::woodland::Scar;
use game_sim::mobpit::living::{Workshop, CRACK_SECONDS, FRUIT_TIME, REGROW};

#[derive(Clone)]
pub(crate) struct Snapshot {
    pub epoch: u32,
    pub cracks: u64,
    pub forge: Workshop,
    pub crops: [f32; 4],
    pub trees: String,
}

impl Snapshot {
    pub fn transient(&self) -> bool {
        self.cracks != 0 || self.forge.stage != 0 || self.crops != [1.; 4] || !self.trees.is_empty()
    }

    pub fn at(&self, now: u32) -> Option<Self> {
        let elapsed = now.saturating_sub(self.epoch);
        // The published epoch has one-second resolution. Allow a normal
        // packet interval and a handoff before extrapolating anything.
        if elapsed <= 2 {
            return None;
        }
        let dt = elapsed as f32;
        let mut result = self.clone();
        if elapsed >= CRACK_SECONDS {
            result.cracks = 0;
        }
        if result.forge.stage != 0 {
            result.forge.elapsed += dt;
            if result.forge.expired() {
                result.forge = Workshop::default();
            }
        }
        for (crop, span) in result
            .crops
            .iter_mut()
            .zip(REGROW.into_iter().chain([FRUIT_TIME]))
        {
            *crop = (*crop + dt / span as f32).min(1.);
        }
        result.trees.clear();
        for cell in self.trees.bytes() {
            result
                .trees
                .push(Scar::decode(cell).after_sleep(dt).encode().into());
        }
        if result.trees.bytes().all(|s| s == b'0') {
            result.trees.clear();
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_neighbour_uses_the_last_packet_for_every_estimate() {
        let seen = Snapshot {
            epoch: 200,
            cracks: 1 << 63,
            forge: Workshop {
                stage: 5,
                elapsed: 2.,
                ..Default::default()
            },
            crops: [0.; 4],
            trees: "7".repeat(100),
        };
        assert!(seen.at(199).is_none() && seen.at(202).is_none());
        assert!(seen.at(206).unwrap().forge.stage == 5);
        let after = seen.at(218).unwrap();
        assert_eq!(after.forge.stage, 0);
        assert_eq!(after.crops[1], 0.25);
        assert_eq!(after.cracks, seen.cracks);
        let cooled = Scar::decode(after.trees.as_bytes()[0]);
        assert_eq!(cooled.heat, 0.);
        assert!(cooled.char > 0.8);
        assert_eq!(seen.at(200 + CRACK_SECONDS).unwrap().cracks, 0);
        assert_eq!(seen.at(272).unwrap().crops, [1.; 4]);
        assert!(!seen.at(600).unwrap().transient());
        // No feedback from a later estimate into the source packet.
        assert_eq!(seen.at(218).unwrap().trees, after.trees);
        assert_eq!(seen.trees, "7".repeat(100));
    }
}
