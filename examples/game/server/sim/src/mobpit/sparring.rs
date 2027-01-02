//! Paired combat for the street and Open Mat at 30 Hz. All distances are in millimetres.
//! Inputs describe intent. The simulation owns reach, interruptions, damage
//! and who gets up on which side. No render frame or animation file can hit.
mod clothesline;
mod opponent;
pub use clothesline::Clothesline;
mod positions;
mod specs;
mod street;
pub use specs::{ActionSpec, Animation, Effect, Equipment, GuardEffect, HandPose, Ik, Movement};
#[cfg(test)]
mod tests;

pub const HZ: u16 = 30;
pub const EDGE: i32 = 2750;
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
pub const WRESTLE: u16 = 512;
pub const MODIFIER: u16 = 1024;
pub const INPUT_MASK: u16 = (MODIFIER << 1) - 1;
/// Internal replay marker. Never accepted from a player's command.
pub(super) const FINISH: u16 = INPUT_MASK + 1;
pub const DODGE_HOLD: u8 = 6;
pub const PARRY_TICKS: u8 = 5;
/// Nine ticks to react to a standing attack, as in street wrestling.
/// Throw escapes use their own window on entry, never on landing.
pub const WRESTLE_REVERSAL: u8 = 9;
const ATTACK: u16 = LIGHT | HEAVY | GRAB;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Mode {
    Practice,
    Counter,
    Spar,
    Versus,
    /// Live room owns health and stats; use the sparring partner's AI.
    Arena,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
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
    Whip,
    Mount,
    Clothesline,
}

impl Action {
    pub fn spec(self, armed: bool) -> ActionSpec {
        specs::for_action(self, armed)
    }

    /// The field controller gives contact a short shared pause. Lab
    /// programs recorded before it existed retain their original timing.
    fn combat_spec(self, armed: bool, wrestling: bool) -> ActionSpec {
        let mut spec = self.spec(armed);
        if wrestling && !armed {
            spec.hit_stop = match spec.damage {
                0 => 0,
                1..=8 => 1,
                9..=14 => 2,
                15..=22 => 3,
                _ => 4,
            };
            spec.parry_stop = 3;
            spec.block_stop = 2;
            spec.cancel_before = match self {
                Self::Uppercut | Self::Lift => 5,
                Self::BodyShot | Self::Hook => 3,
                _ => 0,
            };
        }
        spec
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

    /// A grounded release sends both actors through the get-up clock.
    pub fn ends_grounded(self) -> bool {
        matches!(
            self,
            Action::Shoulder
                | Action::Hip
                | Action::Ground
                | Action::Reap
                | Action::Slam
                | Action::Double
                | Action::Control
                | Action::Sprawl
                | Action::Bridge
        )
    }

    pub fn reversible(self) -> bool {
        matches!(
            self,
            Self::Shoulder | Self::Hip | Self::Reap | Self::Slam | Self::Knee | Self::Whip
        )
    }

    /// The grip or entry has already been won. Score once on the impact,
    /// never on the selection button or on every grounded frame.
    pub fn impact(self) -> Option<u16> {
        self.spec(false).impact
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Feedback {
    pub serial: u32,
    pub tick: u32,
    pub kind: ResultKind,
    pub action: Action,
    pub who: usize,
    pub points: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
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
    grapple_queue: u16,
    guard_hold: u8,
}

impl Fighter {
    pub fn guarding(&self) -> bool {
        self.previous & GUARD != 0
    }

    pub fn resolved(&self) -> bool {
        self.resolved
    }

    /// Cooldowns advance before the next command is evaluated.
    pub fn parry_ready(&self) -> bool {
        self.cooldown <= 1 && self.action != Action::Cover
    }

    fn cancel_window(&self) -> u16 {
        // Weapon actions and wrestling actions are disjoint. The flag
        // only opts unarmed actions in to the arena timing rules.
        let wrestling = self.previous & WRESTLE != 0;
        self.action.combat_spec(!wrestling, wrestling).cancel_before
    }

    pub fn can_cancel(&self) -> bool {
        self.age < self.cancel_window()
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
        if !matches!(
            (self.action, action),
            (Action::Reach, Action::Clinch) | (Action::Mount, Action::Control)
        ) {
            self.grapple_queue = 0;
        }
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

    // Capture exactly one fresh follow-up, with the directions that accompanied
    // the press, across the entry and the settling period of a clinch.
    fn queue_grapple(&mut self, edge: u16) {
        if self.grapple_queue == 0 && edge & ATTACK != 0 {
            self.grapple_queue = self.previous | edge;
        }
    }

    // A short defensive press is a reversal; an uninterrupted hold is a
    // dodge. When the reversal window is already open, resolve immediately.
    fn defense_edge(&mut self, edge: u16, immediate: bool) -> u16 {
        let mut result = edge & !GUARD;
        if edge & GUARD != 0 {
            self.guard_hold = 1;
            if immediate || self.previous & GUARD == 0 {
                result |= GUARD;
                self.guard_hold = DODGE_HOLD + 1;
            }
        } else if self.previous & GUARD == 0 {
            if (1..DODGE_HOLD).contains(&self.guard_hold) {
                result |= GUARD;
            }
            self.guard_hold = 0;
        } else if (1..DODGE_HOLD).contains(&self.guard_hold) {
            self.guard_hold += 1;
            if self.guard_hold == DODGE_HOLD {
                result |= EVADE;
                self.guard_hold += 1;
            }
        }
        result
    }

    fn command(&mut self, edge: u16, sign: i32, armed: bool, human: bool, street: bool) -> i32 {
        let wrestling = !armed && self.previous & WRESTLE != 0;
        let keys = if wrestling && human {
            (self.previous & !GUARD) | edge
        } else {
            self.previous | edge
        };
        if street {
            self.street_link(edge);
        }
        let end = self.action.duration();
        if end != 0 && self.age >= end {
            self.start(Action::Ready);
        }
        if wrestling && self.action == Action::Reach {
            self.queue_grapple(edge);
        } else if edge & ATTACK != 0 {
            self.queue = keys;
            self.buffer = self.buffer.max(8);
        }
        let mobile = matches!(self.action, Action::Ready | Action::Cover);
        // command runs after advance, so compare the age at which the
        // input was received (the preceding tick).
        let cancel_before = self.action.combat_spec(armed, wrestling).cancel_before;
        let can_cancel = cancel_before > 0 && self.age <= cancel_before;
        let reaching = street && self.action == Action::Reach && !self.resolved;
        if (mobile || can_cancel || reaching) && edge & EVADE != 0 && self.slip_delay == 0 {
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
                    self.parry = if wrestling && human {
                        WRESTLE_REVERSAL
                    } else {
                        PARRY_TICKS
                    };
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
            } else if (armed && self.suppress_light) || (wrestling && human) {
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
                self.start(
                    if request & DOWN != 0 || wrestling && request & MODIFIER != 0 {
                        Action::Shoot
                    } else {
                        Action::Reach
                    },
                );
            } else if request & HEAVY != 0 {
                self.start(
                    if request & DOWN != 0 || wrestling && request & MODIFIER != 0 {
                        Action::Lift
                    } else {
                        Action::Uppercut
                    },
                );
            } else if request & LIGHT != 0 {
                let attack = if request & DOWN != 0 || wrestling && request & MODIFIER != 0 {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Exchange {
    pub lead: usize,
    pub action: Action,
    pub age: u16,
    pub center: i32,
    pub sign: i32,
    pub counter: bool,
    /// Direction of a whip along the mat, independent of the entry facing.
    pub whip_direction: i32,
}

/// Exit positions and the displacement that keeps the pair inside the mat.
/// All three values are in the same millimetres as the fighters' positions.
#[derive(Clone, Copy)]
pub struct Landing {
    lead: i32,
    other: i32,
    pub adjustment: i32,
}

impl Landing {
    pub fn midpoint(self) -> i32 {
        (self.lead + self.other) / 2
    }
}

impl Exchange {
    pub fn landing(self) -> Landing {
        let Self {
            action,
            center,
            sign,
            whip_direction,
            ..
        } = self;
        let whip_direction = if whip_direction == 0 {
            sign
        } else {
            whip_direction
        };
        // Place the next pair of foot sockets away from the fallen body.
        // Shoulder throws turn both people, a bridge changes top control.
        let (advance, face, width) = match action {
            Action::Shoulder | Action::Hip => (-595, -sign, 1340),
            Action::Double => (1480, sign, 1400),
            Action::Mount | Action::Control | Action::Ground => (0, sign, 1400),
            Action::Sprawl => (-120, sign, 1340),
            Action::Bridge => (0, -sign, 1400),
            Action::Slam => (60, sign, 1400),
            Action::Reap => (520, sign, 1400),
            Action::Kick => (185, sign, 1770),
            Action::Break => (0, sign, 1340),
            Action::Whip => (600 * sign * whip_direction, whip_direction, 2000),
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

/// Only the resident remembers repeated techniques. The player can move
/// on to someone new without the whole street knowing their last move.
#[derive(Clone, Copy, Debug, Default)]
pub struct StreetMemory {
    pub responses: u16,
    last_throw: Option<(Action, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Bout {
    pub mode: Mode,
    pub armed: bool,
    pub tick: u32,
    pub players: [Fighter; 2],
    pub exchange: Option<Exchange>,
    pub run: Option<Clothesline>,
    pub feedback: Feedback,
    pub winner: Option<usize>,
    /// Whole simulation ticks remaining in the contact pause.
    pub hit_stop: u8,
    after_stop: Option<(usize, Action)>,
    opponent: opponent::Opponent,
}

impl Bout {
    /// A room checkpoint can be decoded from the wire before replay.
    /// Reject out-of-domain positions, roles and clocks before indexing.
    pub(super) fn valid_checkpoint(&self) -> bool {
        self.mode != Mode::Versus
            && self.run.is_none_or(Clothesline::valid)
            && self.feedback.who < 2
            && self.feedback.tick <= self.tick
            && self.winner.is_none_or(|who| who < 2)
            && self.after_stop.is_none_or(|(who, _)| who < 2)
            && self.players.iter().all(|p| (-EDGE..=EDGE).contains(&p.x))
            && self.exchange.is_none_or(|p| {
                p.lead < 2
                    && matches!(p.sign, -1 | 1)
                    && (-EDGE..=EDGE).contains(&p.center)
                    && (-1..=1).contains(&p.whip_direction)
                    && p.age < p.action.duration()
            })
    }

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
            run: None,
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

    /// Start one close contact in the street. Free movement between
    /// contacts belongs to the world. Preserve the time left on a combo
    /// and defensive cooldowns across a step away or a change of target.
    pub fn street(
        gap: i32,
        reply: Option<Action>,
        memory: StreetMemory,
        recent: Option<(Fighter, u8)>,
    ) -> Self {
        let mut b = Self::new(Mode::Arena);
        let half = (gap / 2).clamp(SPACE / 2, EDGE);
        b.players[0].x = -half;
        b.players[1].x = half;
        b.opponent.street = true;
        b.opponent.plan = usize::from(memory.responses.wrapping_add(u16::from(reply.is_some())));
        b.opponent.last_throw = memory.last_throw;
        if let Some((prev, elapsed)) = recent {
            let me = &mut b.players[0];
            me.expiry = prev.expiry.saturating_sub(elapsed);
            if me.expiry > 0 {
                me.chain = prev.chain;
            }
            me.cooldown = prev.cooldown.saturating_sub(elapsed);
            me.slip_delay = prev.slip_delay.saturating_sub(elapsed);
        }
        if let Some(a) = reply {
            b.players[1].start(a);
        }
        b
    }

    /// The city has checked the approach, velocity and landing space.
    pub fn running_strike(&mut self, pass: Clothesline) {
        self.run = Some(pass);
        self.players[0].start(Action::Clothesline);
    }

    /// A throw can be legal in a grip but have no safe landing on this
    /// street. Refuse it before the first lift. Keep the expired button
    /// edge and the original clock so the same input cannot retry forever.
    pub fn retain_street_grip(&mut self, previous: Option<Exchange>) -> bool {
        let (Some(mut grip), Some(next)) = (previous, self.exchange) else {
            return false;
        };
        if !self.opponent.street
            || grip.lead != 0
            || grip.action != Action::Clinch
            || next.age != 0
            || !matches!(
                next.action,
                Action::Shoulder | Action::Hip | Action::Double | Action::Slam | Action::Reap
            )
        {
            return false;
        }
        // enter() has already consumed and cleared the queued choice.
        grip.age += 1;
        for p in &mut self.players {
            p.action = Action::Clinch;
            p.age = grip.age;
        }
        self.exchange = Some(grip);
        true
    }

    pub fn street_memory(&self) -> StreetMemory {
        StreetMemory {
            responses: self.opponent.plan as u16,
            last_throw: self.opponent.last_throw,
        }
    }

    /// The player moved clear during the street windup. Keep the attack
    /// and its recovery visible, but never collide with the old position.
    pub fn missed_in_world(&mut self) {
        let incoming = self.players[1].action;
        if self.opponent.street && !self.players[1].resolved && incoming.contact().is_some() {
            self.players[1].resolved = true;
            self.report(1, ResultKind::Missed, incoming, 0);
        }
    }

    /// Give a live-room challenger time for their initial approach.
    pub fn delay_partner(&mut self, ticks: u16) {
        self.opponent.delay = ticks;
    }

    /// Extent of the current pair, including their landing during a
    /// throw. Street bystanders use this to keep clear of the landing.
    pub fn occupied(&self) -> [i32; 2] {
        let [a, b] = self.players.map(|p| p.x);
        let mut span = [a.min(b), a.max(b)];
        if let Some(pair) = self.exchange {
            let end = pair.landing();
            span[0] = span[0].min(end.lead).min(end.other);
            span[1] = span[1].max(end.lead).max(end.other);
        }
        span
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
        if self.opponent.street
            && who == 0
            && !blocked
            && (action == Action::Hook
                || matches!(action, Action::Uppercut | Action::BodyShot)
                    && self.feedback.who == 0
                    && self.feedback.kind == ResultKind::Landed
                    && self.tick.saturating_sub(self.feedback.tick) <= 27)
        {
            self.opponent.cover_up();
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

    fn pause_ticks(&self, ticks: u8) -> u8 {
        if self.opponent.street && self.run.is_none() {
            ticks.div_ceil(2)
        } else {
            ticks
        }
    }

    fn stop_at_contact(&mut self, ticks: u8, reaction: Option<(usize, Action)>) {
        let ticks = self.pause_ticks(ticks);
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
            whip_direction: 0,
        });
    }

    fn resolve(&mut self, who: usize) {
        let other = 1 - who;
        let attack = self.players[who].action;
        let target = self.players[other];
        let spec = attack.combat_spec(self.armed, self.players[who].previous & WRESTLE != 0);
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

    /// A reap or body slam leaves the legs in front of the thrower.
    /// Another grab after impact follows them down. A shoulder or hip throw
    /// lands behind the thrower and needs a different entry.
    pub fn mount_choice(&self) -> Option<bool> {
        let pair = self.exchange?;
        let top = self.players[pair.lead];
        (top.previous & WRESTLE != 0
            && matches!(pair.action, Action::Reap | Action::Slam)
            && pair.action.impact().is_some_and(|tick| pair.age >= tick)
            && self.players[1 - pair.lead].health > 0)
            .then_some(top.grapple_queue & GRAB != 0)
    }

    /// Practice tracks health inside the bout. In the city the room
    /// owns the pedestrian's health and confirms the knockout.
    pub fn spar_loser(&self) -> Option<usize> {
        if self.mode == Mode::Spar {
            self.players.iter().position(|p| p.health == 0)
        } else {
            None
        }
    }

    /// Keep a real kill visible through contact, the rest of a throw
    /// and a short settle. A standing fall needs the full 24 ticks.
    pub fn knockout_ticks(&self) -> u16 {
        let landing = self
            .exchange
            .filter(|p| p.action.ends_grounded())
            .map_or(0, |p| p.action.duration().saturating_sub(p.age));
        u16::from(self.hit_stop) + 24.max(landing + 17)
    }

    fn paired_step(&mut self, mut pair: Exchange, edge: [u16; 2], finished: bool) {
        pair.age += 1;
        self.exchange = Some(pair);
        let Exchange {
            lead,
            action,
            center,
            sign,
            age,
            counter,
            ..
        } = pair;
        let other = 1 - lead;
        if action == Action::Clinch {
            // A defender can peel the grip before a throw. Holding a button
            // through the entry never escapes automatically.
            if age >= 4 && edge[other] & GRAB != 0 {
                self.report(other, ResultKind::Escaped, action, 0);
                self.enter(lead, Action::Break, center, sign, false);
            } else if age >= GRIP_END
                || (self.opponent.street && lead == 0 && edge[lead] & EVADE != 0)
            {
                // The person who grabbed can let go without committing
                // to a throw or waiting for the entire selection window.
                self.enter(lead, Action::Break, center, sign, false);
            } else {
                let wrestling = self.players[lead].previous & WRESTLE != 0;
                let request = if wrestling {
                    self.players[lead].queue_grapple(edge[lead]);
                    self.players[lead].grapple_queue
                } else {
                    edge[lead] & ATTACK | self.players[lead].previous & (UP | DOWN)
                };
                if age < self.grip_open() {
                    return;
                }
                let direction = if request & (LEFT | RIGHT) != 0 {
                    i32::from(request & RIGHT != 0) - i32::from(request & LEFT != 0)
                } else if request & DOWN != 0 {
                    -sign
                } else {
                    sign
                };
                let horizontal = wrestling && request & (LEFT | RIGHT) != 0 && direction != 0;
                let chosen =
                    if wrestling && request & MODIFIER != 0 && request & (LIGHT | HEAVY) != 0 {
                        Action::Double
                    } else if request & HEAVY != 0 {
                        if request & UP != 0 || (horizontal && direction == sign) {
                            Action::Slam
                        } else if request & DOWN != 0 || horizontal {
                            Action::Reap
                        } else {
                            Action::Shoulder
                        }
                    } else if request & LIGHT != 0 {
                        if request & UP != 0 || horizontal {
                            Action::Hip
                        } else {
                            Action::Knee
                        }
                    } else if request & GRAB != 0 {
                        if wrestling {
                            Action::Whip
                        } else {
                            Action::Break
                        }
                    } else {
                        return;
                    };
                self.enter(lead, chosen, center, sign, false);
                if chosen == Action::Whip {
                    self.exchange.as_mut().unwrap().whip_direction =
                        if direction == 0 { sign } else { direction };
                }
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
        // Keep one new command made while settling into top control.
        // A button held from the shot is not a new press. The bottom
        // fighter must still time their bridge, which wins on a tie.
        let wrestling = self.players[lead].previous & WRESTLE != 0;
        if edge[lead] & GRAB != 0 && self.mount_choice().is_some() {
            self.players[lead].grapple_queue = GRAB;
        }
        if wrestling && action == Action::Mount {
            self.players[lead].queue_grapple(edge[lead] & (LIGHT | HEAVY));
        }
        if wrestling && action == Action::Control && age <= BRIDGE_END {
            self.players[lead].queue_grapple(edge[lead]);
        }
        let control = action == Action::Control && (BRIDGE_OPEN..=BRIDGE_END).contains(&age);
        let top = if wrestling {
            self.players[lead].grapple_queue
        } else {
            edge[lead]
        };
        if control {
            // A bridge beats a simultaneous follow-up. A fresh strike commits
            // to a single exchange, with enough time for the bottom to cover.
            if edge[other] & GRAB != 0 {
                self.report(other, ResultKind::Reversed, action, 0);
                self.enter(other, Action::Bridge, center, -sign, true);
                return;
            }
            let attacks = if wrestling { LIGHT | HEAVY } else { LIGHT };
            if top & attacks != 0 {
                self.enter(lead, Action::Ground, center, sign, false);
                return;
            }
        }
        if action.impact() == Some(age) {
            let guarded = action == Action::Ground && self.players[other].guarding();
            self.hit(lead, action, guarded);
            let spec = action.combat_spec(self.armed, wrestling);
            self.stop_at_contact(
                if guarded {
                    spec.block_stop
                } else {
                    spec.hit_stop
                },
                None,
            );
        }
        let push_off = self.pushing_off();
        let mount = self.mount_choice() == Some(true);
        // Follow a confirmed landing down while the knees are bent.
        // Waiting for the throw to finish would make the attacker stand
        // all the way up just to kneel over the very same person.
        // A slam lands flat. In the reap the receiver is still rolling
        // onto their back for another twelve ticks after that point.
        let follow = mount
            && self.opponent.street
            && action
                .impact()
                .is_some_and(|t| age >= t + if action == Action::Reap { 18 } else { 6 });
        let release = control && top & GRAB != 0 || push_off || follow;
        if !release && age < action.duration() {
            return;
        }
        let landing = pair.landing();
        // Ground work starts at the actual landing, including when a
        // takedown's forward travel was shortened at the edge of the mat.
        let midpoint = landing.midpoint();
        if !finished
            && !push_off
            && matches!(action, Action::Double | Action::Mount)
            && self.players[other].health != 0
        {
            self.enter(lead, Action::Control, midpoint, sign, false);
            self.report(lead, ResultKind::Held, action, 0);
            return;
        }
        if mount {
            // Begin from the two actual body centres. The midpoint still
            // names the same reserved patch of ground for control and rise.
            let at = self.room_positions();
            self.players[lead].x = at[lead];
            self.players[other].x = at[other];
            self.enter(lead, Action::Mount, midpoint, sign, false);
            return;
        }
        self.players[lead].x = landing.lead;
        self.players[other].x = landing.other;
        self.exchange = None;
        let fall = action.ends_grounded();
        self.players[other].start(if fall { Action::Rise } else { Action::Ready });
        self.players[lead].start(if fall { Action::Rise } else { Action::Ready });
    }

    fn move_free(&mut self, edge: [u16; 2]) {
        let sign = self.facing(0);
        let old = self.players.map(|p| p.x);
        for (i, key) in edge.into_iter().enumerate() {
            let human = i == 0 || self.mode == Mode::Versus;
            let delta = self.players[i].command(
                key,
                if i == 0 { sign } else { -sign },
                self.armed,
                human,
                self.opponent.street && i == 0,
            );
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
        let finished =
            self.spar_loser().is_some() || (self.mode == Mode::Arena && inputs[0] & FINISH != 0);
        inputs = inputs.map(|input| input & INPUT_MASK);
        if finished {
            // A final pose may continue through impact and recovery. Neither
            // a buffered strike nor a new AI plan can start after the kill.
            inputs = [inputs[0] & WRESTLE, 0];
            for p in &mut self.players {
                p.guard_hold = 0;
                p.buffer = 0;
                p.grapple_queue = 0;
                p.stopped_edges = 0;
            }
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
        if finished {
            inputs[1] = inputs[0] & WRESTLE;
        } else if self.mode != Mode::Versus {
            inputs[1] = self.opponent.command(
                self.mode,
                self.players,
                self.exchange,
                self.armed,
                inputs[0] & WRESTLE != 0,
            );
            if !self.armed {
                inputs[1] |= inputs[0] & WRESTLE;
            }
        }
        let mut edge = [
            self.players[0].advance(inputs[0]),
            self.players[1].advance(inputs[1]),
        ];
        for i in 0..2 {
            if self.armed || inputs[i] & WRESTLE == 0 || (i == 1 && self.mode != Mode::Versus) {
                self.players[i].guard_hold = 0;
                continue;
            }
            let immediate = if let Some(pair) = self.exchange {
                pair.lead != i
                    && !pair.counter
                    && pair.action.reversible()
                    && (REVERSE_OPEN..=REVERSE_END).contains(&(pair.age + 1))
            } else {
                let incoming = self.players[1 - i];
                // Age already advanced. The last cancellable frame
                // and contact itself still accept a defensive press.
                self.players[i].age <= self.players[i].cancel_window()
                    || !incoming.resolved
                        && incoming
                            .action
                            .contact()
                            .and_then(|cue| cue.checked_sub(incoming.age))
                            .is_some_and(|left| left < u16::from(WRESTLE_REVERSAL))
            };
            edge[i] = self.players[i].defense_edge(edge[i], immediate);
        }
        if let Some(pair) = self.exchange {
            self.paired_step(pair, edge, finished);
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
        // Stopping the clock on a decisive hit leaves a fist or sword
        // extended indefinitely. Keep both tracks running until the fall
        // has settled and the winner has blended back to a standing guard.
        if self.mode == Mode::Spar
            && (self.tick.saturating_sub(self.feedback.tick) < 30
                || self
                    .players
                    .iter()
                    .any(|p| p.action != Action::Ready || p.age < 8))
        {
            return;
        }
        if self.exchange.is_none() && self.hit_stop == 0 {
            self.winner = self
                .players
                .iter()
                .position(|p| p.health == 0)
                .map(|i| 1 - i);
        }
    }
}
