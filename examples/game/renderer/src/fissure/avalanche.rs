//! A deterministic ash run in a dry volcanic channel. The gas travels
//! over the melt and spills up its walls. All collision stays with the cut.
use super::{active, key, PitRoomContext, PitRoomLayout, Quality, LAVA_LEVEL};
use distributed_game_world::combustion::{AshFlow, AshLobe};

pub(crate) struct Avalanche {
    pub center: [f32; 2],
    flow: AshFlow,
    phase: f64,
}

impl Avalanche {
    pub(crate) fn new(ctx: &PitRoomContext, layout: &PitRoomLayout) -> Option<Self> {
        let (i, h) = layout
            .holes
            .iter()
            .enumerate()
            .filter(|(i, _)| active(ctx, layout, *i))
            .max_by(|(_, a), (_, b)| {
                ((a.x1 - a.x0) * (a.y1 - a.y0)).total_cmp(&((b.x1 - b.x0) * (b.y1 - b.y0)))
            })?;
        let seed = key(ctx, i);
        let [dx, dy] = [h.x1 - h.x0, h.y1 - h.y0];
        let width = f64::from(dx.min(dy));
        let center = [(h.x0 + h.x1) * 0.5, (h.y0 + h.y1) * 0.5];
        let path = (0..=6)
            .map(|n| {
                let t = f64::from(n) / 6.;
                let along = (t - 0.5) * if seed & 0x100 == 0 { 0.94 } else { -0.94 };
                let bend = (t * 8.31 + f64::from(seed & 15)).sin() * 0.156;
                let [u, v] = if dx > dy {
                    [along, bend]
                } else {
                    [bend, along]
                };
                [
                    f64::from(center[0]) + u * f64::from(dx),
                    f64::from(LAVA_LEVEL) + 1.18 * (1. - t).powi(2) + 0.36,
                    f64::from(center[1]) + v * f64::from(dy),
                ]
            })
            .collect();
        let duration = (f64::from(dx.max(dy)) / 2.5).clamp(4.6, 12.);
        let flow = AshFlow::new(
            seed,
            Quality::Balanced,
            path,
            (width * 0.64).clamp(1.65, 4.7),
            duration,
        )
        .ok()?;
        Some(Self {
            center,
            flow,
            phase: f64::from(seed % 881) * 0.01,
        })
    }

    pub(crate) fn sample(
        &mut self,
        seconds: f64,
        wind: [f32; 2],
        rain: f32,
        reduced: bool,
    ) -> Result<&[AshLobe], &'static str> {
        let t = if reduced {
            self.flow.duration * 0.61
        } else {
            (seconds + self.phase).rem_euclid(self.flow.duration * 1.85)
        };
        self.flow.intensity = 1.08 - 0.59 * f64::from(rain.clamp(0., 1.));
        self.flow.wind = wind.map(|v| f64::from(v) * 0.21);
        self.flow.update(t, |_, _| Some(f64::from(LAVA_LEVEL)))?;
        Ok(&self.flow.lobes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, DEFAULT_SEED};

    #[test]
    fn ash_head_stays_in_the_seeded_cut_and_restarts_without_clock_drift() {
        let mut seen = 0;
        for x in -10..=10 {
            for y in -10..=10 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                let Some(mut run) = Avalanche::new(&ctx, &layout) else {
                    continue;
                };
                let [cx, cy] = run.center;
                assert!(layout
                    .holes
                    .iter()
                    .any(|h| (h.x0..=h.x1).contains(&cx) && (h.y0..=h.y1).contains(&cy)));
                let period = run.flow.duration * 1.85;
                let t = period - run.phase + 0.39 * period;
                assert!(run
                    .sample(t, [3., 1.], 0., false)
                    .unwrap()
                    .iter()
                    .any(|l| l.mass > 0.02));
                let front = run.flow.state.front;
                let [x, _, y] = front.map(|x| x as f32);
                assert!(layout
                    .holes
                    .iter()
                    .any(|h| (h.x0..=h.x1).contains(&x) && (h.y0..=h.y1).contains(&y)));
                run.sample(t + period, [3., 1.], 0., false).unwrap();
                assert!(run
                    .flow
                    .state
                    .front
                    .iter()
                    .zip(front)
                    .all(|(a, b)| (a - b).abs() < 1e-4));
                seen += 1;
            }
        }
        assert!(seen > 8);
    }
}
