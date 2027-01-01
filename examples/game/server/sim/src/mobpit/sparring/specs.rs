//! Shared action descriptions for simulation and pose playback. The server
//! owns scoring windows and displacement. The renderer selects a pose and
//! equips the same hands using these definitions.
use super::{Action, BRIDGE_END, GRIP_END};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Animation {
    Existing,
    SwordGuard,
    ShieldCover,
    SwordSlash,
    SwordCleave,
    ShieldBash,
    ArmedReaction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Equipment {
    None,
    SwordShield,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandPose {
    Fist,
    Grip,
    Open,
    Authored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ik {
    Existing,
    Weapon,
    Shield,
    Feet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    Stationary,
    Walk { speed: i32 },
    Recoil { speed: i32, ticks: u16 },
    Lunge { speed: i32, ticks: u16 },
}

impl Movement {
    pub(super) fn displacement(self, age: u16, direction: i32, facing: i32) -> i32 {
        match self {
            Self::Walk { speed } => direction * speed,
            Self::Recoil { speed, ticks } if age < ticks => -facing * speed,
            Self::Lunge { speed, ticks } if age < ticks => facing * speed,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardEffect {
    Block,
    Break,
}

/// Gameplay resolution at contact. Paired actions resolve their own
/// authored impact after an entry has already succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Strike {
        reaction: Action,
        guard: GuardEffect,
    },
    Entry {
        action: Action,
        guard_stops: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub animation: Animation,
    pub equipment: Equipment,
    /// Right and left hand in that order.
    pub hands: [HandPose; 2],
    pub ik: Ik,
    pub duration: u16,
    pub contact: Option<u16>,
    pub impact: Option<u16>,
    /// Inclusive scoring window. A contact is settled at most once.
    pub active: Option<[u16; 2]>,
    pub reach: i32,
    pub damage: u8,
    pub blocked_damage: u8,
    /// A defensive edge may cancel before this age. Zero means committed.
    pub cancel_before: u16,
    pub hit_stop: u8,
    pub block_stop: u8,
    pub parry_stop: u8,
    pub movement: Movement,
    pub effect: Effect,
}

impl ActionSpec {
    const fn new(duration: u16) -> Self {
        Self {
            animation: Animation::Existing,
            equipment: Equipment::None,
            hands: [HandPose::Authored; 2],
            ik: Ik::Existing,
            duration,
            contact: None,
            impact: None,
            active: None,
            reach: 0,
            damage: 0,
            blocked_damage: 0,
            cancel_before: 0,
            hit_stop: 0,
            block_stop: 0,
            parry_stop: 0,
            movement: Movement::Stationary,
            effect: Effect::None,
        }
    }

    const fn attack(duration: u16, cue: u16, reach: i32, damage: u8, reaction: Action) -> Self {
        Self {
            contact: Some(cue),
            active: Some([cue, cue]),
            reach,
            damage,
            blocked_damage: damage / 4,
            movement: Movement::Lunge {
                speed: 18,
                ticks: 5,
            },
            effect: Effect::Strike {
                reaction,
                guard: GuardEffect::Block,
            },
            hands: [HandPose::Fist; 2],
            ..Self::new(duration)
        }
    }

    const fn entry(duration: u16, cue: u16, reach: i32, action: Action, guard_stops: bool) -> Self {
        Self {
            contact: Some(cue),
            active: Some([cue, cue]),
            reach,
            movement: Movement::Lunge {
                speed: 18,
                ticks: 5,
            },
            effect: Effect::Entry {
                action,
                guard_stops,
            },
            ..Self::new(duration)
        }
    }

    const fn exchange(duration: u16, cue: u16, damage: u8) -> Self {
        Self {
            impact: Some(cue),
            active: Some([cue, cue]),
            damage,
            blocked_damage: damage / 4,
            ..Self::new(duration)
        }
    }

    fn equipped(mut self, animation: Animation, ik: Ik) -> Self {
        self.animation = animation;
        self.equipment = Equipment::SwordShield;
        self.ik = ik;
        self.hands = [HandPose::Grip; 2];
        self
    }

    fn weapon(mut self, animation: Animation, ik: Ik, guard: GuardEffect) -> Self {
        let first = self.contact.expect("weapon attack has a cue");
        self.active = Some([first, first + 2]);
        self.blocked_damage = 0;
        self.block_stop = 3;
        self.parry_stop = 5;
        if let Effect::Strike { reaction, .. } = self.effect {
            self.effect = Effect::Strike { reaction, guard };
        }
        self.equipped(animation, ik)
    }
}

pub(super) fn for_action(action: Action, armed: bool) -> ActionSpec {
    use Action::*;
    let spec = match action {
        Ready => ActionSpec {
            hands: [HandPose::Fist; 2],
            movement: Movement::Walk { speed: 55 },
            ..ActionSpec::new(0)
        },
        Cover => ActionSpec {
            hands: [HandPose::Fist; 2],
            movement: Movement::Walk { speed: 23 },
            ..ActionSpec::new(0)
        },
        Jab => ActionSpec::attack(14, 7, 1190, 7, Hit),
        Cross => ActionSpec::attack(15, 8, 1190, 9, Hit),
        Hook => ActionSpec::attack(20, 9, 1100, 13, Hit),
        Clothesline => ActionSpec::attack(
            super::Clothesline::RELEASE + 1,
            super::Clothesline::CONTACT,
            i32::from(super::Clothesline::MAX_GAP),
            18,
            Stagger,
        ),
        Uppercut => ActionSpec::attack(26, 14, 1060, 16, Hit),
        BodyShot => ActionSpec::attack(25, 11, 1060, 11, Fold),
        Fold => ActionSpec {
            movement: Movement::Recoil {
                speed: 14,
                ticks: 4,
            },
            ..ActionSpec::new(14)
        },
        Slip => ActionSpec {
            movement: Movement::Recoil {
                speed: 79,
                ticks: 7,
            },
            ..ActionSpec::new(16)
        },
        Hit => ActionSpec {
            movement: Movement::Recoil {
                speed: 14,
                ticks: 4,
            },
            ..ActionSpec::new(10)
        },
        Stagger => ActionSpec {
            movement: Movement::Recoil {
                speed: 31,
                ticks: 6,
            },
            ..ActionSpec::new(19)
        },
        Reach => ActionSpec::entry(21, 10, 1240, Clinch, false),
        Shoot => ActionSpec::entry(25, 13, 1480, Double, false),
        Lift => ActionSpec::entry(25, 12, 1500, Kick, true),
        Clinch => ActionSpec::new(GRIP_END),
        Knee => ActionSpec::exchange(30, 15, 13),
        Shoulder => ActionSpec::exchange(55, 36, 24),
        Hip => ActionSpec::exchange(49, 33, 21),
        Reap => ActionSpec::exchange(51, 28, 20),
        Double => ActionSpec::exchange(43, 27, 16),
        Sprawl => ActionSpec::exchange(32, 14, 6),
        Mount => ActionSpec::new(24),
        Control => ActionSpec::new(BRIDGE_END + 1),
        Ground => ActionSpec::exchange(30, 18, 10),
        Bridge => ActionSpec::exchange(53, 31, 9),
        Slam => ActionSpec::exchange(72, 51, 28),
        Kick => ActionSpec::exchange(24, 5, 10),
        Break => ActionSpec::new(15),
        Whip => ActionSpec::exchange(36, 22, 0),
        Rise => ActionSpec::new(35),
        Slash => ActionSpec {
            cancel_before: 4,
            hit_stop: 4,
            ..ActionSpec::attack(22, 9, 1650, 12, Hit)
        }
        .weapon(Animation::SwordSlash, Ik::Weapon, GuardEffect::Block),
        Cleave => ActionSpec {
            cancel_before: 7,
            hit_stop: 6,
            ..ActionSpec::attack(32, 15, 1750, 20, Stagger)
        }
        .weapon(Animation::SwordCleave, Ik::Weapon, GuardEffect::Block),
        Bash => ActionSpec {
            cancel_before: 3,
            hit_stop: 4,
            movement: Movement::Lunge {
                speed: 45,
                ticks: 5,
            },
            ..ActionSpec::attack(22, 8, 1200, 8, Stagger)
        }
        .weapon(Animation::ShieldBash, Ik::Shield, GuardEffect::Break),
    };
    if armed {
        match action {
            Ready => spec.equipped(Animation::SwordGuard, Ik::Feet),
            Cover => spec.equipped(Animation::ShieldCover, Ik::Shield),
            Hit | Stagger | Slip => spec.equipped(Animation::ArmedReaction, Ik::Feet),
            _ => spec,
        }
    } else {
        spec
    }
}
