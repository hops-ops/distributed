//! Contact heat and water move across live room boundaries on the survey
//! clock. Each room integrates its own fuel and wetness.
use super::*;
use crate::seams::{FireContact, FireContactSample};
use distributed_game_world::ecology::woodland::Contact;
use std::collections::BTreeSet;

pub(super) const DOUSE_RADIUS: f32 = 5.8;
pub(super) const SURVEY_MS: u64 = 250;

/// West, east, south and north in the local authority's coordinates.
const FACES: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
const MAX_LANES: u32 = ROOM_SIZE as u32;
const LANES: u64 = (1 << MAX_LANES) - 1;
/// Each fact describes one quarter-second of heat. Allow one extra
/// quarter for transport and the relative phase of neighbouring rooms.
const CONTACT_TICKS: u64 = 2;
const DOUSE_ORIGIN_MAX: f32 = ROOM_SIZE * 0.5 + rooms::PASSAGE;

#[derive(Default)]
struct Ingress {
    seen: (u64, u16),
    pending: [Option<FireContact>; (CONTACT_TICKS + 1) as usize],
}

impl Ingress {
    fn accept(&mut self, packet: FireContact, now: u64, latest_integrated: u64) {
        let tick = packet.tick;
        let clock = (tick, packet.revision);
        if clock <= self.seen
            || tick > now.saturating_add(1)
            || now >= tick.saturating_add(CONTACT_TICKS)
            || !packet.valid()
        {
            return;
        }
        let same_tick = self.seen.0 == tick;
        self.seen = clock;

        // A face losing support cancels unpaid exposures from that
        // episode. A correction to a tick already integrated may remove
        // lanes but may never supply another quarter of heat.
        for pending in self.pending.iter_mut().flatten() {
            pending.retain(&packet);
        }
        if packet.mask != 0
            && (!same_tick || self.pending.iter().flatten().any(|p| p.tick == tick))
            && tick.saturating_add(CONTACT_TICKS) > latest_integrated
        {
            self.pending[(tick % (CONTACT_TICKS + 1)) as usize] = Some(packet);
        }
    }

    fn take(&mut self, tick: u64) -> Vec<Contact> {
        let mut latest: Option<FireContact> = None;
        for slot in &mut self.pending {
            if slot.as_ref().is_some_and(|p| p.tick < tick) {
                let p = slot.take().expect("due contact");
                if tick - p.tick <= CONTACT_TICKS && latest.as_ref().is_none_or(|q| q.tick < p.tick)
                {
                    latest = Some(p);
                }
            }
        }
        latest.map_or_else(Vec::new, FireContact::contacts)
    }
}

#[derive(Default)]
struct Egress {
    tick: u64,
    revision: u16,
    mask: u64,
}

#[derive(Default)]
pub(super) struct FireSeams {
    /// Closest packets from the previous activation cannot kindle this one.
    activated: u64,
    ingress: [Ingress; 4],
    egress: [Egress; 4],
    pub(super) changed: bool,
    local_douses: Vec<[f32; 2]>,
    quench_count: u16,
    quench_tick: u64,
    seen_quenches: BTreeSet<(u64, (i32, i32), u16)>,
}

impl FireContact {
    fn new(tick: u64, revision: u16, mut contacts: Vec<Contact>) -> Self {
        contacts.sort_unstable_by_key(|source| source.lane);
        let mut mask = 0;
        let samples = contacts
            .into_iter()
            .map(|source| {
                mask |= 1 << source.lane;
                FireContactSample {
                    generation: source.generation,
                    age: source.age,
                    release: (source.release.clamp(0., 1.) * f32::from(u16::MAX))
                        .round()
                        .max(1.) as u16,
                    elevation: source.elevation,
                }
            })
            .collect();
        Self {
            tick,
            revision,
            mask,
            samples,
        }
    }

    fn valid(&self) -> bool {
        self.mask & !LANES == 0
            && self.mask.count_ones() as usize == self.samples.len()
            && self.samples.iter().all(|p| {
                p.age.is_finite() && p.age >= 0. && p.release != 0 && p.elevation.is_finite()
            })
    }

    fn retain(&mut self, update: &Self) {
        let mut had = self.mask;
        self.samples.retain(|old| {
            let lane = had.trailing_zeros();
            let bit = 1_u64 << lane;
            had &= !bit;
            let before = update.mask & (bit - 1);
            let still_present = update.mask & bit != 0
                && update
                    .samples
                    .get(before.count_ones() as usize)
                    .is_some_and(|new| old.generation == new.generation && new.age >= old.age);
            if !still_present {
                self.mask &= !bit;
            }
            still_present
        });
    }

    fn contacts(self) -> Vec<Contact> {
        (0..MAX_LANES)
            .filter(|&lane| self.mask & (1 << lane) != 0)
            .zip(self.samples)
            .map(|(lane, p)| Contact {
                lane: lane as u8,
                generation: p.generation,
                age: p.age,
                release: f32::from(p.release) / f32::from(u16::MAX),
                elevation: p.elevation,
            })
            .collect()
    }
}

impl FireSeams {
    pub(super) fn start_at(&mut self, tick: u64) {
        *self = Self {
            activated: tick,
            ..Self::default()
        };
    }

    pub(super) fn receive(
        &mut self,
        owner: (i32, i32),
        here: (i32, i32),
        packet: FireContact,
        now: u64,
        latest_integrated: u64,
    ) {
        let Some(edge) = FACES
            .iter()
            .position(|&(dx, dy)| owner == (here.0 + dx, here.1 + dy))
        else {
            return;
        };
        if packet.tick > self.activated {
            self.ingress[edge].accept(packet, now, latest_integrated);
        }
    }

    pub(super) fn apply(&mut self, woods: &mut Woodland, tick: u64, live_step: bool) {
        for (edge, ingress) in self.ingress.iter_mut().enumerate() {
            let contacts = ingress.take(tick);
            if !contacts.is_empty() && live_step {
                woods.receive_face(edge as u8, &contacts);
            }
        }
    }

    pub(super) fn queue_douse(&mut self, point: [f32; 2]) {
        if point.iter().all(|x| x.abs() <= DOUSE_ORIGIN_MAX)
            && point
                .iter()
                .any(|x| x.abs() > ROOM_SIZE * 0.5 - DOUSE_RADIUS)
        {
            self.local_douses.push(point);
        }
    }

    pub(super) fn accept_douse(
        &mut self,
        owner: (i32, i32),
        here: (i32, i32),
        point: [f32; 2],
        tick: u64,
        serial: u16,
        now: u64,
    ) -> Option<[f32; 2]> {
        if tick <= self.activated
            || tick > now.saturating_add(1)
            || now >= tick.saturating_add(CONTACT_TICKS)
            || point
                .iter()
                .any(|x| !x.is_finite() || x.abs() > DOUSE_ORIGIN_MAX)
        {
            return None;
        }
        let rel = (owner.0 - here.0, owner.1 - here.1);
        if rel == (0, 0) || rel.0.abs() > 1 || rel.1.abs() > 1 {
            return None;
        }
        let point = local_point(point, rel);
        self.seen_quenches
            .retain(|&(sent, ..)| now < sent.saturating_add(CONTACT_TICKS));
        (overlaps_outer_room(point) && self.seen_quenches.insert((tick, owner, serial)))
            .then_some(point)
    }

    pub(super) fn publish(
        &mut self,
        woods: &Woodland,
        room: (i32, i32),
        tick: u64,
        mut send: impl FnMut(String, PitMessage),
    ) {
        self.publish_douses(room, tick, &mut send);
        if !std::mem::take(&mut self.changed) {
            return;
        }
        for (edge, (dx, dy)) in FACES.into_iter().enumerate() {
            let previous = &mut self.egress[edge];
            let revision = if previous.tick == tick {
                previous.revision.saturating_add(1)
            } else {
                0
            };
            let contact = FireContact::new(tick, revision, woods.face(edge as u8));
            if contact.mask == previous.mask && (contact.mask == 0 || previous.tick == tick) {
                continue;
            }
            let Some(zone) = neighbour(room, dx, dy) else {
                continue;
            };
            *previous = Egress {
                tick,
                revision,
                mask: contact.mask,
            };
            send(zone, PitMessage::FireContact(contact));
        }
    }

    fn publish_douses(
        &mut self,
        room: (i32, i32),
        tick: u64,
        send: &mut impl FnMut(String, PitMessage),
    ) {
        if self.quench_tick != tick {
            self.quench_tick = tick;
            self.quench_count = 0;
        }
        for point in self.local_douses.drain(..) {
            let serial = self.quench_count;
            self.quench_count = self.quench_count.saturating_add(1);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if (dx, dy) == (0, 0) || !overlaps_outer_room(local_point(point, (-dx, -dy))) {
                        continue;
                    }
                    if let Some(zone) = neighbour(room, dx, dy) {
                        send(
                            zone,
                            PitMessage::FireDouse {
                                x: point[0],
                                y: point[1],
                                tick,
                                serial,
                            },
                        );
                    }
                }
            }
        }
    }
}

fn local_point([x, y]: [f32; 2], (dx, dy): (i32, i32)) -> [f32; 2] {
    [x + dx as f32 * ROOM_SIZE, y + dy as f32 * ROOM_SIZE]
}

fn overlaps_outer_room([x, y]: [f32; 2]) -> bool {
    let outside = |axis: f32| (axis.abs() - ROOM_SIZE * 0.5).max(0.);
    outside(x).hypot(outside(y)) < DOUSE_RADIUS
}

fn neighbour((x, y): (i32, i32), dx: i32, dy: i32) -> Option<String> {
    let room = (x + dx, y + dy);
    (room.0.abs().max(room.1.abs()) <= rooms::MAX_ROOM).then(|| room_zone(room))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(tick: u64, revision: u16, lanes: &[(u8, u16)]) -> FireContact {
        FireContact::new(
            tick,
            revision,
            lanes
                .iter()
                .map(|&(lane, generation)| Contact {
                    lane,
                    generation,
                    age: 0.5,
                    release: 0.75,
                    elevation: 0.1,
                })
                .collect(),
        )
    }

    #[test]
    fn exposure_is_applied_once_to_the_facing_side_from_a_signed_owner() {
        let mut seams = FireSeams::default();
        seams.start_at(100);
        let frame = packet(101, 0, &[(35, 9), (2, 7)]);
        for owner in [(-8, -6), (-8, -4), (-9, -5), (-8, -5)] {
            seams.receive(owner, (-7, -5), frame.clone(), 101, 100);
        }
        assert!(seams.ingress[0].take(101).is_empty());
        let received = seams.ingress[0].take(102);
        assert_eq!(
            received
                .iter()
                .map(|p| (p.lane, p.generation))
                .collect::<Vec<_>>(),
            vec![(2, 7), (35, 9)]
        );
        assert!(seams.ingress[1..]
            .iter_mut()
            .all(|i| i.take(102).is_empty()));
        seams.receive((-8, -5), (-7, -5), frame, 102, 102);
        assert!(seams.ingress[0].take(103).is_empty());

        // A new activation refuses delayed observations from the old one.
        seams.start_at(105);
        seams.receive((-8, -5), (-7, -5), packet(105, 0, &[(2, 8)]), 105, 105);
        assert!(seams.ingress[0].take(106).is_empty());
    }

    #[test]
    fn a_partial_cut_cancels_unpaid_lanes_without_resetting_the_live_arm() {
        let mut inbox = Ingress::default();
        inbox.accept(packet(111, 0, &[(3, 14), (4, 15)]), 111, 110);
        inbox.accept(packet(111, 1, &[(4, 15)]), 111, 111);
        inbox.accept(packet(111, 0, &[(3, 14), (4, 15)]), 111, 111);
        let sources = inbox.take(112);
        assert_eq!(
            (sources[0].lane, sources[0].generation, sources[0].age),
            (4, 15, 0.5)
        );
        assert_eq!(sources.len(), 1);

        // A receiver can already own the previous exposure when the stop
        // arrives. A same-tick correction never makes a second exposure.
        inbox.accept(packet(111, 2, &[(4, 15), (6, 12)]), 112, 112);
        assert!(inbox.take(113).is_empty());

        inbox.accept(packet(114, 0, &[(3, 17), (4, 15)]), 114, 114);
        inbox.accept(packet(115, 0, &[(3, 18), (4, 15)]), 115, 114);
        assert_eq!(
            inbox
                .take(115)
                .iter()
                .map(|p| (p.lane, p.generation))
                .collect::<Vec<_>>(),
            vec![(4, 15)]
        );
        assert_eq!(
            inbox
                .take(116)
                .iter()
                .map(|p| (p.lane, p.generation))
                .collect::<Vec<_>>(),
            vec![(3, 18), (4, 15)]
        );
        inbox.accept(packet(118, 0, &[(2, 3)]), 118, 118);
        assert!(inbox.take(121).is_empty());
    }

    #[test]
    fn the_water_disk_is_one_shot_in_neighbour_local_coordinates() {
        let mut seams = FireSeams::default();
        seams.start_at(100);
        let mut sent = Vec::new();
        seams.queue_douse([18., 18.]);
        seams.publish_douses((-8, -5), 101, &mut |to, message| sent.push((to, message)));
        assert_eq!(
            sent.iter()
                .map(|(room, _)| room.as_str())
                .collect::<Vec<_>>(),
            vec!["pit.-8.-4", "pit.-7.-5", "pit.-7.-4"]
        );
        assert_eq!(
            seams.accept_douse((-8, -5), (-7, -4), [18., 18.], 101, 0, 101),
            Some([-22., -22.])
        );
        assert_eq!(
            seams.accept_douse((-8, -5), (-7, -4), [18., 18.], 101, 0, 101),
            None
        );
        for (owner, point, tick) in [
            ((-8, -5), [12., 12.], 101),
            ((-8, -5), [f32::NAN, 18.], 101),
            ((-9, -5), [18., 18.], 101),
            ((-8, -5), [18., 18.], 98),
            ((-8, -5), [18., 18.], 104),
        ] {
            assert_eq!(
                seams.accept_douse(owner, (-7, -4), point, tick, 1, 101),
                None
            );
        }
        assert!(seams.local_douses.is_empty());
    }
}
