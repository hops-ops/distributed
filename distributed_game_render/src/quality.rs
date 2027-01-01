//! Independent budgets for geometry, shadows, local lights and screen-space work.
//! The browser's frame pacer still owns resolution and queue depth. Backends
//! can supply actual pass costs or just a queue completion and CPU time.

/// From the cheapest supported path to the highest detail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Tier {
    /// Prioritize frame time. No screen-space rays.
    Low,
    /// Reduced-resolution effects.
    Medium,
    /// Hardware default.
    #[default]
    High,
    /// Longer rays and the full visible light budget.
    Ultra,
}

impl std::str::FromStr for Tier {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "ultra" => Ok(Self::Ultra),
            _ => Err("Use low, medium, high or ultra for a fixed rendering quality"),
        }
    }
}

impl Tier {
    /// Decode a compact game or platform preference, saturating at Ultra.
    pub const fn from_index(index: u8) -> Self {
        match index {
            0 => Self::Low,
            1 => Self::Medium,
            2 => Self::High,
            _ => Self::Ultra,
        }
    }

    /// Change one level in response to sustained pressure.
    fn down(self) -> Self {
        Self::from_index((self as u8).saturating_sub(1))
    }

    fn up(self) -> Self {
        Self::from_index(self as u8 + 1)
    }

    /// Number of influential local lights admitted before binning.
    pub const fn lights(self) -> usize {
        [64, 192, 512, 4096][self as usize]
    }

    // Only spend a pressure window on a cap that can actually reduce the
    // submitted list. A view with 90 sources looks identical at 192 or 512.
    fn lower_light_budget(mut self, peak: usize) -> Option<Self> {
        while self > Self::Low {
            self = self.down();
            if self.lights() < peak {
                return Some(self);
            }
        }
        None
    }
}

/// A per-view budget. Adjusting these fields never changes simulation
/// interest, camera clipping, replicated effects or authoritative data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quality {
    /// Meshlet detail and streaming work.
    pub geometry: Tier,
    /// Visible light budget.
    pub lighting: Tier,
    /// Close shadow maps.
    pub shadows: Tier,
    /// Reflection, indirect and volumetric effects.
    pub screen: Tier,
}

impl Quality {
    /// Pin every feature to the same initial level.
    pub const fn new(tier: Tier) -> Self {
        Self {
            geometry: tier,
            lighting: tier,
            shadows: tier,
            screen: tier,
        }
    }

    /// Four small integers suitable for a Wasm boundary.
    pub const fn levels(self) -> [u8; 4] {
        [
            self.geometry as u8,
            self.lighting as u8,
            self.shadows as u8,
            self.screen as u8,
        ]
    }
}

/// One fully visible submitted frame. Queue completion includes browser
/// scheduling and is never presented to the user as a GPU measurement.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameCost {
    /// CPU work in the callback until submission.
    pub cpu_ms: f32,
    /// Time to the pacer's existing completion notification.
    pub queue_ms: f32,
    /// Was a submission deferred by the queue since the previous sample?
    pub deferred: bool,
    /// Number of local lights selected for this view, after culling and
    /// budgeting. Leave unset if the backend has no count.
    pub active_lights: Option<usize>,
    /// Optional timestamp query measurements for this view.
    pub passes: Option<PassCost>,
}

/// Work measured on the GPU in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct PassCost {
    /// All timed passes.
    pub total_ms: f32,
    /// Shadow depth and filtering.
    pub shadows_ms: f32,
    /// Lighting selection.
    pub lights_ms: f32,
    /// Screen-space illumination, reflection, atmosphere and finishing.
    pub screen_ms: f32,
    /// Main scene draw, including per-fragment lighting. Zero when unknown.
    pub scene_ms: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Window {
    first: f64,
    samples: u32,
    severe_run: u32,
    cpu_bound: u32,
    gpu_bound: u32,
    dense_draws: u32,
    fast: u32,
    peak_lights: usize,
    costs: [f32; 3],
}

/// Hysteresis prevents quality changes at a single expensive doorway or
/// during shader compilation. Apply at most one change per sample window.
#[derive(Clone, Debug)]
pub struct Controller {
    current: Quality,
    ceiling: Quality,
    last: Option<(f64, f32)>,
    window: Window,
}

impl Controller {
    /// Choose the maximum tier a device or player permits.
    pub fn new(ceiling: Tier) -> Self {
        Self::with_limits(Quality::new(ceiling))
    }

    /// Cap each part of a view separately. Set an unsupported budget to
    /// [`Tier::Low`] to skip it during both shedding and recovery.
    pub fn with_limits(ceiling: Quality) -> Self {
        Self {
            current: ceiling,
            ceiling,
            last: None,
            window: Window::default(),
        }
    }

    /// Effective settings to use on the next draw.
    pub fn quality(&self) -> Quality {
        self.current
    }

    /// Restore the levels recorded with a presented frame. The next live
    /// measurement starts a new window rather than mixing two settings.
    pub fn restore(&mut self, levels: [u8; 4]) {
        let [geometry, lighting, shadows, screen] =
            std::array::from_fn(|i| Tier::from_index(levels[i].min(self.ceiling.levels()[i])));
        self.current = Quality {
            geometry,
            lighting,
            shadows,
            screen,
        };
        self.suspend();
    }

    /// Ignore loading screens and background tabs. Keep the current tier.
    pub fn suspend(&mut self) {
        self.last = None;
        self.window = Window::default();
    }

    /// Record a completed frame using its monotonic submission time in milliseconds.
    /// Returns settings only if the backend has work to do.
    pub fn observe(&mut self, now: f64, sample: FrameCost) -> Option<Quality> {
        if !now.is_finite()
            || !sample.cpu_ms.is_finite()
            || !sample.queue_ms.is_finite()
            || sample.cpu_ms < 0.
            || sample.queue_ms < 0.
        {
            return None;
        }
        // A long interval between submissions can be time spent waiting
        // for the preceding frame. Keep the idle timeout for unexplained
        // gaps, but allow the measured work and a callback scheduling margin.
        if self.last.is_none_or(|(last, queue_ms)| {
            let active_ms = f64::from(queue_ms) + f64::from(sample.cpu_ms);
            now < last || now - last > 1000_f64.max(active_ms + 100.)
        }) {
            self.window = Window {
                first: now,
                ..Window::default()
            };
        }
        self.last = Some((now, sample.queue_ms));
        let w = &mut self.window;
        w.samples += 1;
        // Four consecutive frames costing a quarter second or more are
        // enough evidence to act once the pressure duration has elapsed.
        // Waiting for 24 frames at these rates can leave a view unusable.
        if sample.cpu_ms + sample.queue_ms >= 250. {
            w.severe_run += 1;
        } else {
            w.severe_run = 0;
        }
        w.peak_lights = w
            .peak_lights
            .max(sample.active_lights.unwrap_or(usize::MAX));
        if sample.cpu_ms > 14. {
            w.cpu_bound += 1;
        }
        let mut gpu_bound = sample.queue_ms > 32. || sample.deferred;
        let mut fast = sample.cpu_ms < 8. && sample.queue_ms < 15. && !sample.deferred;
        if let Some(p) = sample.passes {
            gpu_bound |= p.total_ms > 16.;
            fast &= p.total_ms < 11.;
            for (sum, ms) in w
                .costs
                .iter_mut()
                .zip([p.shadows_ms, p.lights_ms, p.screen_ms])
            {
                if ms.is_finite() {
                    *sum += ms.clamp(0., 100.);
                }
            }
        }
        // The cluster pass only builds lists. Applying many lights happens
        // in the scene draw. Look for a sustained majority of expensive
        // dense draws, so crossing one busy doorway cannot set the policy.
        if gpu_bound
            && sample
                .active_lights
                .is_some_and(|n| n > Tier::Medium.lights())
        {
            let dense = match sample.passes {
                Some(p) => p.scene_ms > 0.6 * p.total_ms && p.scene_ms > 8.,
                // Without timestamps, try reducing the screen budget once
                // before trimming lights in an overloaded city.
                None => self.current.screen < Tier::High,
            };
            w.dense_draws += u32::from(dense);
        }
        w.gpu_bound += u32::from(gpu_bound);
        w.fast += u32::from(fast);

        let pressured = w.cpu_bound.max(w.gpu_bound) * 3 > w.samples;
        let duration = if pressured { 1500. } else { 6000. };
        let enough_samples = w.samples >= 24 || (pressured && w.severe_run >= 4);
        if !enough_samples || now - w.first < duration {
            return None;
        }
        let before = self.current;
        let q = &mut self.current;
        if pressured {
            // CPU-bound preparation can be addressed without losing the
            // screen-space lighting that makes a small room readable.
            if w.cpu_bound > w.gpu_bound && q.geometry > Tier::Low {
                q.geometry = q.geometry.down();
            } else if w.gpu_bound * 3 > w.samples {
                let lighting = q
                    .lighting
                    .lower_light_budget(w.peak_lights)
                    .unwrap_or(q.lighting);
                let budgets = [
                    q.shadows > Tier::Low,
                    lighting < q.lighting,
                    q.screen > Tier::Low,
                ];
                let choice = if budgets[1] && w.dense_draws * 2 > w.gpu_bound {
                    Some(1)
                } else {
                    // With equal (or unknown) costs, shed screen effects first.
                    (0..3)
                        .filter(|&i| budgets[i])
                        .max_by(|&a, &b| w.costs[a].total_cmp(&w.costs[b]))
                };
                match choice {
                    Some(0) => q.shadows = q.shadows.down(),
                    Some(1) => q.lighting = lighting,
                    Some(_) => q.screen = q.screen.down(),
                    None => q.geometry = q.geometry.down(),
                }
            }
        } else if w.fast * 10 > w.samples * 9 {
            let level = [
                &mut q.geometry,
                &mut q.lighting,
                &mut q.shadows,
                &mut q.screen,
            ]
            .into_iter()
            .zip(self.ceiling.levels())
            .filter(|(v, cap)| (**v as u8) < *cap)
            .min_by_key(|(v, _)| **v);
            if let Some((t, _)) = level {
                *t = t.up();
            }
        }
        self.window = Window {
            first: now,
            ..Window::default()
        };
        (self.current != before).then_some(self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(control: &mut Controller, frames: std::ops::Range<usize>, sample: FrameCost) -> usize {
        frames
            .filter(|i| control.observe((*i * 20) as f64, sample).is_some())
            .count()
    }

    #[test]
    fn pressure_is_targeted_and_recovery_takes_longer() {
        let cpu = FrameCost {
            cpu_ms: 18.,
            ..Default::default()
        };
        let gpu = FrameCost {
            passes: Some(PassCost {
                total_ms: 19.,
                shadows_ms: 9.,
                screen_ms: 2.,
                lights_ms: 0.5,
                scene_ms: 7.5,
            }),
            ..Default::default()
        };
        let mut c = Controller::new(Tier::High);
        assert_eq!(feed(&mut c, 0..76, cpu), 1);
        assert_eq!(c.quality().levels(), [1, 2, 2, 2]);
        assert_eq!(feed(&mut c, 76..151, gpu), 1);
        assert_eq!(c.quality().levels(), [1, 2, 1, 2]);
        assert_eq!(feed(&mut c, 151..450, FrameCost::default()), 0);
        assert_eq!(feed(&mut c, 450..1051, FrameCost::default()), 2);
        assert_eq!(c.quality(), Quality::new(Tier::High));
    }

    #[test]
    fn dense_forward_lighting_is_charged_to_the_scene_draw() {
        let market = FrameCost {
            active_lights: Some(512),
            passes: Some(PassCost {
                total_ms: 22.,
                scene_ms: 17.,
                lights_ms: 0.2,
                shadows_ms: 1.8,
                screen_ms: 3.,
            }),
            ..Default::default()
        };
        let meadow = FrameCost {
            active_lights: Some(29),
            ..market
        };
        for (city_frames, expected) in [(1, [2, 2, 2, 1]), (38, [2, 2, 2, 1]), (76, [2, 1, 2, 2])] {
            let mut c = Controller::new(Tier::High);
            feed(&mut c, 0..city_frames, market);
            feed(&mut c, city_frames..76, meadow);
            assert_eq!(c.quality().levels(), expected);
        }
        let mut c = Controller::new(Tier::High);
        let queue_only = FrameCost {
            passes: None,
            queue_ms: 42.,
            ..market
        };
        assert_eq!(feed(&mut c, 0..76, queue_only), 1);
        assert_eq!(c.quality().levels(), [2, 2, 2, 1]);
        assert_eq!(feed(&mut c, 76..151, queue_only), 1);
        assert_eq!(c.quality().levels(), [2, 1, 2, 1]);
    }

    #[test]
    fn skip_light_limits_that_admit_the_entire_visible_set() {
        for (count, expected) in [
            (None, [2, 1, 2, 0]),
            (Some(512), [2, 1, 2, 0]),
            (Some(193), [2, 1, 2, 0]),
            (Some(192), [2, 0, 2, 0]),
            (Some(65), [2, 0, 2, 0]),
            (Some(64), [2, 2, 1, 0]),
            (Some(0), [2, 2, 1, 0]),
        ] {
            let mut c = Controller::new(Tier::High);
            c.restore([2, 2, 2, 0]);
            let busy = FrameCost {
                active_lights: count,
                queue_ms: 40.,
                ..Default::default()
            };
            assert_eq!(feed(&mut c, 0..76, busy), 1);
            assert_eq!(c.quality().levels(), expected, "selected lights {count:?}");
        }
    }

    #[test]
    fn lighting_peak_belongs_only_to_the_current_window() {
        let mut c = Controller::new(Tier::High);
        c.restore([2, 2, 2, 0]);
        let field = FrameCost {
            active_lights: Some(5),
            queue_ms: 40.,
            ..Default::default()
        };
        let city = FrameCost {
            active_lights: Some(512),
            ..field
        };
        assert_eq!(feed(&mut c, 0..50, city), 0);
        assert_eq!(feed(&mut c, 50..76, field), 1);
        assert_eq!(c.quality().levels(), [2, 1, 2, 0]);
        assert_eq!(feed(&mut c, 76..151, field), 1);
        assert_eq!(c.quality().levels(), [2, 1, 1, 0]);
    }

    #[test]
    fn geometry_only_scene_never_adjusts_unused_passes() {
        let mut c = Controller::with_limits(Quality {
            geometry: Tier::High,
            ..Quality::new(Tier::Low)
        });
        let slow = FrameCost {
            queue_ms: 40.,
            ..Default::default()
        };
        assert_eq!(feed(&mut c, 0..76, slow), 1);
        assert_eq!(c.quality().levels(), [1, 0, 0, 0]);
        assert_eq!(feed(&mut c, 76..376, FrameCost::default()), 1);
        assert_eq!(c.quality().levels(), [2, 0, 0, 0]);
        c.restore([3, 3, 3, 3]);
        assert_eq!(c.quality().levels(), [2, 0, 0, 0]);
    }

    #[test]
    fn sustained_overload_sheds_work_even_when_submissions_are_seconds_apart() {
        let slow = FrameCost {
            cpu_ms: 40.,
            queue_ms: 1880.,
            deferred: true,
            active_lights: Some(512),
            passes: None,
        };
        for interval in [1000., 1001., 1200., 2000.] {
            let mut c = Controller::new(Tier::High);
            for i in 0..3 {
                assert_eq!(c.observe(i as f64 * interval, slow), None);
            }
            assert_eq!(
                c.observe(3. * interval, slow).unwrap().levels(),
                [2, 2, 2, 1]
            );
            for i in 4..7 {
                assert_eq!(c.observe(i as f64 * interval, slow), None);
            }
            assert_eq!(
                c.observe(7. * interval, slow).unwrap().levels(),
                [2, 1, 2, 1]
            );
        }
    }

    #[test]
    fn idle_gaps_and_suspension_discard_pressure() {
        let slow = FrameCost {
            queue_ms: 1880.,
            deferred: true,
            ..Default::default()
        };
        let expensive = FrameCost {
            queue_ms: 45.,
            deferred: true,
            ..Default::default()
        };
        let mut c = Controller::new(Tier::High);
        for i in 0..30 {
            assert_eq!(c.observe(i as f64 * 1200., expensive), None);
        }
        for i in 0..8 {
            assert_eq!(c.observe(60_000. + i as f64 * 10_000., slow), None);
        }
        for i in 1..3 {
            assert_eq!(c.observe(130_000. + i as f64 * 1200., slow), None);
        }
        c.suspend();
        assert_eq!(c.observe(133_600., slow), None);
        assert_eq!(c.quality(), Quality::new(Tier::High));
    }

    #[test]
    fn isolated_expensive_completion_does_not_short_circuit_the_window() {
        let mut c = Controller::new(Tier::High);
        let hiccup = FrameCost {
            queue_ms: 1500.,
            ..Default::default()
        };
        assert_eq!(c.observe(0., hiccup), None);
        for i in 1..10 {
            assert_eq!(
                c.observe(1500. + i as f64 * 20., FrameCost::default()),
                None
            );
        }
        assert_eq!(c.quality(), Quality::new(Tier::High));
    }

    #[test]
    fn queue_only_and_hidden_frames_never_lead_to_rapid_oscillation() {
        let mut c = Controller::new(Tier::Medium);
        let slow = FrameCost {
            queue_ms: 45.,
            ..Default::default()
        };
        assert_eq!(feed(&mut c, 0..20, slow), 0);
        c.suspend();
        assert_eq!(feed(&mut c, 20..80, slow), 0);
        assert_eq!(feed(&mut c, 200..276, slow), 1);
        assert_eq!(c.quality().levels(), [1, 1, 1, 0]);
        assert_eq!(feed(&mut c, 276..301, slow), 0);
    }
}
