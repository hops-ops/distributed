//! What a shared frame says is issued to its subscribers in tokens, once for all
//! who have one token scope: one person in two tabs, or an anonymous crowd.
//!
//! It is kept for those of the scope who have yet to come for the frame, and for
//! nobody else. Each subscriber knows the last frame it came for, and has come
//! for one whether it had a use for it or not. One who leaves comes no more, and
//! one who joins does not come for what was published before. So an idle read
//! keeps nothing, and what a slow subscriber has yet to take keeps at most one
//! frame for its own scope, and none for others.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::graphql::protocol::OpaqueProtocolToken;

/// The token scopes in which one read is followed. A scope is a whole token, a
/// MAC over all that the tokens of its subscribers are bound to: whoever has an
/// equal one may have what was issued for it, and nobody else does.
pub(super) struct Scopes<I> {
    /// How many frames were published, which is the number of the latest.
    published: u64,
    of: HashMap<Arc<OpaqueProtocolToken>, Scope<I>>,
}

struct Scope<I> {
    subscribers: usize,
    /// The latest frame that one of them came for or left.
    frame: u64,
    /// How many of them have yet to come for it.
    coming: usize,
    /// It in their tokens, for these.
    issued: Option<Arc<OnceLock<I>>>,
}

impl<I> Default for Scopes<I> {
    fn default() -> Self {
        Self {
            published: 0,
            of: HashMap::new(),
        }
    }
}

impl<I> Scopes<I> {
    /// The number of a frame that is about to be sent.
    pub(super) fn publish(&mut self) -> u64 {
        self.published += 1;
        self.published
    }

    /// One more subscriber, who follows the frames already, has `scope`: the last
    /// frame that it does not come for.
    pub(super) fn join(&mut self, scope: &Arc<OpaqueProtocolToken>) -> u64 {
        let of = self.of.entry(Arc::clone(scope)).or_insert(Scope {
            subscribers: 0,
            frame: self.published,
            coming: 0,
            issued: None,
        });
        of.reach(self.published);
        of.subscribers += 1;
        self.published
    }

    /// A subscriber who came for frame `seen` last comes for `frame`: where that
    /// is, or will be, in the tokens of `scope`.
    pub(super) fn come(
        &mut self,
        scope: &Arc<OpaqueProtocolToken>,
        seen: u64,
        frame: u64,
    ) -> Arc<OnceLock<I>> {
        let Some(of) = self.of.get_mut(scope) else {
            return Arc::default();
        };
        of.reach(frame);
        if frame < of.frame {
            // Others are at a later one, which this subscriber has yet to take.
            return Arc::default();
        }
        of.done(seen);
        match of.coming {
            0 => of.issued.take().unwrap_or_default(),
            _ => Arc::clone(of.issued.get_or_insert_default()),
        }
    }

    /// A subscriber who came for frame `seen` last is gone.
    pub(super) fn leave(&mut self, scope: &Arc<OpaqueProtocolToken>, seen: u64) {
        let Some(of) = self.of.get_mut(scope) else {
            return;
        };
        of.reach(self.published);
        of.done(seen);
        of.subscribers -= 1;
        if of.subscribers == 0 {
            self.of.remove(scope);
        } else if of.coming == 0 {
            of.issued = None;
        }
    }

    /// For how many scopes a frame is kept in their tokens.
    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.of.values().filter(|of| of.issued.is_some()).count()
    }

    #[cfg(test)]
    pub(super) fn subscribers(&self) -> usize {
        self.of.values().map(|of| of.subscribers).sum()
    }
}

impl<I> Scope<I> {
    /// `frame` was published. If that is news here, all have yet to come for it.
    fn reach(&mut self, frame: u64) {
        if self.frame < frame {
            self.frame = frame;
            self.coming = self.subscribers;
            self.issued = None;
        }
    }

    /// One who came for `seen` last does not come for the latest any more.
    fn done(&mut self, seen: u64) {
        if seen < self.frame {
            self.coming -= 1;
        }
    }
}

#[cfg(test)]
mod tests;
