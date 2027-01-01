//! Subscribers of a few scopes join, take frames late, skip them and leave, in
//! any order, against a model that looks at all of them each time.

use std::collections::BTreeSet;

use super::*;
use crate::graphql::subscribe::tests::scope;

const SCOPES: usize = 3;

struct Subscriber {
    of: usize,
    seen: u64,
    /// What waits in its channel, which has room for the latest frame.
    channel: Option<u64>,
    /// What it has taken from there and not come for yet.
    hand: Option<u64>,
}

struct Model {
    tokens: [Arc<OpaqueProtocolToken>; SCOPES],
    scopes: Scopes<(usize, u64)>,
    subscribers: Vec<Subscriber>,
    /// Which frames were issued to which scope.
    issued: BTreeSet<(usize, u64)>,
    /// The latest that somebody of each scope came for or left.
    known: [u64; SCOPES],
}

impl Model {
    fn join(&mut self, of: usize) {
        let seen = self.scopes.join(&self.tokens[of]);
        self.known[of] = seen;
        self.subscribers.push(Subscriber {
            of,
            seen,
            channel: None,
            hand: None,
        });
    }

    fn come(&mut self, who: usize, frame: u64, uses_it: bool) {
        let Subscriber { of, seen, .. } = self.subscribers[who];
        self.subscribers[who].seen = frame;
        let place = self.scopes.come(&self.tokens[of], seen, frame);
        self.known[of] = self.known[of].max(frame);
        if !uses_it {
            return;
        }
        let mut again = false;
        let issued = *place.get_or_init(|| {
            again = !self.issued.insert((of, frame));
            (of, frame)
        });
        assert_eq!(issued, (of, frame), "of its own scope and frame");
        // Once, but for one who is behind the others of its scope, or who joined
        // as the frame was sent and gets it all the same.
        assert!(!again || frame < self.known[of] || seen == frame);
    }

    /// Kept is what somebody has yet to come for, and nothing else.
    fn check(&self) {
        for (of, token) in self.tokens.iter().enumerate() {
            let subscribers = self.subscribers.iter().filter(|one| one.of == of);
            let coming = subscribers.clone().filter(|one| one.seen < self.known[of]);
            let coming = coming.count();
            let Some(scope) = self.scopes.of.get(token) else {
                assert_eq!(subscribers.count(), 0);
                continue;
            };
            assert_eq!(scope.subscribers, subscribers.count());
            assert_eq!((scope.frame, scope.coming), (self.known[of], coming));
            assert!(scope.issued.is_none() || coming > 0);
        }
    }
}

#[test]
fn a_frame_is_issued_once_and_kept_for_those_who_come() {
    // A small generator of its own: the same steps each time.
    let mut state = 647_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let mut model = Model {
        tokens: std::array::from_fn(scope),
        scopes: Scopes::default(),
        subscribers: Vec::new(),
        issued: BTreeSet::new(),
        known: [0; SCOPES],
    };
    let mut kept = 0;
    for _ in 0..100_000 {
        let who = below(model.subscribers.len().max(1));
        match below(12) {
            0 if model.subscribers.len() < 12 => model.join(below(SCOPES)),
            1 if !model.subscribers.is_empty() => {
                let left = model.subscribers.swap_remove(who);
                model.scopes.leave(&model.tokens[left.of], left.seen);
                model.known[left.of] = model.scopes.published;
            }
            2 => {
                let frame = model.scopes.publish();
                if below(4) == 0 {
                    // Between the two steps: it follows the frames already.
                    model.join(below(SCOPES));
                }
                for one in &mut model.subscribers {
                    one.channel = Some(frame);
                }
            }
            _ if model.subscribers.is_empty() => {}
            turn => {
                let one = &mut model.subscribers[who];
                match one.hand.take() {
                    None => one.hand = one.channel.take(),
                    Some(frame) => model.come(who, frame, turn > 3),
                }
            }
        }
        model.check();
        kept += model.scopes.kept();
    }
    assert!(kept > 10_000, "it was put to the test");
    assert!(model.issued.len() > 10_000);
}
