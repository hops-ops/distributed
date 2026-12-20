//! P2 zone runtime behaviour: lifecycle, cadence, tiers, inputs,
//! determinism and non-blocking facts.

#[path = "../support/arena.rs"]
mod arena;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arena::{Arena, ArenaConfig};
use distributed_game::protocol::{error, ServerMessage};
use distributed_game::{
    fact_channel, ClientId, ClientMirror, EmitError, Fact, FactError, FactOutcome, FactReceipt,
    FactSink, HostConfig, InputCreditState, InputCredits, LeaveReason, ManualClock, MemoryFactSink,
    Outbound, PushOutcome, RetryPolicy, Role, SystemClock, TicketClaims, Tier, Transfer, ZoneHost,
};

const MS: fn(u64) -> Duration = Duration::from_millis;

fn claims(principal: &str, zone: &str) -> TicketClaims {
    TicketClaims {
        principal: principal.into(),
        zone: zone.into(),
        expires_at: u64::MAX,
        nonce: format!("n-{principal}"),
        role: Role::Player,
        name: None,
        extensions: Default::default(),
        wake: false,
    }
}

fn host(config: HostConfig, clock: &ManualClock, cfg: ArenaConfig) -> ZoneHost<Arena> {
    ZoneHost::new("z1", config, Arc::new(clock.clone()), cfg)
}

fn frames_for(out: &[Outbound], client: ClientId) -> Vec<Vec<u8>> {
    out.iter()
        .filter_map(|o| match o {
            Outbound::Frame { client: c, frame } if *c == client => Some(frame.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn lifecycle_hooks_capacity_and_auth() {
    let clock = ManualClock::new();
    let config = HostConfig {
        max_players: 2,
        ..HostConfig::default()
    };
    let mut h = host(
        config,
        &clock,
        ArenaConfig {
            reject_principal: Some("mallory".into()),
            spawn_every: Some(MS(100)),
            ..Default::default()
        },
    );
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    let err = h.join(&claims("mallory", "z1"), 0, "").unwrap_err();
    assert_eq!(err.code, error::REJECTED);
    let err = h.join(&claims("bob", "other-zone"), 0, "").unwrap_err();
    assert_eq!(err.code, error::UNAUTHORIZED);
    h.join(&claims("bob", "z1"), 0, "").unwrap();
    let err = h.join(&claims("carol", "z1"), 0, "").unwrap_err();
    assert_eq!(err.code, error::ZONE_FULL);

    // Welcome is the first frame for a joined client.
    let out = h.drain_outbound();
    let mut mirror = ClientMirror::new();
    let first = frames_for(&out, a.client).remove(0);
    assert!(matches!(
        mirror.apply(&first).unwrap(),
        ServerMessage::Welcome(_)
    ));

    clock.advance(MS(500));
    h.advance();
    assert!(h.zone().timer_fires > 0);
    h.disconnect(a.client, true);
    h.dispose();
    assert!(h.is_disposed());
    let fires = h.zone().timer_fires;
    clock.advance(MS(1_000));
    assert_eq!(h.advance().ticks, 0, "disposed zones never tick");
    assert_eq!(h.zone().timer_fires, fires, "timers cleared on dispose");
    assert_eq!(
        h.zone().log,
        vec![
            "create",
            "join:alice",
            "join:bob",
            "leave:Left",
            "leave:Disposed",
            "dispose"
        ]
    );
}

#[test]
fn fixed_timestep_caps_catch_up_and_patches_independently() {
    let clock = ManualClock::new();
    let config = HostConfig {
        tick_rate: 50,
        patch_rate: 10,
        max_catch_up: 5,
        ..HostConfig::default()
    };
    let mut h = host(config, &clock, ArenaConfig::default());
    h.join(&claims("alice", "z1"), 0, "").unwrap();
    h.advance();
    h.drain_outbound();

    // A 2s stall runs at most 5 steps and drops the rest.
    clock.advance(Duration::from_secs(2));
    let seen = h.zone().dropped_seen.len();
    let report = h.advance();
    assert_eq!(report.ticks, 5);
    assert!(report.dropped >= Duration::from_millis(1_900));
    // The first tick after the stall sees the dropped ticks, the rest none.
    assert_eq!(
        h.zone().dropped_seen[seen..],
        [report.dropped_ticks, 0, 0, 0, 0]
    );
    assert_eq!(report.dropped_ticks, 95);

    // Steady state: 1s in 2 ms frames = 50 ticks, 10 patches.
    let (mut ticks, mut patches) = (0, 0);
    let start = h.tick();
    for _ in 0..500 {
        clock.advance(MS(2));
        let r = h.advance();
        ticks += r.ticks;
        patches += u32::from(r.patched);
    }
    assert_eq!(ticks, 50);
    assert_eq!(h.tick() - start, 50);
    assert!((9..=11).contains(&patches), "patches = {patches}");
}

#[test]
fn activity_tiers_hot_idle_dormant_and_wake() {
    let clock = ManualClock::new();
    let config = HostConfig {
        tick_rate: 20,
        idle_tick_rate: Some(2),
        dormant_after: Duration::from_secs(5),
        ..HostConfig::default()
    };
    let mut h = host(config.clone(), &clock, ArenaConfig::default());
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    assert_eq!(h.tier(), Tier::Hot);
    let mut ticks = 0;
    for _ in 0..20 {
        clock.advance(MS(50));
        ticks += h.advance().ticks;
    }
    assert_eq!(ticks, 20);

    h.disconnect(a.client, true);
    let r = h.advance();
    assert_eq!(h.tier(), Tier::Idle);
    assert_eq!(r.transitions, vec![(Tier::Hot, Tier::Idle)]);
    clock.advance(Duration::from_secs(2));
    assert_eq!(h.advance().ticks, 4, "idle runs the slow clock");

    clock.advance(Duration::from_secs(4));
    let r = h.advance();
    assert_eq!(h.tier(), Tier::Dormant);
    assert_eq!(r.transitions, vec![(Tier::Idle, Tier::Dormant)]);
    assert_eq!(r.next_wake, None);
    clock.advance(Duration::from_secs(10));
    assert_eq!(h.advance().ticks, 0, "dormant zones do not tick");

    h.join(&claims("bob", "z1"), 0, "").unwrap();
    assert_eq!(h.tier(), Tier::Hot);
    let r = h.advance();
    assert_eq!(r.transitions, vec![(Tier::Dormant, Tier::Hot)]);
    assert_eq!(r.ticks, 0, "no catch-up for dormant time");
    assert_eq!(
        h.zone().tiers,
        vec![
            (Tier::Hot, Tier::Idle),
            (Tier::Idle, Tier::Dormant),
            (Tier::Dormant, Tier::Hot)
        ]
    );

    // Background zones stay Idle instead of going Dormant.
    let mut bg = host(
        config,
        &clock,
        ArenaConfig {
            background: true,
            ..Default::default()
        },
    );
    bg.advance();
    clock.advance(Duration::from_secs(60));
    bg.advance();
    assert_eq!(bg.tier(), Tier::Idle);
}

#[test]
fn reconnect_within_grace_keeps_player_then_expires() {
    let clock = ManualClock::new();
    let config = HostConfig {
        reconnect_grace: Duration::from_secs(3),
        ..HostConfig::default()
    };
    let mut h = host(config, &clock, ArenaConfig::default());
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    let out = h.drain_outbound();
    let mut mirror = ClientMirror::new();
    mirror.apply(&frames_for(&out, a.client)[0]).unwrap();
    let token = mirror.welcome.as_ref().unwrap().reconnect_token.clone();
    assert!(!token.is_empty());

    for seq in 1..=5 {
        assert_eq!(
            h.push_input(a.client, seq, 0, &[1, 0]),
            PushOutcome::Accepted
        );
    }
    h.advance();

    h.disconnect(a.client, false);
    clock.advance(Duration::from_secs(1));
    h.advance();
    assert_eq!(h.player_count(), 1);
    let b = h.reconnect(&token, 0).unwrap();
    assert_eq!(b.viewer, a.viewer, "same player after reconnect");
    // The resumed session restarts its input sequence at 1 (new Welcome).
    assert_eq!(h.push_input(b.client, 1, 0, &[1, 0]), PushOutcome::Accepted);
    assert!(h.reconnect(&token, 0).is_err(), "tokens rotate on use");
    assert_eq!(h.zone().log, vec!["create", "join:alice"]);

    h.disconnect(b.client, false);
    clock.advance(Duration::from_secs(4));
    h.advance();
    assert_eq!(h.player_count(), 0);
    assert_eq!(h.zone().log.last().unwrap(), "leave:Disconnected");
    let _ = LeaveReason::Disconnected;
}

#[test]
fn inputs_are_sanitized_deduped_and_acked_in_deltas() {
    let clock = ManualClock::new();
    let mut h = host(HostConfig::default(), &clock, ArenaConfig::default());
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    assert_eq!(h.push_input(a.client, 1, 0, &[1, 0]), PushOutcome::Accepted);
    assert_eq!(
        h.push_input(a.client, 1, 0, &[1, 0]),
        PushOutcome::Duplicate
    );
    assert_eq!(h.push_input(a.client, 2, 0, &[9, 0]), PushOutcome::Rejected);
    assert_eq!(h.push_input(a.client, 3, 0, &[1]), PushOutcome::Rejected);
    assert_eq!(h.push_input(a.client, 4, 0, &[0, 1]), PushOutcome::Accepted);
    assert_eq!(
        h.push_input(ClientId(999), 1, 0, &[0, 1]),
        PushOutcome::UnknownClient
    );

    clock.advance(MS(100));
    let r = h.advance();
    assert!(r.ticks > 0 && r.patched);
    assert_eq!(h.push_input(a.client, 4, 0, &[0, 1]), PushOutcome::Stale);
    let mut mirror = ClientMirror::new();
    for frame in frames_for(&h.drain_outbound(), a.client) {
        mirror.apply(&frame).unwrap();
    }
    assert_eq!(mirror.ack_seq, 4);
    assert_eq!(mirror.entities.len(), 1, "own avatar replicated");
}

fn run_scripted(seed: u64) -> (u64, u64) {
    let clock = ManualClock::new();
    let config = HostConfig {
        world_seed: seed,
        ..HostConfig::default()
    };
    let (queue, _feed) = fact_channel(10_000, RetryPolicy::default());
    let mut h = host(
        config,
        &clock,
        ArenaConfig {
            spawn_every: Some(MS(200)),
            ..Default::default()
        },
    )
    .with_facts(queue);
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    let b = h.join(&claims("bob", "z1"), 0, "").unwrap();
    let mut seq = 0;
    for step in 0..600u32 {
        if step % 3 == 0 {
            seq += 1;
            let dx = ((step / 7) % 3) as i8 - 1;
            let dy = ((step / 11) % 3) as i8 - 1;
            h.push_input(a.client, seq, step, &[dx as u8, dy as u8]);
            h.push_input(b.client, seq, step, &[dy as u8, dx as u8]);
        }
        clock.advance(MS(7));
        h.advance();
        h.drain_outbound();
    }
    (h.zone().state_hash(), h.tick())
}

#[test]
fn same_seed_and_input_log_reproduce_state() {
    let first = run_scripted(42);
    let second = run_scripted(42);
    assert_eq!(first, second);
    assert_ne!(run_scripted(7).0, first.0, "different seed diverges");
}

/// A sink written the way a downstream crate would: only crate-root
/// imports (`distributed_game::{BoxFuture, Fact, FactSink, ...}`).
mod external_sink {
    use distributed_game::{BoxFuture, Fact, FactError, FactReceipt, FactSink};

    pub struct CountingSink(pub std::sync::atomic::AtomicUsize);

    impl FactSink for CountingSink {
        fn commit<'a>(&'a self, fact: &'a Fact) -> BoxFuture<'a, Result<FactReceipt, FactError>> {
            Box::pin(async move {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(FactReceipt {
                    payload: serde_json::json!({ "key": fact.key() }),
                    replayed: false,
                })
            })
        }
    }
}

#[tokio::test]
async fn facts_sink_implementable_from_crate_root_exports() {
    let sink = external_sink::CountingSink(Default::default());
    let fact = Fact::new("k1", "cmd", serde_json::json!({}));
    let receipt = sink.commit(&fact).await.unwrap();
    assert_eq!(receipt.payload["key"], "k1");
    assert_eq!(sink.0.load(Ordering::SeqCst), 1);
}

/// Sink that takes `delay` per commit (simulated slow storage).
struct SlowSink {
    delay: Duration,
    inner: MemoryFactSink,
}

impl FactSink for SlowSink {
    fn commit<'a>(
        &'a self,
        fact: &'a Fact,
    ) -> distributed_game::BoxFuture<'a, Result<FactReceipt, FactError>> {
        Box::pin(async move {
            tokio::time::sleep(self.delay).await;
            self.inner.commit(fact).await
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_sink_never_stalls_the_tick() {
    let sink = MemoryFactSink::new();
    let (queue, feed) = fact_channel(10_000, RetryPolicy::default());
    tokio::spawn(feed.run(
        SlowSink {
            delay: MS(100),
            inner: sink.clone(),
        },
        tokio::time::sleep,
    ));
    let config = HostConfig {
        tick_rate: 50,
        ..HostConfig::default()
    };
    let clock = Arc::new(SystemClock::new());
    let mut h = ZoneHost::<Arena>::new(
        "z1",
        config,
        clock,
        ArenaConfig {
            fact_every_tick: true,
            ..Default::default()
        },
    )
    .with_facts(queue);
    h.join(&claims("alice", "z1"), 0, "").unwrap();

    let start = Instant::now();
    let mut worst = Duration::ZERO;
    let mut ticks = 0;
    while start.elapsed() < MS(600) {
        let t0 = Instant::now();
        let r = h.advance();
        worst = worst.max(t0.elapsed());
        ticks += r.ticks;
        h.drain_outbound();
        tokio::time::sleep(MS(5)).await;
    }
    // 600 ms at 50 Hz = 30 ticks; storage at 10 commits/s must not slow it.
    assert!(ticks >= 27, "ticks = {ticks}");
    assert!(worst < MS(25), "an advance took {worst:?}");
    assert!(
        h.facts_in_flight() > 10,
        "facts are still queued behind slow storage"
    );
    assert!(h.zone().emit_errors.is_empty());
    let settled = h.zone().settled.len();
    assert!(
        settled >= 2,
        "settlements flow back on later ticks ({settled})"
    );
    assert!(h
        .zone()
        .settled
        .iter()
        .all(|s| matches!(s.outcome, FactOutcome::Committed(_))));
    assert!(sink.committed().len() >= settled);
}

struct FlakySink {
    failures_left: AtomicU32,
    permanent_key: String,
}

impl FactSink for FlakySink {
    fn commit<'a>(
        &'a self,
        fact: &'a Fact,
    ) -> distributed_game::BoxFuture<'a, Result<FactReceipt, FactError>> {
        Box::pin(async move {
            if fact.key() == self.permanent_key {
                return Err(FactError::Permanent("no such player".into()));
            }
            if self.failures_left.load(Ordering::SeqCst) > 0 {
                self.failures_left.fetch_sub(1, Ordering::SeqCst);
                return Err(FactError::Retryable("busy".into()));
            }
            Ok(FactReceipt {
                payload: serde_json::json!({ "ok": fact.key() }),
                replayed: false,
            })
        })
    }
}

#[tokio::test]
async fn retries_backoff_permanent_failure_backpressure_and_principal_binding() {
    let (mut queue, feed) = fact_channel(
        2,
        RetryPolicy {
            max_attempts: 5,
            base_backoff: MS(1),
            max_backoff: MS(4),
        },
    );
    let worker = tokio::spawn(feed.run(
        FlakySink {
            failures_left: AtomicU32::new(2),
            permanent_key: "bad".into(),
        },
        tokio::time::sleep,
    ));
    queue
        .try_send(Fact::new("good", "credit_xp", serde_json::json!({})))
        .unwrap();
    assert_eq!(
        queue.try_send(Fact::new("good", "credit_xp", serde_json::json!({}))),
        Err(EmitError::DuplicateKey)
    );
    queue
        .try_send(Fact::new("bad", "credit_xp", serde_json::json!({})))
        .unwrap();
    assert_eq!(
        queue.try_send(Fact::new("third", "credit_xp", serde_json::json!({}))),
        Err(EmitError::Backpressure)
    );
    let mut settled = Vec::new();
    while settled.len() < 2 {
        settled.extend(queue.drain());
        tokio::time::sleep(MS(2)).await;
    }
    assert!(matches!(settled[0].outcome, FactOutcome::Committed(_)));
    assert!(matches!(
        settled[1].outcome,
        FactOutcome::Failed {
            error: FactError::Permanent(_),
            attempts: 1
        }
    ));
    assert_eq!(queue.in_flight(), 0);
    drop(queue);
    worker.await.unwrap();

    // Principal and stamp are bound by the host from the verified ticket.
    let clock = ManualClock::new();
    let sink = MemoryFactSink::new();
    let (queue, feed) = fact_channel(100, RetryPolicy::default());
    let worker = tokio::spawn(feed.run(sink.clone(), tokio::time::sleep));
    let mut h = host(
        HostConfig {
            content_version: "c1".into(),
            ..HostConfig::default()
        },
        &clock,
        ArenaConfig::default(),
    )
    .with_facts(queue);
    let a = h.join(&claims("alice", "z1"), 0, "c1").unwrap();
    let player = match a.viewer {
        distributed_game::Viewer::Player(p) => p,
        _ => unreachable!(),
    };
    let (x, y) = {
        let av = &h.zone().avatars[&player];
        (av.x, av.y)
    };
    h.zone_mut().coins.insert(77, (x, y));
    clock.advance(MS(40));
    h.advance();
    let tick = h.tick();
    drop(h);
    worker.await.unwrap();
    let committed = sink.committed();
    assert_eq!(committed.len(), 1);
    assert_eq!(committed[0].principal(), Some("alice"));
    assert_eq!(committed[0].key(), "coin:z1:77");
    assert_eq!(committed[0].stamp().zone_id, "z1");
    assert_eq!(committed[0].stamp().content_version, "c1");
    assert!(committed[0].stamp().tick >= 1 && committed[0].stamp().tick <= tick);
}

#[test]
fn observers_receive_deltas_without_owning_a_player() {
    let clock = ManualClock::new();
    let mut h = host(HostConfig::default(), &clock, ArenaConfig::default());
    h.join(&claims("alice", "z1"), 0, "").unwrap();
    let mut obs_claims = claims("watcher", "z1").with_name("Wat");
    obs_claims.role = Role::Observer;
    let o = h.join(&obs_claims, 0, "").unwrap();
    assert!(h.zone().log.contains(&"observe:watcher:Wat".to_string()));
    assert_eq!(h.observers().next().unwrap().principal, "watcher");
    assert_eq!(h.player_count(), 1);
    assert_eq!(
        h.push_input(o.client, 1, 0, &[1, 0]),
        PushOutcome::UnknownClient
    );
    clock.advance(MS(100));
    h.advance();
    let mut mirror = ClientMirror::new();
    let mut events = Vec::new();
    for frame in frames_for(&h.drain_outbound(), o.client) {
        if let ServerMessage::Event { type_id, payload } = mirror.apply(&frame).unwrap() {
            events.push((type_id, payload));
        }
    }
    assert_eq!(mirror.welcome.as_ref().unwrap().role, Role::Observer);
    assert_eq!(mirror.entities.len(), 1);
    assert!(
        events
            .iter()
            .any(|(t, p)| *t == 7 && p == b"observe:watcher:Wat"),
        "event addressed to the observer"
    );
    h.disconnect(o.client, false);
    assert!(h.zone().log.contains(&"unobserve:watcher".to_string()));
}

/// An observer's mirror after a few patches (entity count).
fn observed(h: &mut ZoneHost<Arena>, clock: &ManualClock, mirror: &mut ClientMirror, o: ClientId) {
    for _ in 0..4 {
        clock.advance(MS(100));
        h.advance();
        for frame in frames_for(&h.drain_outbound(), o) {
            mirror.apply(&frame).unwrap();
        }
    }
}

#[test]
fn focus_gives_an_observer_the_zones_view_radius() {
    for (view_radius, seen) in [(None, 1), (Some(5.0), 0)] {
        let clock = ManualClock::new();
        let cfg = ArenaConfig {
            view_radius,
            ..ArenaConfig::default()
        };
        let mut h = host(HostConfig::default(), &clock, cfg);
        h.join(&claims("alice", "z1"), 0, "").unwrap();
        let mut obs = claims("watcher", "z1");
        obs.role = Role::Observer;
        let o = h.join(&obs, 0, "").unwrap();
        let mut mirror = ClientMirror::new();
        observed(&mut h, &clock, &mut mirror, o.client);
        assert_eq!(mirror.entities.len(), 1, "the whole arena before Focus");
        // Alice is 10..90 on both axes: 20 m beyond the corner is out of a
        // 5 m view, inside the observer's own 1000 m one.
        h.observer_focus(o.client, -20.0, -20.0);
        observed(&mut h, &clock, &mut mirror, o.client);
        assert_eq!(mirror.entities.len(), seen, "view radius {view_radius:?}");
    }
}

#[test]
fn welcome_carries_features_and_origin() {
    use distributed_game::protocol::feature;
    use distributed_game::Origin;
    let clock = ManualClock::new();
    let cfg = ArenaConfig {
        origin: Some(Origin::new(120.0, -40.0)),
        ..ArenaConfig::default()
    };
    let mut h = host(HostConfig::default(), &clock, cfg);
    let joined = h.join(&claims("ana", "z1"), 0, "").unwrap();
    let frame = frames_for(&h.drain_outbound(), joined.client).remove(0);
    let Ok(ServerMessage::Welcome(w)) = ClientMirror::new().apply(&frame) else {
        panic!("Welcome")
    };
    assert_eq!(w.features & feature::FOCUS, feature::FOCUS);
    assert_eq!(w.origin, Some(Origin::new(120.0, -40.0)));
}

#[test]
fn same_principal_replaces_previous_connection() {
    let clock = ManualClock::new();
    let mut h = host(HostConfig::default(), &clock, ArenaConfig::default());
    let a = h.join(&claims("alice", "z1"), 0, "").unwrap();
    for seq in 1..=5 {
        assert_eq!(
            h.push_input(a.client, seq, 0, &[1, 0]),
            PushOutcome::Accepted
        );
    }
    clock.advance(MS(200));
    h.advance();
    h.drain_outbound();

    // A fresh ticket (e.g. page reload) replaces the connection and is a new
    // client session: its inputs number from 1 again and must not be stale,
    // and the zone sees on_rejoin (default: leave(Rejoined) + join) so it can
    // resend per-player state.
    let b = h.join(&claims("alice", "z1"), 0, "").unwrap();
    assert_eq!(a.viewer, b.viewer);
    assert_eq!(h.client_count(), 1);
    let out = h.drain_outbound();
    assert!(out.contains(&Outbound::Close { client: a.client }));
    assert_eq!(
        h.zone().log,
        vec!["create", "join:alice", "leave:Rejoined", "join:alice"]
    );
    assert_eq!(h.push_input(b.client, 1, 0, &[0, 1]), PushOutcome::Accepted);
    clock.advance(MS(100));
    h.advance();
    let mut mirror = ClientMirror::new();
    let later = h.drain_outbound();
    for frame in frames_for(&out, b.client)
        .into_iter()
        .chain(frames_for(&later, b.client))
    {
        mirror.apply(&frame).unwrap();
    }
    assert_eq!(mirror.ack_seq, 1, "new session acked from its own sequence");
}

#[test]
fn boot_epoch_defaults_to_wall_clock_and_can_be_pinned() {
    let clock = ManualClock::new();
    let default = host(HostConfig::default(), &clock, ArenaConfig::default());
    assert!(
        default.config().boot_epoch > 1_600_000_000_000_000,
        "unix micros"
    );
    let pinned = host(
        HostConfig {
            boot_epoch: 42,
            ..HostConfig::default()
        },
        &clock,
        ArenaConfig::default(),
    );
    assert_eq!(pinned.config().boot_epoch, 42);
    assert_eq!(
        distributed_game::fact_key(
            "kill",
            pinned.zone_id(),
            pinned.config().boot_epoch,
            &[&7, &"m"]
        ),
        "kill:z1:42:7:m"
    );
}

/// Sink where keys starting with `slow` take `delay`; records completion order.
struct LaggySink {
    delay: Duration,
    done: Arc<std::sync::Mutex<Vec<String>>>,
}

impl FactSink for LaggySink {
    fn commit<'a>(
        &'a self,
        fact: &'a Fact,
    ) -> distributed_game::BoxFuture<'a, Result<FactReceipt, FactError>> {
        Box::pin(async move {
            if fact.key().starts_with("slow") {
                tokio::time::sleep(self.delay).await;
            }
            self.done.lock().unwrap().push(fact.key().to_string());
            Ok(FactReceipt {
                payload: serde_json::Value::Null,
                replayed: false,
            })
        })
    }
}

async fn commit_order(concurrency: usize) -> Vec<String> {
    let done = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut queue, feed) = fact_channel(16, RetryPolicy::default());
    let worker = tokio::spawn(feed.with_max_concurrent_commits(concurrency).run(
        LaggySink {
            delay: MS(300),
            done: done.clone(),
        },
        tokio::time::sleep,
    ));
    let fact = |key: &str, principal: &str| {
        Fact::trusted(
            key,
            "cmd",
            serde_json::Value::Null,
            Some(principal.into()),
            Default::default(),
        )
    };
    queue.try_send(fact("slow-a1", "alice")).unwrap();
    queue.try_send(fact("fast-a2", "alice")).unwrap();
    queue.try_send(fact("fast-b1", "bob")).unwrap();
    queue.try_send(fact("fast-c1", "carol")).unwrap();
    let started = Instant::now();
    while queue.in_flight() > 0 {
        queue.drain();
        assert!(started.elapsed() < Duration::from_secs(5), "settles");
        tokio::time::sleep(MS(5)).await;
    }
    drop(queue);
    worker.await.unwrap();
    let order = done.lock().unwrap().clone();
    order
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_commits_do_not_block_other_principals_and_keep_lane_order() {
    // Default: strict emission order, the slow commit blocks everyone.
    assert_eq!(
        commit_order(1).await,
        vec!["slow-a1", "fast-a2", "fast-b1", "fast-c1"]
    );
    // Concurrency: bob and carol overtake; alice's second fact waits for
    // her first (same principal lane).
    let order = commit_order(4).await;
    assert_eq!(order.len(), 4);
    let pos = |k: &str| order.iter().position(|o| o == k).unwrap();
    assert!(pos("fast-b1") < pos("slow-a1"), "{order:?}");
    assert!(pos("fast-c1") < pos("slow-a1"), "{order:?}");
    assert!(pos("slow-a1") < pos("fast-a2"), "{order:?}");
}

#[derive(distributed_game::GameRecord)]
struct Crossing {
    balance: InputCreditState,
}

/// Consumes inputs through `InputCredits` (bank of 3).
struct Paced {
    credits: InputCredits,
    consumed: Vec<usize>,
    elapsed: Option<Duration>,
}

impl distributed_game::Zone for Paced {
    type Config = InputCredits;
    type Input = u8;
    type Timer = ();
    type Message = distributed_game::NoMessages;

    fn schema() -> distributed_game::EntitySchema {
        distributed_game::EntitySchema::new()
    }

    fn on_create(_ctx: &mut distributed_game::Ctx<'_, Self>, credits: InputCredits) -> Self {
        Self {
            credits,
            consumed: Vec::new(),
            elapsed: None,
        }
    }

    fn on_handoff_join(
        &mut self,
        ctx: &mut distributed_game::Ctx<'_, Self>,
        player: distributed_game::PlayerId,
        _from: &str,
        carried: Vec<u8>,
    ) {
        self.elapsed = ctx.handoff_elapsed();
        let state: Crossing = distributed_game::codec::from_bytes(&carried).unwrap();
        assert!(self.credits.resume(ctx, player, state.balance));
    }

    fn decode_input(&self, _player: distributed_game::PlayerId, payload: &[u8]) -> Option<u8> {
        payload.first().copied()
    }

    fn on_tick(&mut self, ctx: &mut distributed_game::Ctx<'_, Self>) {
        assert_eq!(ctx.handoff_elapsed(), None);
        let players: Vec<_> = ctx.players().map(|p| p.id).collect();
        let mut n = 0;
        for player in players {
            if ctx.zone_id() == "z1" {
                n += self.credits.take(ctx, player).len();
                continue;
            }
            while let Some(cmd) = self.credits.take_next(ctx, player) {
                n += 1;
                if cmd.input == 0 {
                    let state = Crossing {
                        balance: self.credits.snapshot(player),
                    };
                    let target = match ctx.zone_id() {
                        "z2" => "z3",
                        "z3" => "z2",
                        _ => "z1",
                    };
                    ctx.handoff(player, target, &state).unwrap();
                    // Even if the loop continues, the ack must stop here.
                }
            }
        }
        self.consumed.push(n);
    }

    fn replicate(&self, _out: &mut distributed_game::WorldView) {}
}

#[test]
fn input_credits_cap_inputs_per_tick_and_absorb_bursts() {
    let clock = ManualClock::new();
    let mut h: ZoneHost<Paced> = ZoneHost::new(
        "z1",
        HostConfig::default(),
        Arc::new(clock.clone()),
        InputCredits::new(3),
    );
    let joined = h.join(&claims("ana", "z1"), 0, "").unwrap();
    for seq in 1..=10 {
        h.push_input(joined.client, seq, 0, &[1]);
    }
    for _ in 0..5 {
        clock.advance(Duration::from_secs_f64(1.0 / 30.0) + MS(1));
        h.advance();
    }
    // Full bank of 3 spent on the burst, then one input per tick.
    assert_eq!(h.zone().consumed[..5], [3, 1, 1, 1, 1]);
}

fn paced(zone: &str, clock: &ManualClock, cap: u32) -> ZoneHost<Paced> {
    ZoneHost::new(
        zone,
        HostConfig {
            tick_rate: 20,
            input_capacity: 16,
            ..HostConfig::default()
        },
        Arc::new(clock.clone()),
        InputCredits::new(3).with_handoff(cap),
    )
}

fn cross(at: u32) -> Transfer {
    let clock = ManualClock::new().with_unix_origin_ms(1_000);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut source = paced("z0", &clock, 16).with_transfer_issuer(move |req| {
        tx.send(req.clone()).unwrap();
        Some("signed".into())
    });
    let client = source.join(&claims("ana", "z0"), 0, "").unwrap().client;
    for seq in 1..=5 {
        source.push_input(client, seq, u32::MAX, &[u8::from(seq != at)]);
    }
    clock.advance(MS(50));
    source.advance();
    let req = rx.try_recv().unwrap();
    assert_eq!(source.zone().consumed, [at as usize]);
    assert!(frames_for(&source.drain_outbound(), client).iter().any(|frame| {
        matches!(ServerMessage::decode(frame, &()), Ok(ServerMessage::Handoff { ack_seq, .. }) if ack_seq == at)
    }));
    Transfer {
        claims: claims("ana", "z1"),
        source_zone: req.source_zone,
        issuer: "source".into(),
        generation: 1,
        carried: req.carried,
        departed_at_ms: req.departed_at_ms,
    }
}

fn queue(h: &mut ZoneHost<Paced>, client: ClientId, first: u32, count: u32) {
    for seq in first..first + count {
        h.push_input(client, seq, u32::MAX, &[1]);
    }
}

#[test]
fn handoff_credits_stop_at_crossing_and_use_only_server_time() {
    for (at, elapsed, expected) in [(2, 0, 2), (3, 0, 1), (3, 500, 11), (3, -100, 1)] {
        let transfer = cross(at);
        let origin = transfer.departed_at_ms.checked_add_signed(elapsed).unwrap();
        let clock = ManualClock::new().with_unix_origin_ms(origin);
        let mut dest = paced("z1", &clock, 16);
        let joined = dest.join_transfer(&transfer, 0, "").unwrap();
        assert_eq!(dest.zone().elapsed, Some(MS(elapsed.max(0) as u64)));
        queue(&mut dest, joined.client, 1, 16);
        clock.advance(MS(50));
        dest.advance();
        assert_eq!(dest.zone().consumed, [expected]);
    }
}

#[test]
fn handoff_credits_accumulate_sub_tick_hops_through_the_game_payload() {
    let mut transfer = cross(3);
    for hop in 1..=10 {
        let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms + 5);
        let mut dest = paced("z1", &clock, 16);
        let joined = dest.join_transfer(&transfer, 0, "").unwrap();
        queue(&mut dest, joined.client, 1, 3);
        clock.advance(MS(50));
        dest.advance();
        // Ten 5 ms trips at 20 Hz earn exactly one additional command.
        assert_eq!(dest.zone().consumed, [1 + usize::from(hop == 10)]);
        let distributed_game::Viewer::Player(player) = joined.viewer else {
            panic!()
        };
        transfer.carried = distributed_game::codec::to_bytes(&Crossing {
            balance: dest.zone().credits.snapshot(player),
        });
        transfer.departed_at_ms += 55;
    }
}

#[test]
fn handoff_credits_keep_pace_across_out_of_phase_hot_hosts() {
    let mut transfer = cross(3);
    transfer.claims = claims("ana", "z2");
    let started_at_ms = transfer.departed_at_ms;
    for _ in 0..20 {
        let zone = &transfer.claims.zone;
        let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms - 50);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut dest = paced(zone, &clock, 16).with_transfer_issuer(move |req| {
            tx.send(req.clone()).unwrap();
            Some("signed".into())
        });
        let mut observer = claims("watcher", zone);
        observer.role = Role::Observer;
        dest.join(&observer, 0, "").unwrap();
        clock.advance(MS(50));
        assert_eq!(dest.advance().ticks, 1);

        // Arrive one ms after the hot destination's tick. The first
        // 49 ms of local time and one ms in transit fund one command.
        clock.advance(MS(1));
        let joined = dest.join_transfer(&transfer, 0, "").unwrap();
        dest.push_input(joined.client, 1, u32::MAX, &[1]);
        dest.push_input(joined.client, 2, u32::MAX, &[0]);
        clock.advance(MS(49));
        dest.advance();
        let request = loop {
            clock.advance(MS(50));
            dest.advance();
            if let Ok(request) = rx.try_recv() {
                break request;
            }
            assert!(dest.tick() < 5, "the crossing did not complete");
        };
        assert_eq!(dest.zone().consumed.iter().sum::<usize>(), 2);
        transfer = Transfer {
            claims: claims("ana", &request.target_zone),
            source_zone: request.source_zone,
            issuer: "source".into(),
            generation: 1,
            carried: request.carried,
            departed_at_ms: request.departed_at_ms,
        };
    }
    // Forty commands at 20 Hz require exactly two seconds of verified
    // elapsed time, regardless of how the tick phases line up.
    assert_eq!(transfer.departed_at_ms - started_at_ms, 2_000);
}

#[test]
fn handoff_credits_do_not_double_count_an_irregular_advance() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms - 1);
    let mut dest = paced("z1", &clock, 16);
    clock.advance(MS(1));
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    queue(&mut dest, joined.client, 1, 16);
    // The first advance is 49 ms late. Its remainder must not be
    // credited both here and by the next simulated tick one ms later.
    for elapsed in [98, 1, 50] {
        clock.advance(MS(elapsed));
        assert_eq!(dest.advance().ticks, 1);
    }
    assert_eq!(dest.zone().consumed, [0, 1, 1]);
}

#[test]
fn handoff_credits_exclude_unaccounted_time_before_a_new_session() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut dest = paced("z1", &clock, 16);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    queue(&mut dest, joined.client, 1, 1);
    clock.advance(MS(50));
    dest.advance();

    clock.advance(MS(49));
    let joined = dest.join(&transfer.claims, 0, "").unwrap();
    queue(&mut dest, joined.client, 1, 16);
    clock.advance(MS(1));
    dest.advance();
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed, [1, 0, 1]);
}

#[test]
fn handoff_credits_absorb_replay_delayed_after_admission() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut dest = paced("z1", &clock, 4);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    // The server is already ticking, but Welcome and the replay take
    // another 500 ms to reach their respective peers.
    for _ in 0..10 {
        clock.advance(MS(50));
        dest.advance();
    }
    assert_eq!(dest.zone().consumed, [0; 10]);
    queue(&mut dest, joined.client, 1, 10);
    for seq in 11..=14 {
        queue(&mut dest, joined.client, seq, 1);
        clock.advance(MS(50));
        dest.advance();
    }
    // Catch up to the live input cadence within the per-advance cap.
    assert_eq!(&dest.zone().consumed[10..], &[4, 4, 4, 2]);

    // Once the replay drains, ordinary idle time banks only three inputs.
    for _ in 0..10 {
        clock.advance(MS(50));
        dest.advance();
    }
    queue(&mut dest, joined.client, 15, 16);
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed.last(), Some(&3));
}

#[test]
fn handoff_credits_handle_replay_packets_straddling_a_tick() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut dest = paced("z1", &clock, 4);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    for _ in 0..10 {
        clock.advance(MS(50));
        dest.advance();
    }
    // Only the first WebSocket message has arrived when the host wakes.
    queue(&mut dest, joined.client, 1, 1);
    clock.advance(MS(50));
    dest.advance();
    queue(&mut dest, joined.client, 2, 10);
    for seq in 12..=15 {
        queue(&mut dest, joined.client, seq, 1);
        clock.advance(MS(50));
        dest.advance();
    }
    assert_eq!(&dest.zone().consumed[10..], &[1, 4, 4, 4, 2]);
}

#[test]
fn handoff_credits_discard_unused_replay_budget_after_jitter_window_or_rejoin() {
    for replace in [false, true] {
        let transfer = cross(3);
        let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
        let mut dest = paced("z1", &clock, 16);
        let joined = dest.join_transfer(&transfer, 0, "").unwrap();
        // Far longer than the input queue's capacity.
        for _ in 0..40 {
            clock.advance(MS(50));
            dest.advance();
        }
        let (client, first) = if replace {
            (dest.join(&transfer.claims, 0, "").unwrap().client, 1)
        } else {
            queue(&mut dest, joined.client, 1, 1);
            clock.advance(MS(50));
            dest.advance();
            assert_eq!(dest.zone().consumed.last(), Some(&1));
            // After the jitter window the new batch cannot be a split replay.
            for _ in 0..3 {
                clock.advance(MS(50));
                dest.advance();
            }
            (joined.client, 2)
        };
        queue(&mut dest, client, first, 16);
        clock.advance(MS(50));
        dest.advance();
        assert_eq!(dest.zone().consumed.last(), Some(&3));
    }
}

#[test]
fn handoff_credits_drop_unspent_replay_when_a_new_client_resets_the_queue() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut dest = paced("z1", &clock, 4);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    for _ in 0..10 {
        clock.advance(MS(50));
        dest.advance();
    }
    // The advance cap leaves six funded inputs on the original connection.
    queue(&mut dest, joined.client, 1, 10);
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed.last(), Some(&4));
    let replacement = dest.join(&transfer.claims, 0, "").unwrap();
    queue(&mut dest, replacement.client, 1, 10);
    clock.advance(MS(50));
    dest.advance();
    // The new queue gets this tick, without the previous replay's allowance.
    assert_eq!(dest.zone().consumed.last(), Some(&1));
}

#[test]
fn handoff_credits_carry_remaining_replay_through_another_crossing() {
    let mut transfer = cross(3);
    transfer.claims = claims("ana", "z2");
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut dest = paced("z2", &clock, 4).with_transfer_issuer(move |req| {
        tx.send(req.clone()).unwrap();
        Some("signed".into())
    });
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    for _ in 0..10 {
        clock.advance(MS(50));
        dest.advance();
    }
    dest.push_input(joined.client, 1, 0, &[0]);
    queue(&mut dest, joined.client, 2, 9);
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed.last(), Some(&1));

    let request = rx.try_recv().unwrap();
    let transfer = Transfer {
        claims: claims("ana", &request.target_zone),
        source_zone: request.source_zone,
        issuer: "source".into(),
        generation: 1,
        carried: request.carried,
        departed_at_ms: request.departed_at_ms,
    };
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut next = paced("z3", &clock, 16);
    let joined = next.join_transfer(&transfer, 0, "").unwrap();
    queue(&mut next, joined.client, 1, 10);
    clock.advance(MS(50));
    next.advance();
    // The nine unconsumed commands remain funded, plus this live step.
    assert_eq!(next.zone().consumed, [10]);
}

#[test]
fn handoff_credits_carry_the_rest_of_the_departure_advance() {
    let clock = ManualClock::new().with_unix_origin_ms(1_000);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut source = paced("z0", &clock, 16).with_transfer_issuer(move |req| {
        tx.send(req.clone()).unwrap();
        Some("signed".into())
    });
    let joined = source.join(&claims("ana", "z0"), 0, "").unwrap();
    source.push_input(joined.client, 1, 0, &[0]);
    clock.advance(MS(125));
    assert_eq!(source.advance().ticks, 2);
    assert_eq!(source.zone().consumed, [1, 0]);
    let req = rx.try_recv().unwrap();
    let transfer = Transfer {
        claims: claims("ana", "z1"),
        source_zone: req.source_zone,
        issuer: "source".into(),
        generation: 1,
        carried: req.carried,
        departed_at_ms: req.departed_at_ms,
    };
    // The crossing spends one of three starting credits (the regular
    // bank was already full). The remaining 75 ms of the departure
    // advance, 25 ms in transit, and one receiving step earn three more.
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms + 25);
    let mut dest = paced("z1", &clock, 16);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    queue(&mut dest, joined.client, 1, 16);
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed, [5]);
}

#[test]
fn handoff_credits_bound_five_ticks_together_and_leave_idle_players_still() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms + 500);
    let mut dest = paced("z1", &clock, 4);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    clock.advance(MS(50));
    dest.advance();
    queue(&mut dest, joined.client, 1, 16);
    clock.advance(MS(250));
    assert_eq!(dest.advance().ticks, 5);
    clock.advance(MS(50));
    dest.advance();
    assert_eq!(dest.zone().consumed, [0, 4, 0, 0, 0, 0, 4]);
}

#[test]
fn handoff_credits_count_dropped_ticks_once_only_after_admission() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(transfer.departed_at_ms);
    let mut dest = paced("z1", &clock, 16);
    clock.advance(MS(200)); // Four ticks in transit overlap the destination's backlog.
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    queue(&mut dest, joined.client, 1, 16);
    clock.advance(MS(350)); // Seven live ticks, two of them dropped.
    let report = dest.advance();
    assert_eq!((report.ticks, report.dropped_ticks), (5, 6));
    assert_eq!(dest.zone().consumed, [7, 1, 1, 1, 1]);
}

#[test]
fn handoff_credits_bound_clock_skew_and_dropped_ticks_to_one_queue() {
    let transfer = cross(3);
    let clock = ManualClock::new().with_unix_origin_ms(u64::MAX - 1_000);
    let mut dest = paced("z1", &clock, 16);
    let joined = dest.join_transfer(&transfer, 0, "").unwrap();
    clock.advance(MS(500));
    dest.advance();
    queue(&mut dest, joined.client, 1, 16);
    clock.advance(MS(50));
    dest.advance();
    queue(&mut dest, joined.client, 17, 16);
    clock.advance(MS(50));
    dest.advance();
    // Sixteen catch-up + three regular banked + one live step.
    assert_eq!(dest.zone().consumed, [0, 0, 0, 0, 0, 16, 4]);
}

/// Queued facts wait in the host's backlog behind a full queue, in order,
/// count as in flight, and go out one by one as settlements free capacity.
#[test]
fn queued_facts_wait_in_the_host_backlog_in_order() {
    let clock = ManualClock::new();
    let cfg = ArenaConfig {
        queue_facts: true,
        ..ArenaConfig::default()
    };
    let (queue, script) = distributed_game::FactQueue::scripted(1);
    let mut h = host(HostConfig::default(), &clock, cfg).with_facts(queue.with_journal());
    let joined = h.join(&claims("ana", "z1"), 0, "").unwrap();
    let distributed_game::Viewer::Player(ana) = joined.viewer else {
        panic!("a player")
    };
    let key = |tick: u64| format!("step:{tick}:{}", ana.0);
    let step = |h: &mut ZoneHost<Arena>| {
        clock.advance(MS(34));
        assert_eq!(h.advance().ticks, 1);
    };
    for _ in 0..3 {
        step(&mut h);
    }
    // Capacity 1: the first is sent, two wait; nothing refused.
    let sent: Vec<String> = h
        .take_emitted_facts()
        .iter()
        .map(|f| f.key().into())
        .collect();
    assert_eq!(sent, [key(1)]);
    assert_eq!(h.facts_in_flight(), 3);
    assert!(h.zone().emit_errors.is_empty());
    // Each settlement frees the slot for the oldest waiting fact.
    let settle = |key: &str| distributed_game::FactSettlement {
        key: key.into(),
        command: "step".into(),
        outcome: FactOutcome::Committed(FactReceipt {
            payload: serde_json::Value::Null,
            replayed: false,
        }),
    };
    let mut order = sent;
    for _ in 0..3 {
        let key = order.last().unwrap().clone();
        script.push(h.tick() + 1, settle(&key));
        step(&mut h);
        step(&mut h);
        order.extend(h.take_emitted_facts().iter().map(|f| f.key().to_string()));
    }
    assert_eq!(order, [key(1), key(2), key(3), key(4)]);
    assert!(h.zone().emit_errors.is_empty());
    assert_eq!(h.zone().settled.len(), 3, "settlements reach the zone");
}
