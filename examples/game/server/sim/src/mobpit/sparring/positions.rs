//! Gameplay body centres along the fight lane. Paired poses have their own
//! choreography, so the fighting simulation's stationary spacing anchors
//! are unsuitable for room hitboxes during a throw.
use super::{Action, Bout, Exchange, ResultKind, EDGE, REVERSE_END};

type Pair = [f64; 2];

fn blend(from: Pair, to: Pair, t: f64) -> Pair {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t.clamp(0., 1.))
}

fn ease(age: f64, start: f64, end: f64) -> f64 {
    let t = ((age - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// The entering fighter is first, irrespective of which side of the room
// the exchange faces. Keep the tied-up position symmetric so an early
// reversal can transfer the lead without teleporting either fighter.
fn clinch(pair: Exchange) -> Pair {
    let [center, sign] = [f64::from(pair.center), f64::from(pair.sign)];
    [center - sign * 300., center + sign * 300.]
}

// A takedown carries both people down the lane into a compact mount.
// Landing() reserves space to get back up; while grounded their body
// centres are still close. Its clamped midpoint fits that mount at edges.
fn mount(midpoint: f64, face: f64, bridge: bool) -> Pair {
    if bridge {
        [midpoint + face * 280., midpoint - face * 180.]
    } else {
        [midpoint - face * 180., midpoint + face * 280.]
    }
}

fn paired(bout: &Bout, pair: Exchange) -> Pair {
    use Action::*;
    let age = f64::from(pair.age);
    let duration = f64::from(pair.action.duration());
    let cue = f64::from(pair.action.impact().unwrap_or(pair.action.duration()));
    let center = f64::from(pair.center);
    let sign = f64::from(pair.sign);
    let original = [
        f64::from(bout.players[pair.lead].x),
        f64::from(bout.players[1 - pair.lead].x),
    ];
    let close = clinch(pair);
    let landing = pair.landing();
    let end = [f64::from(landing.lead), f64::from(landing.other)];
    let mid = (end[0] + end[1]) * 0.5;
    let frame = |a, b| {
        [
            center + sign * a + f64::from(landing.adjustment) * ease(age, 0., cue),
            center + sign * b + f64::from(landing.adjustment) * ease(age, 0., cue),
        ]
    };
    let recover = |from, at| blend(from, end, ease(age, at, duration));
    let commit = f64::from(REVERSE_END);
    match pair.action {
        Clinch => blend(original, close, ease(age, 0., 6.)),
        Break => recover(close, 0.),
        Shoulder | Hip => {
            // The receiver swings over and behind the thrower's hips.
            // Keep both roots close until a reversal is no longer available.
            [
                blend(close, end, ease(age, commit, cue))[0],
                blend(close, end, ease(age, cue * 0.52, cue))[1],
            ]
        }
        Reap => {
            let swept = blend(close, frame(250., 660.), ease(age, commit, cue));
            recover(swept, cue + 5.)
        }
        Slam => {
            let lift = blend(close, frame(-330., -60.), ease(age, commit, cue * 0.65));
            let drop = blend(lift, frame(-330., 430.), ease(age, cue * 0.65, cue));
            recover(drop, cue)
        }
        Knee => {
            let strike = blend(close, frame(-270., 500.), ease(age, commit, cue));
            recover(strike, cue)
        }
        Double => {
            // A shot may come from free movement or a pre-established grip.
            // The previous grip event survives until the impact cue.
            let from =
                if bout.feedback.kind == ResultKind::Gripped && bout.feedback.who == pair.lead {
                    close
                } else {
                    original
                };
            blend(from, mount(mid, sign, false), age / cue)
        }
        Mount => blend(original, mount(mid, sign, false), ease(age, 0., duration)),
        Control | Ground => mount(mid, sign, false),
        Bridge => {
            // The control transfer swaps roles but starts with exactly
            // the body centres of the old mount, then rolls a short way.
            let from = mount(mid, -sign, true);
            let roll = -sign * 120. * ease(age, 0., cue);
            [from[0] + roll, from[1] + roll]
        }
        Sprawl => {
            let sprawled = blend(original, frame(-550., 350.), ease(age, 0., cue));
            recover(sprawled, cue)
        }
        Kick => {
            let strike = blend(original, frame(-430., 810.), ease(age, 0., cue));
            recover(strike, cue)
        }
        Whip => {
            let direction = f64::from(if pair.whip_direction == 0 {
                pair.sign
            } else {
                pair.whip_direction
            });
            let released = [
                center - direction * 285. + f64::from(landing.adjustment),
                center + direction * 560. + f64::from(landing.adjustment),
            ];
            if age < cue {
                blend(close, released, ease(age, commit, cue))
            } else {
                recover(released, cue)
            }
        }
        _ => original,
    }
}

impl Bout {
    /// Approximate world body centres in millimetres, indexed by fighter.
    /// The ordinary fighting positions remain the authority for fighting
    /// reach and facing. This projection only supplies room hitboxes.
    pub fn room_positions(&self) -> [i32; 2] {
        let (lead, positions) = if let Some(pair) = self.exchange {
            (pair.lead, paired(self, pair))
        } else {
            let lead = self.feedback.who;
            let end = [
                f64::from(self.players[lead].x),
                f64::from(self.players[1 - lead].x),
            ];
            let positions = if self.players[lead].action == Action::Rise
                && matches!(
                    self.feedback.action,
                    Action::Double | Action::Mount | Action::Ground | Action::Bridge
                ) {
                // Mounts can release on any open control tick. Retain
                // the compact positions on the first get-up beat and
                // separate as both characters recover their stance.
                let face = f64::from(self.facing(lead));
                let midpoint = (end[0] + end[1]) * 0.5;
                let bridge = self.feedback.action == Action::Bridge;
                let mut from = mount(midpoint, face, bridge);
                if bridge {
                    for at in &mut from {
                        *at += face * 120.;
                    }
                }
                blend(from, end, ease(f64::from(self.players[lead].age), 0., 12.))
            } else {
                end
            };
            (lead, positions)
        };
        let mut by_fighter = [0; 2];
        for (i, position) in [lead, 1 - lead].into_iter().zip(positions) {
            by_fighter[i] = position.round().clamp(-f64::from(EDGE), f64::from(EDGE)) as i32;
        }
        by_fighter
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Mode, BRIDGE_OPEN, DOWN, GRAB, GRIP_OPEN, GUARD, HEAVY, LIGHT, MODIFIER, UP, WRESTLE,
    };
    use super::*;

    fn step(bout: &mut Bout, lead: usize, key: u16, defense: u16) {
        let before = bout.room_positions();
        let mut keys = [WRESTLE; 2];
        keys[lead] |= key;
        keys[1 - lead] |= defense;
        bout.step(keys);
        let after = bout.room_positions();
        for i in 0..2 {
            assert!((-EDGE..=EDGE).contains(&after[i]));
            assert!(
                (after[i] - before[i]).abs() <= 260,
                "root jump {:?} at {:?}: {before:?} -> {after:?}",
                bout.players[i].action,
                bout.exchange,
            );
        }
    }

    // Exercise the full entry and actual exchange clock, including any
    // impact pauses. The next stage must inherit the same room positions.
    fn wait_until(bout: &mut Bout, test: impl Fn(&Bout) -> bool) {
        for _ in 0..180 {
            if test(bout) {
                return;
            }
            step(bout, 0, 0, 0);
        }
        panic!("stage did not finish: {:?}", bout.exchange);
    }

    fn from_clinch(lead: usize, edge: i32) -> Bout {
        let mut bout = Bout::new(Mode::Versus);
        bout.players[0].x += edge;
        bout.players[1].x += edge;
        step(&mut bout, lead, GRAB, 0);
        wait_until(&mut bout, |b| {
            b.exchange
                .is_some_and(|e| e.action == Action::Clinch && e.age == GRIP_OPEN - 1)
        });
        bout
    }

    #[test]
    fn all_standing_grapples_track_travel_and_land_without_jumps() {
        for lead in 0..2 {
            for center in [-2100, 0, 2100] {
                for (key, action) in [
                    (HEAVY, Action::Shoulder),
                    (UP | LIGHT, Action::Hip),
                    (DOWN | HEAVY, Action::Reap),
                    (UP | HEAVY, Action::Slam),
                    (LIGHT, Action::Knee),
                    (GRAB, Action::Whip),
                    (DOWN | GRAB, Action::Whip),
                ] {
                    let mut bout = from_clinch(lead, center);
                    step(&mut bout, lead, key, 0);
                    let pair = bout.exchange.unwrap();
                    assert_eq!(pair.action, action);
                    let initial = bout.room_positions();
                    let landing = pair.landing();
                    wait_until(&mut bout, |b| {
                        b.exchange
                            .is_some_and(|e| e.age == action.impact().unwrap())
                    });
                    assert_ne!(
                        initial,
                        bout.room_positions(),
                        "{action:?} must move before impact"
                    );
                    wait_until(&mut bout, |b| b.exchange.is_none());
                    assert_eq!(bout.room_positions()[lead], landing.lead);
                    assert_eq!(bout.room_positions()[1 - lead], landing.other);
                }
            }
        }
    }

    #[test]
    fn mount_transfers_and_early_releases_keep_room_positions_continuous() {
        for lead in 0..2 {
            for center in [-2100, 0, 2100] {
                for key in [DOWN | GRAB, MODIFIER | LIGHT] {
                    let mut bout = if key & MODIFIER != 0 {
                        from_clinch(lead, center)
                    } else {
                        let mut bout = Bout::new(Mode::Versus);
                        for p in &mut bout.players {
                            p.x += center;
                        }
                        bout
                    };
                    step(&mut bout, lead, key, 0);
                    wait_until(&mut bout, |b| {
                        b.exchange.is_some_and(|e| {
                            e.action == Action::Control && e.age == BRIDGE_OPEN - 1
                        })
                    });
                    let mounted = bout.room_positions();
                    assert!((mounted[0] - mounted[1]).abs() < 500);
                    if center == 0 {
                        // Both actual centres travel forward, without
                        // altering the fighting anchors used for reach.
                        assert!((mounted[lead] - bout.players[lead].x).abs() > 900);
                    }
                    for (key, defense, action) in [
                        (GRAB, 0, Action::Rise),
                        (LIGHT, 0, Action::Ground),
                        (0, GRAB, Action::Bridge),
                    ] {
                        let mut branch = bout.clone();
                        step(&mut branch, lead, key, defense);
                        assert_eq!(branch.players[lead].action, action);
                        assert_eq!(branch.room_positions(), mounted);
                        wait_until(&mut branch, |b| {
                            b.exchange.is_none()
                                && b.players.iter().all(|p| p.action == Action::Ready)
                        });
                        assert_eq!(branch.room_positions(), branch.players.map(|p| p.x));
                    }
                }
            }
        }
    }

    #[test]
    fn defended_shots_kicks_and_clinch_breaks_have_bounded_exits() {
        for lead in 0..2 {
            let mut kick = Bout::new(Mode::Versus);
            step(&mut kick, lead, DOWN | HEAVY, 0);
            wait_until(&mut kick, |b| {
                b.exchange.is_some_and(|p| p.action == Action::Kick)
            });
            wait_until(&mut kick, |b| b.exchange.is_none());
            assert_eq!(kick.room_positions(), kick.players.map(|p| p.x));

            let mut sprawl = Bout::new(Mode::Versus);
            step(&mut sprawl, lead, DOWN | GRAB, 0);
            wait_until(&mut sprawl, |b| {
                b.players[lead].age == Action::Shoot.contact().unwrap() - 1
            });
            step(&mut sprawl, lead, 0, GUARD);
            assert_eq!(sprawl.exchange.unwrap().action, Action::Sprawl);
            wait_until(&mut sprawl, |b| b.exchange.is_none());
            assert_eq!(sprawl.room_positions(), sprawl.players.map(|p| p.x));

            let mut clinch = from_clinch(lead, 0);
            step(&mut clinch, lead, 0, GRAB);
            assert_eq!(clinch.exchange.unwrap().action, Action::Break);
            wait_until(&mut clinch, |b| b.exchange.is_none());
            assert_eq!(clinch.room_positions(), clinch.players.map(|p| p.x));
        }
    }

    #[test]
    fn a_timed_reversal_starts_in_the_same_clinch() {
        for lead in 0..2 {
            let mut bout = from_clinch(lead, 0);
            step(&mut bout, lead, GRAB | DOWN, 0);
            let before = bout.room_positions();
            for _ in 0..4 {
                step(&mut bout, lead, 0, 0);
            }
            step(&mut bout, lead, 0, GUARD);
            assert_eq!(bout.exchange.unwrap().action, Action::Reap);
            assert_eq!(bout.exchange.unwrap().lead, 1 - lead);
            assert_eq!(bout.room_positions(), before);
        }
    }
}
