//! A kill may settle outside the player's current room. Carry the cell
//! receipt back to its verified owner, including across a recent handoff.
//! Only the killing room writes the fact. The Crawler remains the source
//! of truth when the destination is asleep or the player has gone offline.
use super::*;
use mobpit_crawler::training::Bonds;

/// The result to show one player. Identity travels solely in the envelope.
#[derive(Debug, Clone, Default, PartialEq, GameRecord)]
pub struct KillUpdate {
    key: String,
    xp: u32,
    total_xp: u64,
    kills: u32,
    level: u32,
    bonds: Bonds,
    replayed: bool,
    waited_ms: u32,
    x: f32,
    y: f32,
    error: Option<String>,
    attempts: u32,
    hops: u8,
}

impl MobPit {
    pub(super) fn settle_kill(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        if matches!(&settlement.outcome, FactOutcome::Committed(_)) {
            self.committed += 1;
        }
        let Some(pending) = self.pending.remove(&settlement.key) else {
            return;
        };
        let mut update = KillUpdate {
            key: settlement.key,
            waited_ms: ctx
                .now()
                .saturating_sub(pending.emitted)
                .as_millis()
                .min(u128::from(u32::MAX)) as u32,
            x: pending.x,
            y: pending.y,
            ..Default::default()
        };
        match settlement.outcome {
            FactOutcome::Committed(receipt) => {
                let Ok(kill) = receipt.payload_as::<KillReceipt>() else {
                    return;
                };
                if kill.crawler != pending.principal.as_str() {
                    return;
                }
                update.xp = kill.xp;
                update.total_xp = kill.total_xp;
                update.kills = kill.kills;
                update.level = kill.level;
                update.bonds = kill.bonds;
                update.replayed = receipt.replayed;
            }
            FactOutcome::Failed { error, attempts } => {
                update.error = Some(format!("{error:?}"));
                update.attempts = attempts;
            }
        }
        self.deliver_kill(ctx, &pending.principal, pending.reply, update);
    }

    pub(super) fn receive_kill(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        from: &ZoneSender,
        update: KillUpdate,
    ) {
        if let Some(principal) = &from.principal {
            if parse_room(&from.zone).is_some() && (1..=2).contains(&update.hops) {
                self.deliver_kill(ctx, principal, None, update);
            }
        }
    }

    fn deliver_kill(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        principal: &VerifiedPrincipal,
        reply: Option<String>,
        mut update: KillUpdate,
    ) {
        if let Some(id) = self.player_by_principal(principal.as_str()) {
            if let Some(p) = self.players.get_mut(&id).filter(|p| !p.leaving) {
                let ok = update.error.is_none();
                if ok {
                    p.level = p.level.max(update.level);
                    p.pet.training.earned(ctx, id, update.bonds);
                    p.wardrobe.earned(ctx, id, update.kills);
                }
                ctx.send(
                    id,
                    &PitEvent::Saved {
                        key: update.key,
                        ok,
                        replayed: update.replayed,
                        xp: update.xp,
                        total_xp: update.total_xp,
                        kills: update.kills,
                        level: update.level,
                        waited_ms: update.waited_ms,
                        x: update.x,
                        y: update.y,
                        error: update.error,
                        attempts: update.attempts,
                    },
                );
                // A late receipt still acknowledges its own key but cannot
                // replace a newer profile or another pet's progress.
                if ok && update.kills >= p.wardrobe.current.kills {
                    ctx.send(
                        id,
                        &Self::profile_event(
                            update.total_xp,
                            update.level,
                            update.kills,
                            "settled",
                        ),
                    );
                }
                return;
            }
        }
        // One direct trip to the firing room, plus one redirection if the
        // shooter walked through a door while the shot was in flight.
        if update.hops >= 2 {
            return;
        }
        let (x, y) = self.room.room;
        let target = reply.filter(|to| to != ctx.zone_id()).or_else(|| {
            let moved = self
                .departed
                .iter()
                .rev()
                .find(|d| d.principal == principal.as_str())?;
            Some(room_zone((x + moved.step.0, y + moved.step.1)))
        });
        let Some(to) = target else { return };
        let Some((rx, ry)) = parse_room(&to) else {
            return;
        };
        update.x += (x as f32 - rx as f32) * rooms::ROOM_SIZE;
        update.y += (y as f32 - ry as f32) * rooms::ROOM_SIZE;
        update.hops += 1;
        ctx.send_zone_as(principal, &to, &PitMessage::KillSettled(update));
    }
}
