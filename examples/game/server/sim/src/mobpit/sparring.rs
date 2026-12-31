//! Two-person, 30 Hz mat practice. All distances are in millimetres.
//! Inputs describe intent. The simulation owns reach, interruptions, damage
//! and who gets up on which side. No render frame or animation file can hit.
mod opponent;
mod specs;
pub use specs::{ActionSpec, Animation, Effect, Equipment, GuardEffect, HandPose, Ik, Movement};
#[cfg(test)]
mod tests;

pub const HZ: u16 = 30;
const EDGE: i32 = 2750;
const SPACE: i32 = 885;
const ARMED_SPACE: i32 = 1100;
pub const GRIP_OPEN: u16 = 12;
pub const GRIP_END: u16 = 78;
pub const BRIDGE_OPEN: u16 = 8;
pub const BRIDGE_END: u16 = 34;
pub const REVERSE_OPEN: u16 = 3;
pub const REVERSE_END: u16 = 9;

pub const LEFT: u16 = 1;
pub const RIGHT: u16 = 2;
pub const UP: u16 = 4;
pub const DOWN: u16 = 8;
pub const LIGHT: u16 = 16;
pub const HEAVY: u16 = 32;
pub const GRAB: u16 = 64;
pub const GUARD: u16 = 128;
pub const EVADE: u16 = 256;
const ATTACK: u16 = LIGHT | HEAVY | GRAB;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Practice,
    Counter,
    Spar,
    Versus,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Ready,
    Jab,
    Cross,
    Hook,
    Uppercut,
    BodyShot,
    Fold,
    Cover,
    Slip,
    Hit,
    Stagger,
    Reach,
    Shoot,
    Lift,
    Clinch,
    Knee,
    Shoulder,
    Hip,
    Reap,
    Double,
    Sprawl,
    Control,
    Ground,
    Bridge,
    Slam,
    Kick,
    Break,
    Rise,
    Slash,
    Cleave,
    Bash,
}

impl Action {
    pub fn spec(self, armed: bool) -> ActionSpec {
        specs::for_action(self, armed)
    }

    /// The first tick on which contact is possible.
    pub fn contact(self) -> Option<u16> {
        self.spec(false).contact
    }

    pub fn duration(self) -> u16 {
        self.spec(false).duration
    }

    pub fn reach(self) -> i32 {
        self.spec(false).reach
    }

    pub fn reversible(self) -> bool {
        matches!(
            self,
            Self::Shoulder | Self::Hip | Self::Reap | Self::Slam | Self::Knee
        )
    }

    /// The grip or entry has already been won. Score once on the impact,
    /// never on the selection button or on every grounded frame.
    pub fn impact(self) -> Option<u16> {
        self.spec(false).impact
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultKind {
    #[default]
    None,
    Landed,
    Missed,
    Blocked,
    Parried,
    Evaded,
    Gripped,
    Escaped,
    Reversed,
    Held,
}

/// Sequence distinguishes consecutive identical results, including in replays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Feedback {
    pub serial: u32,
    pub tick: u32,
    pub kind: ResultKind,
    pub action: Action,
    pub who: usize,
    pub points: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fighter {
    pub x: i32,
    pub health: u8,
    pub action: Action,
    pub age: u16,
    pub travel: i32,
    pub parry: u8,
    pub slip_delay: u8,
    cooldown: u8,
    chain: u8,
    expiry: u8,
    previous: u16,
    queue: u16,
    buffer: u8,
    resolved: bool,
    stopped_edges: u16,
    suppress_light: bool,
}

impl Fighter {
    pub fn guarding(&self) -> bool {
        self.previous & GUARD != 0
    }

    pub fn resolved(&self) -> bool {
        self.resolved
    }

    pub fn can_cancel(&self) -> bool {
        self.age < self.action.spec(true).cancel_before
    }

    // Keep edge-triggered controls pressed during a pause, even if they
    // were released before playback resumes.
    fn observe_stopped(&mut self, input: u16) {
        self.stopped_edges |= input & !self.previous;
        self.previous = input;
        if input & LIGHT == 0 {
            self.suppress_light = false;
        }
    }

    fn start(&mut self, action: Action) {
        self.action = action;
        self.age = 0;
        self.resolved = false;
        self.parry = 0;
        if !matches!(action, Action::Ready | Action::Jab | Action::Cross) {
            self.chain = 0;
        }
        if action != Action::Ready {
            self.buffer = 0;
        }
    }

    fn advance(&mut self, input: u16) -> u16 {
        let edge = (input & !self.previous) | std::mem::take(&mut self.stopped_edges);
        self.previous = input;
        if input & LIGHT == 0 {
            self.suppress_light = false;
        }
        self.age = self.age.saturating_add(1);
        self.parry = self.parry.saturating_sub(1);
        self.cooldown = self.cooldown.saturating_sub(1);
        self.slip_delay = self.slip_delay.saturating_sub(1);
        self.expiry = self.expiry.saturating_sub(1);
        if self.expiry == 0 {
            self.chain = 0;
        }
        self.buffer = self.buffer.saturating_sub(1);
        edge
    }

    fn command(&mut self, edge: u16, sign: i32, armed: bool) -> i32 {
        let keys = self.previous | edge;
        let end = self.action.duration();
        if end != 0 && self.age >= end {
            self.start(Action::Ready);
        }
        if edge & ATTACK != 0 {
            self.queue = keys;
            self.buffer = 8;
        }
        let mobile = matches!(self.action, Action::Ready | Action::Cover);
        // command runs after advance, so compare the age at which the
        // input was received (the preceding tick).
        let cancel_before = self.action.spec(armed).cancel_before;
        let can_cancel = armed && cancel_before > 0 && self.age <= cancel_before;
        if (mobile || can_cancel) && edge & EVADE != 0 && self.slip_delay == 0 {
            if can_cancel {
                self.suppress_light = keys & LIGHT != 0;
            }
            self.start(Action::Slip);
            self.slip_delay = 32;
        } else if (mobile && (keys & GUARD != 0 || self.parry > 0))
            || (can_cancel && edge & GUARD != 0)
        {
            // Preserve a short tap for the whole parry window even when
            // the key (or a touch on the pad) is already up next tick.
            if self.action != Action::Cover {
                if can_cancel {
                    self.suppress_light = keys & LIGHT != 0;
                }
                self.start(Action::Cover);
                if edge & GUARD != 0 && self.cooldown == 0 {
                    self.parry = 5;
                    self.cooldown = 19;
                }
            }
        } else if mobile {
            if self.action == Action::Cover {
                self.start(Action::Ready);
            }
            // Holding light can repeat attacks. After a feint, require a
            // new press so the canceled attack does not restart on release of guard.
            let request = if self.buffer > 0 {
                self.queue
            } else if armed && self.suppress_light {
                0
            } else {
                keys & (LIGHT | DOWN)
            };
            if armed {
                if request & GRAB != 0 {
                    self.start(Action::Bash);
                } else if request & HEAVY != 0 {
                    self.start(Action::Cleave);
                } else if request & LIGHT != 0 {
                    self.start(Action::Slash);
                }
            } else if request & GRAB != 0 {
                self.start(if request & DOWN != 0 {
                    Action::Shoot
                } else {
                    Action::Reach
                });
            } else if request & HEAVY != 0 {
                self.start(if request & DOWN != 0 {
                    Action::Lift
                } else {
                    Action::Uppercut
                });
            } else if request & LIGHT != 0 {
                let attack = if request & DOWN != 0 {
                    Action::BodyShot
                } else {
                    [Action::Jab, Action::Cross, Action::Hook][usize::from(self.chain)]
                };
                self.start(attack);
                self.chain = match attack {
                    Action::Jab => 1,
                    Action::Cross => 2,
                    _ => 0,
                };
                self.expiry = 27;
            }
        }
        let dir = i32::from(keys & RIGHT != 0) - i32::from(keys & LEFT != 0);
        self.action
            .spec(armed)
            .movement
            .displacement(self.age, dir, sign)
    }
}

/// During a two-body action both roles are bound to this one clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exchange {
    pub lead: usize,
    pub action: Action,
    pub age: u16,
    pub center: i32,
    pub sign: i32,
    pub counter: bool,
}

/// Exit positions and the displacement that keeps the pair inside the mat.
/// All three values are in the same millimetres as the fighters' positions.
pub struct Landing {
    lead: i32,
    other: i32,
    pub adjustment: i32,
}

impl Exchange {
    pub fn landing(self) -> Landing {
        let Self {
            action,
            center,
            sign,
            ..
        } = self;
        // Place the next pair of foot sockets away from the fallen body.
        // Shoulder throws turn both people, a bridge changes top control.
        let (advance, face, width) = match action {
            Action::Shoulder | Action::Hip => (-595, -sign, 1340),
            Action::Double | Action::Control | Action::Ground => (1480, sign, 1400),
            Action::Sprawl => (-120, sign, 1340),
            Action::Bridge => (-1480, -sign, 1400),
            Action::Slam => (60, sign, 1400),
            Action::Reap => (520, sign, 1400),
            Action::Kick => (185, sign, 1770),
            Action::Break => (0, sign, 1340),
            _ => (0, sign, 1050),
        };
        let limit = EDGE - width / 2;
        let natural = center + sign * advance;
        let mid = natural.clamp(-limit, limit);
        Landing {
            lead: mid - face * width / 2,
            other: mid + face * width / 2,
            adjustment: mid - natural,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bout {
    pub mode: Mode,
    pub armed: bool,
    pub tick: u32,
    pub players: [Fighter; 2],
    pub exchange: Option<Exchange>,
    pub feedback: Feedback,
    pub winner: Option<usize>,
    /// Whole simulation ticks remaining in the contact pause.
    pub hit_stop: u8,
    after_stop: Option<(usize, Action)>,
    opponent: opponent::Opponent,
}

impl Bout {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            armed: false,
            tick: 0,
            players: [-540, 540].map(|x| Fighter {
                x,
                health: 100,
                ..Fighter::default()
            }),
            exchange: None,
            feedback: Feedback::default(),
            winner: None,
            hit_stop: 0,
            after_stop: None,
            opponent: opponent::Opponent::default(),
        }
    }

    pub fn armed(mode: Mode) -> Self {
        let mut bout = Self::new(mode);
        bout.armed = true;
        bout.players[0].x = -750;
        bout.players[1].x = 750;
        bout
    }

    pub fn gap(&self) -> i32 {
        (self.players[0].x - self.players[1].x).abs()
    }

    pub fn facing(&self, who: usize) -> i32 {
        (self.players[1 - who].x - self.players[who].x).signum()
    }

    fn report(&mut self, who: usize, kind: ResultKind, action: Action, points: u8) {
        self.feedback = Feedback {
            serial: self.feedback.serial.wrapping_add(1),
            tick: self.tick,
            kind,
            action,
            who,
            points,
        };
    }

    fn hit(&mut self, who: usize, action: Action, blocked: bool) {
        let spec = action.spec(self.armed);
        let amount = if blocked {
            spec.blocked_damage
        } else {
            spec.damage
        };
        let target = &mut self.players[1 - who];
        if matches!(self.mode, Mode::Spar | Mode::Versus) {
            target.health = target.health.saturating_sub(amount);
        }
        self.report(
            who,
            if blocked {
                ResultKind::Blocked
            } else {
                ResultKind::Landed
            },
            action,
            amount,
        );
    }

    fn stop_at_contact(&mut self, ticks: u8, reaction: Option<(usize, Action)>) {
        if ticks == 0 {
            if let Some((who, action)) = reaction {
                self.players[who].start(action);
            }
        } else {
            self.hit_stop = ticks;
            self.after_stop = reaction;
        }
    }

    fn enter(&mut self, lead: usize, action: Action, center: i32, sign: i32, counter: bool) {
        for p in &mut self.players {
            p.start(action);
        }
        self.exchange = Some(Exchange {
            lead,
            action,
            age: 0,
            center,
            sign,
            counter,
        });
    }

    fn resolve(&mut self, who: usize) {
        let other = 1 - who;
        let attack = self.players[who].action;
        let target = self.players[other];
        let spec = attack.spec(self.armed);
        let Some([first, last]) = spec.active.filter(|_| spec.contact.is_some()) else {
            return;
        };
        let age = self.players[who].age;
        if self.players[who].resolved || !(first..=last).contains(&age) {
            return;
        }
        // A weapon can find a target throughout its active window. Only
        // record a miss after the last eligible tick has passed.
        let in_reach = self.gap() <= spec.reach;
        let evaded = target.action == Action::Slip && target.age < 7;
        if !evaded && !in_reach && age != last {
            return;
        }
        self.players[who].resolved = true;
        if evaded {
            self.report(other, ResultKind::Evaded, attack, 0);
        } else if !in_reach {
            self.report(who, ResultKind::Missed, attack, 0);
        } else if target.parry > 0 && attack == Action::Shoot {
            // A timed defense against a shot transfers the lead to the
            // defender. Holding guard still gives the shooter both legs.
            let center = (self.players[0].x + self.players[1].x) / 2;
            self.enter(other, Action::Sprawl, center, self.facing(other), true);
            self.report(other, ResultKind::Reversed, attack, 0);
        } else if target.parry > 0 {
            self.players[other].parry = 0;
            self.report(other, ResultKind::Parried, attack, 0);
            self.stop_at_contact(spec.parry_stop, Some((who, Action::Stagger)));
        } else {
            let guarding = target.action == Action::Cover;
            let (strike, reaction, guard_effect) = match spec.effect {
                Effect::Entry {
                    action,
                    guard_stops,
                } if !guarding || !guard_stops => {
                    let center = (self.players[0].x + self.players[1].x) / 2;
                    self.enter(who, action, center, self.facing(who), false);
                    if action == Action::Clinch {
                        self.report(who, ResultKind::Gripped, action, 0);
                    }
                    return;
                }
                Effect::Entry { action, .. } => (action, Action::Hit, GuardEffect::Block),
                Effect::Strike { reaction, guard } => (attack, reaction, guard),
                Effect::None => return,
            };
            let blocked = guarding && guard_effect == GuardEffect::Block;
            self.hit(who, strike, blocked);
            if blocked {
                self.stop_at_contact(spec.block_stop, None);
            } else {
                self.stop_at_contact(spec.hit_stop, Some((other, reaction)));
            }
        }
    }

    fn paired_step(&mut self, mut pair: Exchange, edge: [u16; 2]) {
        pair.age += 1;
        self.exchange = Some(pair);
        let Exchange {
            lead,
            action,
            center,
            sign,
            age,
            counter,
        } = pair;
        let other = 1 - lead;
        if action == Action::Clinch {
            // A defender can peel the grip before a throw. Holding a button
            // through the entry never escapes automatically.
            if age >= 4 && edge[other] & GRAB != 0 {
                self.report(other, ResultKind::Escaped, action, 0);
                self.enter(lead, Action::Break, center, sign, false);
            } else if age >= GRIP_END {
                self.enter(lead, Action::Break, center, sign, false);
            } else if age >= GRIP_OPEN {
                let request = edge[lead];
                let keys = self.players[lead].previous;
                let chosen = if request & HEAVY != 0 {
                    if keys & UP != 0 {
                        Action::Slam
                    } else if keys & DOWN != 0 {
                        Action::Reap
                    } else {
                        Action::Shoulder
                    }
                } else if request & LIGHT != 0 {
                    if keys & UP != 0 {
                        Action::Hip
                    } else {
                        Action::Knee
                    }
                } else if request & GRAB != 0 {
                    Action::Break
                } else {
                    return;
                };
                self.enter(lead, chosen, center, sign, false);
            }
            return;
        }
        if !counter
            && action.reversible()
            && (REVERSE_OPEN..=REVERSE_END).contains(&age)
            && edge[other] & GUARD != 0
        {
            self.report(other, ResultKind::Reversed, action, 0);
            self.enter(other, Action::Reap, center, -sign, true);
            return;
        }
        let control = action == Action::Control && (BRIDGE_OPEN..=BRIDGE_END).contains(&age);
        if control {
            // A bridge beats a simultaneous follow-up. A fresh strike commits
            // to a single exchange, with enough time for the bottom to cover.
            if edge[other] & GRAB != 0 {
                self.report(other, ResultKind::Reversed, action, 0);
                self.enter(other, Action::Bridge, center, -sign, true);
                return;
            }
            if edge[lead] & LIGHT != 0 {
                self.enter(lead, Action::Ground, center, sign, false);
                return;
            }
        }
        if action.impact() == Some(age) {
            let guarded = action == Action::Ground && self.players[other].guarding();
            self.hit(lead, action, guarded);
        }
        let release = control && edge[lead] & GRAB != 0;
        if !release && age < action.duration() {
            return;
        }
        if action == Action::Double && self.players[other].health != 0 {
            self.enter(lead, Action::Control, center, sign, false);
            self.report(lead, ResultKind::Held, action, 0);
            return;
        }
        let landing = pair.landing();
        self.players[lead].x = landing.lead;
        self.players[other].x = landing.other;
        self.exchange = None;
        let fall = matches!(
            action,
            Action::Shoulder
                | Action::Hip
                | Action::Ground
                | Action::Reap
                | Action::Slam
                | Action::Double
                | Action::Control
                | Action::Sprawl
                | Action::Bridge
        );
        self.players[other].start(if fall { Action::Rise } else { Action::Ready });
        self.players[lead].start(if fall { Action::Rise } else { Action::Ready });
    }

    fn move_free(&mut self, edge: [u16; 2]) {
        let sign = self.facing(0);
        let old = self.players.map(|p| p.x);
        for (i, key) in edge.into_iter().enumerate() {
            let delta = self.players[i].command(key, if i == 0 { sign } else { -sign }, self.armed);
            self.players[i].x = (self.players[i].x + delta).clamp(-EDGE, EDGE);
        }
        let space = if self.armed { ARMED_SPACE } else { SPACE };
        if self.gap() < space {
            let limit = EDGE - (space + 1) / 2;
            let mid = ((self.players[0].x + self.players[1].x) / 2).clamp(-limit, limit);
            self.players[0].x = mid - sign * (space / 2);
            self.players[1].x = self.players[0].x + sign * space;
        }
        for (p, from) in self.players.iter_mut().zip(old) {
            if matches!(p.action, Action::Cover | Action::Ready) {
                p.travel = p.travel.wrapping_add(p.x - from);
            }
        }
        // A simultaneous trade has one winner. Alternate initiative by tick
        // and re-read the interrupted action before settling the second hit.
        let first = (self.tick % 2) as usize;
        self.resolve(first);
        if self.exchange.is_none() && self.hit_stop == 0 {
            self.resolve(1 - first);
        }
    }

    pub fn step(&mut self, mut inputs: [u16; 2]) {
        if self.winner.is_some() {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        if self.hit_stop > 0 {
            self.players[0].observe_stopped(inputs[0]);
            if self.mode == Mode::Versus {
                self.players[1].observe_stopped(inputs[1]);
            }
            self.hit_stop -= 1;
            if self.hit_stop == 0 {
                if let Some((who, action)) = self.after_stop.take() {
                    self.players[who].start(action);
                }
                self.check_winner();
            }
            return;
        }
        if self.mode != Mode::Versus {
            inputs[1] = self
                .opponent
                .command(self.mode, self.players, self.exchange, self.armed);
        }
        let edge = [
            self.players[0].advance(inputs[0]),
            self.players[1].advance(inputs[1]),
        ];
        if let Some(pair) = self.exchange {
            self.paired_step(pair, edge);
        } else if self.players[0].action != Action::Rise
            || self.players[0].age >= Action::Rise.duration()
        {
            // Both bodies finish on the same beat. The player getting to
            // their feet cannot be trapped by repeated ground hits.
            self.move_free(edge);
        }
        self.check_winner();
    }

    fn check_winner(&mut self) {
        if self.exchange.is_none() && self.hit_stop == 0 {
            self.winner = self
                .players
                .iter()
                .position(|p| p.health == 0)
                .map(|i| 1 - i);
        }
    }
}
