//! An adjacent mesh can outlive its interest subscription. Between packets
//! age the last observation with the same bounded recovery as a sleeping
//! authority. A fresh observation always replaces this visual estimate.
use distributed_game_world::ecology::woodland::{Firebrand, Scar};
use game_sim::mobpit::living::{
    self, GardenSite, Planting, Workshop, CRACK_SECONDS, FRUIT_TIME, REGROW,
};

/// The room clock has whole-second precision. Flights also carry the
/// quarter of the second they were sampled in. Anchor each new sample
/// at receipt so a client half a second behind the server sees motion
/// between updates. Repeating a packet must never restart its trails.
#[derive(Default)]
pub(crate) struct Flights {
    events: Vec<Firebrand>,
    offset: f64,
}

impl Flights {
    pub fn observe(&mut self, epoch: u32, payload: &str, now: f64) {
        let previous = self.events.first().map(|e| e.sampled);
        Firebrand::read(epoch, payload, &mut self.events);
        let Some(event) = self.events.first() else {
            return;
        };
        if previous != Some(event.sampled) {
            self.offset = (event.sampled - now).clamp(-0.25, 1.);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn live(&self, now: f64) -> impl Iterator<Item = (Firebrand, f32)> + '_ {
        self.events.iter().filter_map(move |&event| {
            let progress = event.fraction(now + self.offset);
            (progress < 1. && event.sampled - now <= 1.25).then_some((event, progress))
        })
    }
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    pub epoch: u32,
    pub cracks: u64,
    pub forge: Workshop,
    pub crops: [f32; 4],
    pub plantings: [Planting; 3],
    pub trees: String,
}

impl Snapshot {
    pub fn transient(&self) -> bool {
        self.cracks != 0 || self.forge.stage != 0 || self.crops != [1.; 4] || !self.trees.is_empty()
    }

    pub fn at(&self, now: u32, garden: Option<&GardenSite>) -> Option<Self> {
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
        for (index, plot) in result.plantings.iter_mut().enumerate() {
            // The bed age can reach maturity while its first stems are
            // still recovering from fire. Use the same scar and centre as
            // the host before switching to established-vine geometry.
            let blocked = garden.is_some_and(|site| {
                Scar::at(&result.trees, living::uv(site.plot(index))).harvest_blocked()
            });
            *plot = plot.after_sleep(elapsed, result.crops[index] >= 1. && !blocked);
            if blocked {
                plot.remaining = 0;
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ember_advances_between_packets_and_expires_after_leaving_interest() {
        use distributed_game_world::{combustion::FuelCell, ecology::woodland::Woodland};
        let forest = Woodland::new(7, 40., |_| FuelCell::default());
        let crossing = Firebrand::crossing((1, 0), 6, 100_750);
        let sample = forest.airborne(100_750, crossing);
        let mut trails = Flights::default();
        trails.observe(100, &sample, 100.04);
        assert_eq!(trails.live(100.04).next().unwrap().1, 0.);
        trails.observe(100, &sample, 100.16);
        assert!((trails.live(100.24).next().unwrap().1 - 0.16).abs() < 1e-4);
        assert_eq!(trails.live(101.32).count(), 0);
        trails.observe(100, &sample, 101.45);
        assert_eq!(trails.live(101.46).count(), 0);
        trails.observe(102, &sample, 102.15);
        assert_eq!(trails.live(102.17).count(), 1);
        trails.observe(102, "", 102.18);
        assert!(trails.is_empty());
    }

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
            plantings: [
                Planting {
                    seed: 17,
                    remaining: 15,
                    sown: false,
                },
                Planting {
                    seed: 28,
                    remaining: 0,
                    sown: true,
                },
                Planting::default(),
            ],
            trees: "7".repeat(100),
        };
        assert!(seen.at(199, None).is_none() && seen.at(202, None).is_none());
        assert!(seen.at(206, None).unwrap().forge.stage == 5);
        assert_eq!(seen.at(206, None).unwrap().plantings[0].remaining, 9);
        let after = seen.at(218, None).unwrap();
        assert_eq!(after.forge.stage, 0);
        assert_eq!(after.crops[1], 0.25);
        assert_eq!(after.plantings[0].remaining, 0);
        assert!(after.plantings[1].sown);
        assert_eq!(after.cracks, seen.cracks);
        let cooled = Scar::decode(after.trees.as_bytes()[0]);
        assert_eq!(cooled.heat, 0.);
        assert!(cooled.char > 0.8);
        assert_eq!(seen.at(200 + CRACK_SECONDS, None).unwrap().cracks, 0);
        assert_eq!(seen.at(272, None).unwrap().crops, [1.; 4]);
        let mature = seen.at(272, None).unwrap().plantings;
        assert_eq!(mature.map(|p| p.seed), [17, 28, 0]);
        assert!(!mature[1].sown);
        let garden = GardenSite {
            center: [2., 2.],
            east_west: true,
            seed: 7,
        };
        let burned = seen.at(272, Some(&garden)).unwrap();
        assert_eq!(burned.crops[1], 1.);
        assert!(burned.plantings[1].sown);
        assert!(!seen.at(600, Some(&garden)).unwrap().plantings[1].sown);
        assert!(!seen.at(600, None).unwrap().transient());
        // No feedback from a later estimate into the source packet.
        assert_eq!(seen.at(218, None).unwrap().trees, after.trees);
        assert_eq!(seen.trees, "7".repeat(100));
    }
}
