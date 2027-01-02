//! Facial responses on the presented combat clock. The body director owns
//! the head pose, while the face mixer owns expression, eyelids and speech.
use crate::{face::Reaction, locomotion::smooth};
use game_sim::mobpit::sparring::{Action, Bout, ResultKind};

/// A smooth effort building into a cue and fading through follow-through.
fn exertion(age: f64, peak: f64, rise: f64, fall: f64) -> f64 {
    smooth((age - peak + rise) / rise) * smooth((peak + fall - age) / fall)
}

fn throwing(action: Action) -> bool {
    matches!(
        action,
        Action::Double
            | Action::Hip
            | Action::Reap
            | Action::Shoulder
            | Action::Slam
            | Action::Sprawl
            | Action::Bridge
            | Action::Whip
    )
}

/// Neither render callbacks nor a repeated room checkpoint can generate
/// another flinch. Only the latest scored feedback can cause pain, and its
/// age on this clock determines how much remains. Scrubbing a practice
/// recording to the same tick reconstructs the same face.
pub(crate) fn reaction(bout: &Bout, side: usize, tick: f64) -> Reaction {
    let mut out = Reaction::default();
    let fighter = bout.players[side];
    let other = bout.players[1 - side];
    let fraction = (tick - f64::from(bout.tick)).clamp(0., 1.);
    let age = f64::from(fighter.age) + fraction;
    if let Some(pair) = bout.exchange {
        let age = f64::from(pair.age) + fraction;
        let cue = pair.action.impact().map(f64::from);
        if side == pair.lead {
            out.effort = match pair.action {
                Action::Clinch => 0.24 * smooth(age / 4.),
                Action::Mount => 0.41 * exertion(age, 9., 9., 15.),
                Action::Control => 0.22,
                Action::Kick => 0.5 * exertion(age, 2., 4., 7.),
                action if throwing(action) => {
                    let impact = cue.unwrap_or(8.);
                    // The mouth and brows tighten on the lift (where the
                    // effort breath begins), again on the landing.
                    0.72 * exertion(age, 8., 8., 15.).max(0.72 * exertion(age, impact - 2., 8., 8.))
                }
                _ => cue.map_or(0., |at| 0.63 * exertion(age, at - 2., 7., 8.)),
            };
        } else if let Some(impact) = cue.filter(|_| throwing(pair.action)) {
            // The recipient is lifted or swept before any injury is
            // scored. Fear and a defensive brace are enough until impact.
            out.fear = 0.58 * smooth(age / 7.) * smooth((impact - age) / 5.);
            out.effort = 0.23 * smooth(age / 5.) * smooth((impact + 3. - age) / 5.);
        } else if pair.action == Action::Clinch {
            out.effort = 0.18 * smooth(age / 4.);
        } else if pair.action == Action::Control {
            out.effort = 0.26;
        }
    } else {
        let spec = fighter.action.spec(bout.armed);
        if let Some(contact) = spec.contact.map(f64::from) {
            // The short exhale is just before contact, including Lift
            // (the subsequent Kick is the same effort).
            let strength = if spec.damage >= 13 || fighter.action == Action::Shoot {
                0.79
            } else if fighter.action == Action::Reach {
                0.39
            } else {
                0.55
            };
            let peak = (contact - 3.).max(1.);
            out.effort = strength * exertion(age, peak, peak, 8.);
        } else if fighter.action == Action::Slip {
            out.effort = 0.46 * exertion(age, 4., 4., 8.);
        } else if fighter.action == Action::Rise {
            out.effort = 0.35 * exertion(age, 13., 13., 18.);
        }
        if fighter.action == Action::Cover || fighter.guarding() {
            out.anger = 0.3;
            out.effort = out.effort.max(0.2);
            if let Some(contact) = other.action.contact().map(f64::from) {
                let age = f64::from(other.age) + fraction;
                out.effort = out.effort.max(0.49 * exertion(age, contact - 1., 4., 6.));
            }
        }
    }

    let hit = bout.feedback;
    let elapsed = tick - f64::from(hit.tick);
    if hit.serial != 0 && elapsed >= 0. {
        match hit.kind {
            ResultKind::Landed if hit.points > 0 && side != hit.who => {
                let force = f64::from(hit.points) / 28.;
                let strength = (0.42 + 0.56 * force).min(1.);
                // A wince starts at actual contact; on a big throw it
                // stays through the scoring pause and softens into pain.
                out.pain = strength
                    * (0.77 + 0.23 * smooth(elapsed / 3.))
                    * smooth((15. + 8. * force.min(1.) - elapsed) / 14.);
                let tight = (0.42 + 0.48 * force).min(1.);
                out.flinch = tight * smooth((7. - elapsed) / 5.);
            }
            ResultKind::Blocked if side != hit.who => {
                let brace = smooth((9. - elapsed) / 7.);
                out.effort = out.effort.max(0.62 * brace);
                out.flinch = 0.36 * brace;
            }
            ResultKind::Parried if side == hit.who => {
                let brace = smooth((8. - elapsed) / 6.);
                out.effort = out.effort.max(0.35 * brace);
                out.flinch = 0.24 * brace;
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::sparring::{Mode, GRAB, GUARD, HEAVY, LIGHT, UP, WRESTLE};

    fn sample(bout: &Bout, side: usize) -> Reaction {
        let tick = if bout.hit_stop > 0 {
            bout.feedback.tick
        } else {
            bout.tick
        };
        reaction(bout, side, f64::from(tick))
    }

    #[test]
    fn a_jab_builds_effort_then_only_the_recipient_winces() {
        let mut bout = Bout::new(Mode::Versus);
        bout.step([LIGHT | WRESTLE, WRESTLE]);
        let mut peak = 0_f64;
        for _ in 0..30 {
            if bout.feedback.serial != 0 {
                break;
            }
            let lead = sample(&bout, 0);
            let receiver = sample(&bout, 1);
            peak = peak.max(lead.effort);
            assert_eq!(lead.pain, 0.);
            assert_eq!(receiver.pain, 0.);
            assert_eq!(receiver.effort, 0.);
            bout.step([WRESTLE; 2]);
        }
        assert_eq!(bout.feedback.kind, ResultKind::Landed);
        assert_eq!(bout.feedback.action, Action::Jab);
        assert!(peak > 0.3);
        assert!(sample(&bout, 1).pain > 0.3 && sample(&bout, 1).flinch > 0.2);
        assert_eq!(sample(&bout, 0).pain, 0.);
        let contact = sample(&bout, 1);
        assert_eq!(contact, sample(&bout, 1));
        for _ in 0..36 {
            bout.step([WRESTLE; 2]);
        }
        assert_eq!(sample(&bout, 1).pain, 0.);
        assert_eq!(sample(&bout, 1).flinch, 0.);
    }

    #[test]
    fn a_block_braces_without_pain() {
        let mut bout = Bout::new(Mode::Versus);
        for _ in 0..15 {
            bout.step([HEAVY, GUARD]);
        }
        assert_eq!(bout.feedback.kind, ResultKind::Blocked);
        let receiver = sample(&bout, 1);
        assert!(receiver.effort > 0.3 && receiver.flinch > 0.);
        assert_eq!(receiver.pain, 0.);
        assert_eq!(sample(&bout, 0).pain, 0.);
    }

    #[test]
    fn the_slam_has_a_lift_and_a_confirmed_landing() {
        let mut bout = Bout::new(Mode::Versus);
        bout.step([GRAB | WRESTLE, WRESTLE]);
        for _ in 0..22 {
            bout.step([WRESTLE; 2]);
        }
        assert_eq!(bout.exchange.unwrap().action, Action::Clinch);
        bout.step([UP | HEAVY | WRESTLE, WRESTLE]);
        assert_eq!(bout.exchange.unwrap().action, Action::Slam);
        for _ in 0..8 {
            bout.step([WRESTLE; 2]);
        }
        assert!(sample(&bout, 0).effort > 0.5);
        assert!(sample(&bout, 1).fear > 0.3);
        assert_eq!(sample(&bout, 1).pain, 0.);
        for _ in 0..Action::Slam.duration() {
            if bout.feedback.kind == ResultKind::Landed {
                break;
            }
            bout.step([WRESTLE; 2]);
        }
        assert_eq!(bout.feedback.action, Action::Slam);
        assert!(sample(&bout, 1).pain > 0.7);
        assert!(sample(&bout, 1).flinch > 0.8);
        assert_eq!(sample(&bout, 1).fear, 0.);
        let impact = sample(&bout, 1);
        assert!(bout.hit_stop > 1);
        bout.step([WRESTLE; 2]);
        assert_eq!(sample(&bout, 1), impact);
    }
}
