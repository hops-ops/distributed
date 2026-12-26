//! A flash observed from another streamed room keeps the world-space target
//! of its ignition. Only one directed channel and thunder source play at a time.
use distributed_game_world::weather::storm::{Strike, LEADER_TIME};
use game_sim::{
    grid,
    mobpit::{living, PitRoomContext},
};

#[derive(Clone, Copy)]
pub(crate) struct Flash {
    pub source: Strike,
    pub elevation: f64,
}

impl Flash {
    pub fn at_tree(
        room: &PitRoomContext,
        tree: [f32; 2],
        elevation: f32,
        strike: u32,
        epoch: u32,
        now: f64,
    ) -> Option<Self> {
        if strike == 0 || epoch.saturating_sub(strike) > 2 {
            return None;
        }
        let when = f64::from(strike);
        // Replication timestamps have whole-second precision. Start the
        // leader on receipt of a live event, while an older observation
        // can only light up its remaining afterglow.
        let time = if epoch == strike {
            (now + LEADER_TIME).clamp(when, when + 1. + LEADER_TIME)
        } else {
            when
        };
        Some(Self::contact(room, tree, elevation, strike, time))
    }

    /// Look ahead one second so the descending leader can be
    /// visible before the ignition reaches the room's observation stream.
    pub fn scheduled(
        room: &PitRoomContext,
        tree: [f32; 2],
        elevation: f32,
        second: u32,
    ) -> Option<(u32, Self)> {
        let event = living::orchard_strikes(room, tree, second.saturating_add(1))
            .into_iter()
            .flatten()
            .next_back()?;
        (second.saturating_sub(event) <= 2).then(|| {
            (
                event,
                Self::contact(room, tree, elevation, event, f64::from(event)),
            )
        })
    }

    fn contact(
        room: &PitRoomContext,
        tree: [f32; 2],
        elevation: f32,
        strike: u32,
        time: f64,
    ) -> Self {
        let (x, y) = (room.x, room.y);
        // The audio guest reads identifiers through f32. Unix seconds alone
        // lose distinct events to rounding and can silence a neighbouring bolt.
        let id = 1 + (grid::mix(room.seed ^ strike, 14018, x, y) & 0x00ff_ffff);
        let [x, y] = living::world(room, tree);
        Self {
            source: Strike {
                id,
                time,
                ground: [x, -y].into(),
                cloud: [x - 17., 72., -y + 9.].into(),
                strength: 1.,
            },
            elevation: f64::from(elevation),
        }
    }

    pub fn visible(
        flashes: impl Iterator<Item = Self>,
        observer: [f64; 2],
        seconds: f64,
    ) -> Option<Self> {
        let distance = |f: &Self| {
            let ground = f.source.ground;
            (ground.x - observer[0]).powi(2) + (ground.y + observer[1]).powi(2)
        };
        flashes
            .filter(|f| (-LEADER_TIME..2.4).contains(&(seconds - f.source.time)))
            .max_by(|a, b| {
                a.source
                    .time
                    .total_cmp(&b.source.time)
                    .then_with(|| distance(b).total_cmp(&distance(a)))
                    .then_with(|| a.source.id.cmp(&b.source.id))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleeping_rooms_leader_arrives_before_exactly_the_same_authority_strike() {
        let room = PitRoomContext {
            seed: 87120,
            x: -487_055,
            y: 46874,
        };
        let tree = [-7.5, 11.];
        let stamp = (1_798_012_000..1_798_018_000)
            .find(|&t| living::orchard_strikes(&room, tree, t).contains(&Some(t)))
            .unwrap();
        let (id, flash) = Flash::scheduled(&room, tree, 4.125, stamp - 1).unwrap();
        let t = f64::from(stamp);
        let observed = Flash::at_tree(&room, tree, 4.125, stamp, stamp, t + 0.35).unwrap();
        assert_eq!(id, stamp);
        assert_eq!(flash.source.id, observed.source.id);
        assert_eq!(flash.source.ground, observed.source.ground);
        assert!(Flash::visible([flash].into_iter(), [0.; 2], t - LEADER_TIME * 0.5).is_some());
        assert!(flash.source.at(t).impact > 0.99);
        assert!(Flash::scheduled(&room, tree, 4.125, stamp + 3).is_none());
    }

    #[test]
    fn delayed_leaders_keep_their_actual_tree_and_distinct_thunder_ids_across_the_gate() {
        let stamp = 1_798_011_560;
        let now = f64::from(stamp) + 0.82;
        let at = |x, dx| {
            let room = PitRoomContext { seed: 59, x, y: 27 };
            Flash::at_tree(&room, [dx, 3.], 1.5, stamp, stamp, now).unwrap()
        };
        let west = at(-3, 16.);
        let east = at(-2, -11.);
        assert_ne!(west.source.id as f32, east.source.id as f32);
        let eye = [-99., 1083.];
        let chosen = Flash::visible([east, west].into_iter(), eye, now + 0.06).unwrap();
        assert_eq!(chosen.source.ground.to_array(), [-104., -1083.]);
        assert_eq!(chosen.elevation, 1.5);
        assert!(chosen.source.at(now + LEADER_TIME).impact > 0.99);
        assert!(Flash::visible([west].into_iter(), eye, now + 3.).is_none());
    }
}
