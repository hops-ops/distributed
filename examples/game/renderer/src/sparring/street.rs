//! Render the street's last accepted combat history on the display clock.
//! The owner and spectators share the same stream, including late joins.
use super::{
    clothesline::{Chest, Sweep},
    Bank, Body, Director, Pose, V,
};
use game_sim::mobpit::{
    fight::Playback,
    sparring::{Action, Bout, Clothesline, HZ, REVERSE_END, WRESTLE},
};

/// Once the pair separates, a conscious resident has a fixed rise
/// with no decisions until the final frame. Play that motion between
/// snapshots. A knockout or an interrupted stumble stays room-led.
pub(crate) fn fall_time(time: f64, dt: f64, age: u8, rising: bool) -> f64 {
    if age == 0 {
        return 0.;
    }
    let age = f64::from(age);
    let end = if rising {
        f64::from(game_sim::mobpit::fight::KNOCKDOWN_TICKS - 1).max(age)
    } else {
        age + 1.
    };
    (time + dt * f64::from(HZ)).clamp(age - 1., end)
}

pub(crate) struct Stream {
    director: Director,
    bout: Bout,
    frame: Playback,
    time: f64,
    preview: Option<Box<(Director, Bout)>>,
    ahead: u16,
    sweep: Option<Sweep>,
}

// Between packets, continue only the already committed part of the
// motion. The last sample is the approach to the next cue. Scoring,
// reversals, mount choices and hit-stop always need confirmation.
fn lookahead(b: &Bout) -> u16 {
    if b.winner.is_some() {
        return 0;
    }
    if b.run.is_some() {
        // The room already cleared the passing lane. Do not project
        // through an unconfirmed hit or past the exit back to walking.
        let age = b.players[0].age;
        let end = if age < Clothesline::CONTACT {
            Clothesline::CONTACT
        } else {
            Clothesline::RELEASE + u16::from(b.hit_stop)
        };
        return end.saturating_sub(age).saturating_sub(1);
    }
    // Once the hit is real, spend exactly its remaining stop ticks,
    // then play the recovery up to the first possible step. Never
    // stretch the stop to fill a gap in room delivery.
    if let Some(ticks) = b.street_move_in().filter(|&t| t > 0) {
        return ticks - 1;
    }
    if b.hit_stop != 0 {
        return 0;
    }
    let remaining = if let Some(p) = b.exchange {
        if (p.action.reversible() && !p.counter && p.age <= REVERSE_END)
            || matches!(p.action, Action::Clinch | Action::Control)
        {
            return 0;
        }
        let cue = p.action.impact().unwrap_or(p.action.duration());
        let end = if p.age < cue {
            cue
        } else {
            // After the actual hit retain a little follow-through.
            // Let the room decide whether either actor moves on.
            (cue + 4).min(p.action.duration())
        };
        end.saturating_sub(p.age)
    } else {
        // Keep a punch moving up to contact. Never predict a hit,
        // a defensive cancel, the other actor's response or a chain.
        let [me, other] = b.players;
        if !matches!(other.action, Action::Ready | Action::Hit | Action::Fold) || me.can_cancel() {
            return 0;
        }
        me.action.contact().unwrap_or(0).saturating_sub(me.age)
    };
    // Director already fits a full one-tick segment at each step.
    remaining.saturating_sub(1)
}

impl Stream {
    pub fn new(frame: &Playback) -> Self {
        Self {
            director: Director::default(),
            bout: frame.base.clone(),
            frame: frame.clone(),
            time: f64::from(frame.tick()),
            preview: None,
            ahead: 0,
            sweep: None,
        }
    }

    pub fn observe(&mut self, frame: Playback, latest: &Bout) {
        if self.frame.tick() != frame.tick() || self.frame.base.tick != frame.base.tick {
            self.preview = None;
        }
        if self.frame.base.run != frame.base.run {
            self.sweep = None;
        }
        self.ahead = lookahead(latest);
        if self.bout.tick < frame.base.tick
            || self.bout.tick > frame.tick()
            || self.bout.tick == frame.base.tick && self.bout != frame.base
        {
            // An incoming swing can rebase at contact after the player
            // moved. A late baseline or reconnect takes the same path.
            self.bout = frame.base.clone();
            self.director = Director::default();
            self.preview = None;
            self.time = f64::from(frame.tick());
        }
        self.frame = frame;
    }

    /// The pass and its two residents are fixed for the life of a running
    /// strike. Read their wardrobe once, even for a late spectator.
    pub fn fit_run(
        &mut self,
        bank: &Bank,
        rigs: &[Body<'_>; 2],
        scales: [V; 2],
        surface: impl FnOnce() -> Result<Chest, String>,
    ) -> Result<(), String> {
        if let Some(run) = self.frame.base.run.filter(|_| self.sweep.is_none()) {
            self.sweep = Some(Sweep::fit(bank, rigs, scales, run, surface()?));
        }
        Ok(())
    }

    /// The pose may be previewing the admitted part of an exchange. Match
    /// that displayed action, since the room's latest checkpoint can lead it.
    pub(crate) fn presented_bout(&self) -> &Bout {
        if self.time > f64::from(self.frame.tick()) + 1. {
            self.preview
                .as_ref()
                .map_or(&self.bout, |preview| &preview.1)
        } else {
            &self.bout
        }
    }

    pub fn ground_aim(&self, rigs: &[Body<'_>; 2], poses: &[Pose; 2]) -> f64 {
        let bout = self.presented_bout();
        let grounded = bout.run.is_some()
            || bout
                .exchange
                .is_some_and(|pair| pair.action.ends_grounded() || pair.action == Action::Mount)
            || bout
                .players
                .iter()
                .any(|fighter| fighter.action == Action::Rise);
        if !grounded {
            return 0.;
        }
        // Begin the look down during descent, after the standing lift.
        let lowest = rigs
            .iter()
            .zip(poses)
            .map(|(rig, pose)| rig.head_point(pose).y / rig.rest.y.max(0.1))
            .fold(f64::INFINITY, f64::min);
        crate::cinematic_camera::ground_aim_weight(lowest)
    }

    /// Return the displayed poses and their exact time in simulation ticks.
    /// Keep impact ticks integral for both facial and sound cue comparisons.
    pub fn draw(
        &mut self,
        bank: &Bank,
        rigs: &[Body<'_>; 2],
        scales: [V; 2],
        ms: f64,
    ) -> ([Pose; 2], f64) {
        self.director.set_outfits(scales);
        self.director.confirm_knockout(self.frame.knockout);
        // Small phase corrections spread jitter over several draws.
        // Leave enough history for the 10 Hz spectator updates.
        let end = f64::from(self.frame.tick());
        let elapsed = ms.clamp(0., 100.) * 0.001;
        let rate = 1. + (0.22 * (end - self.time - 0.65)).clamp(-0.1, 0.38);
        self.time = (self.time + elapsed * f64::from(HZ) * rate)
            .clamp((end - 2.5).max(0.), end + 1. + f64::from(self.ahead));
        while self.bout.winner.is_none()
            && self.bout.tick < self.frame.tick()
            && f64::from(self.bout.tick + 1) <= self.time
        {
            let i = (self.bout.tick - self.frame.base.tick) as usize;
            let inputs = [self.frame.inputs()[i], 0];
            if self.bout.run.is_some() {
                self.bout.step(inputs);
            } else {
                self.director.step(bank, &mut self.bout, rigs, inputs);
            }
        }
        // The lane is a closed path parameterized by age. Sample it
        // directly up to the next cue without predicting the collision.
        if let Some(run) = self.bout.run {
            let elapsed = (self.time - f64::from(self.bout.tick)).max(0.);
            let progress = elapsed - f64::from(self.bout.hit_stop);
            let age = f64::from(self.bout.players[0].age) + progress.max(0.);
            let mut pair = crate::sparring::clothesline::sample(bank, rigs, run, age);
            if let Some(sweep) = &self.sweep {
                sweep.apply(&rigs[0], &mut pair[0], run, age);
            }
            let tick = if progress < 0. {
                f64::from(self.bout.feedback.tick)
            } else {
                self.time
            };
            return (pair, tick);
        }
        // A disposable copy owns the extra poses. Never advance
        // the checkpoint, cues or the confirmed IK/contact history.
        let (director, bout) = if self.time > end + 1. {
            let preview = self
                .preview
                .get_or_insert_with(|| Box::new((self.director.clone(), self.bout.clone())));
            let (dir, b) = &mut **preview;
            while b.winner.is_none() && f64::from(b.tick + 1) < self.time {
                dir.step(bank, b, rigs, [WRESTLE, 0]);
            }
            (&*dir, &*b)
        } else {
            (&self.director, &self.bout)
        };
        let stopped = bout.hit_stop > 0 || bout.winner.is_some() || bout.tick == 0;
        let alpha = if stopped {
            0.
        } else {
            (self.time - f64::from(bout.tick)).clamp(0., 1.)
        };
        let tick = if bout.hit_stop > 0 {
            f64::from(bout.feedback.tick)
        } else {
            f64::from(bout.tick) + alpha
        };
        let poses = director.sample(bank, bout, rigs, alpha);
        (poses, tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rig_fixture::player, sparring::tests::rig};
    use game_sim::mobpit::sparring::{GRAB, HEAVY, UP};

    #[test]
    fn a_late_snapshot_neither_pins_nor_rewinds_a_rising_resident() {
        let dt = 1. / 60.;
        let mut t = fall_time(0., dt, 17, true);
        for _ in 0..60 {
            let next = fall_time(t, dt, 17, true);
            assert_eq!(next, t + 0.5);
            t = next;
        }
        assert_eq!(fall_time(t, dt, 25, true), t + 0.5);
        assert_eq!(fall_time(t, 5., 17, true), 52.);
        assert_eq!(fall_time(t, 5., 22, false), 23.);
        assert_eq!(fall_time(t, dt, 0, true), 0.);
    }

    #[test]
    fn a_delayed_running_strike_stops_at_contact_then_carries_through() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        let (kael, lyra) = (player("kael"), player("lyra"));
        let rigs = [rig("kael", &kael), rig("lyra", &lyra)];
        let mut bout = Bout::street(1350, None, Default::default(), None);
        let pass = Clothesline::new(1350, true).unwrap();
        bout.running_strike(pass);
        let mut frame = Playback::new(&bout);
        let mut stream = Stream::new(&frame);
        stream
            .fit_run(&bank, &rigs, [V::ONE; 2], || Ok(Chest::default()))
            .unwrap();
        for (age, end) in [
            (2, Clothesline::CONTACT),
            (Clothesline::CONTACT, Clothesline::RELEASE),
        ] {
            while bout.players[0].age < age {
                frame.record(&mut bout, 0);
                assert!(bout.tick <= u32::from(Clothesline::CONTACT));
            }
            stream.observe(frame.clone(), &bout);
            stream
                .fit_run(&bank, &rigs, [V::ONE; 2], || {
                    panic!("refitting the same run")
                })
                .unwrap();
            let mut last = None;
            for _ in 0..36 {
                let pair = stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 60.).0;
                last = Some(pair);
            }
            assert_eq!(stream.bout, bout);
            let expected = crate::sparring::clothesline::sample(&bank, &rigs, pass, f64::from(end));
            for (actual, target) in last.unwrap().iter().zip(&expected) {
                assert!(
                    actual.frame.hips.distance(target.frame.hips) < 1e-8,
                    "stalled after tick {age} at {:?} expected {:?}",
                    actual.frame.hips,
                    target.frame.hips
                );
            }
        }
    }

    #[test]
    fn the_ground_camera_follows_the_landing_after_the_standing_lift() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        let (kael, lyra) = (player("kael"), player("lyra"));
        let rigs = [rig("kael", &kael), rig("lyra", &lyra)];
        let mut bout = Bout::street(950, None, Default::default(), None);
        let mut frame = Playback::new(&bout);
        let mut stream = Stream::new(&frame);
        let mut saw_grip = false;
        let mut saw_lift = false;
        let mut landing: f64 = 0.;
        for i in 0..95 {
            frame.record(
                &mut bout,
                match i {
                    0 => GRAB,
                    3 => UP | HEAVY,
                    _ => 0,
                },
            );
            stream.observe(frame.clone(), &bout);
            let (poses, _) = stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 30.);
            let weight = stream.ground_aim(&rigs, &poses);
            if let Some(pair) = stream.presented_bout().exchange {
                match pair.action {
                    Action::Clinch => {
                        saw_grip = true;
                        assert_eq!(weight, 0.);
                    }
                    Action::Slam if (12..=22).contains(&pair.age) => {
                        saw_lift = true;
                        assert_eq!(weight, 0.);
                    }
                    Action::Slam => landing = landing.max(weight),
                    _ => {}
                }
            }
        }
        assert!(saw_grip && saw_lift);
        assert!(landing > 0.9, "landing: {landing}");
    }

    #[test]
    fn a_missing_packet_continues_the_lift_but_cannot_create_impact() {
        let bank =
            Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
        let (kael, lyra) = (player("kael"), player("lyra"));
        let rigs = [rig("kael", &kael), rig("lyra", &lyra)];
        let mut bout = Bout::street(950, None, Default::default(), None);
        let mut frame = Playback::new(&bout);
        let mut stream = Stream::new(&frame);
        let mut preview = None;
        for i in 0..95 {
            frame.record(
                &mut bout,
                match i {
                    0 => GRAB,
                    3 => UP | HEAVY,
                    _ => 0,
                },
            );
            let b = &bout;
            let p = b.exchange.filter(|p| p.action == Action::Slam);
            if p.is_some_and(|p| p.age <= REVERSE_END) {
                assert_eq!(lookahead(b), 0);
            }
            stream.observe(frame.clone(), b);
            let mut pose = stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 30.).0;
            if p.is_some_and(|p| p.age == 22) {
                let confirmed = b.clone();
                // No packets for 40 display frames. At 60 Hz there
                // should be motion on each of those frames.
                for _ in 0..40 {
                    let (next, _) = stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 60.);
                    let distance = pose[1].frame.hips.distance(next[1].frame.hips);
                    assert!(
                        (1e-6..0.16).contains(&distance),
                        "frozen or popped: {distance}"
                    );
                    pose = next;
                }
                assert_eq!(stream.bout, confirmed);
                preview = stream.preview.as_ref().map(|s| s.1.tick);
                // Even a complete outage must not present a new hit.
                for _ in 0..30 {
                    stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 30.);
                }
                let shown = &stream.preview.as_ref().unwrap().1;
                assert_eq!(shown.feedback, confirmed.feedback);
                assert_eq!(shown.players[0].age + 1, Action::Slam.impact().unwrap());
                assert_eq!(stream.bout, confirmed);
                // Resume from the authoritative history, even when the
                // missed span is longer than the replay ring.
                for _ in 0..29 {
                    frame.record(&mut bout, 0);
                }
                stream.observe(frame.clone(), &bout);
                assert!(stream.preview.is_none());
                stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 60.);
                assert_eq!(stream.bout, bout);
                assert!(bout.hit_stop > 0);
                // With the landing confirmed, only the remaining hit-stop
                // should be still. Then follow through to the release.
                let mut at_rest = None;
                let (_, stopped) = stream.draw(&bank, &rigs, [V::ONE; 2], 0.);
                assert_eq!(stopped, f64::from(bout.feedback.tick));
                for _ in 0..36 {
                    at_rest = Some(stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 60.));
                }
                let (rest, elapsed) = at_rest.unwrap();
                assert!(elapsed > stopped);
                let shown = &stream.preview.as_ref().unwrap().1;
                assert_eq!(shown.hit_stop, 0);
                assert_eq!(shown.street_move_in(), Some(1));
                assert_eq!(shown.feedback, bout.feedback);
                let (held, _) = stream.draw(&bank, &rigs, [V::ONE; 2], 1000. / 60.);
                assert_eq!(rest[0].frame.hips, held[0].frame.hips);
                assert_eq!(stream.bout, bout);
                break;
            }
        }
        assert!(preview.is_some());
    }
}
