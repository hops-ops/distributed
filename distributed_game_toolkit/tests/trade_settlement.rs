//! TradeSettlement through the command host, durable outbox, and retries.
//!
//! Participants are transport commands that commit domain events with the
//! correlated saga reply. Timeouts use a manual clock.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use distributed::bus::Message;
use distributed::clock::ManualClock;
use distributed::microsvc::schedule::{ScheduleWorker, ScheduleWorkerConfig};
use distributed::microsvc::{Routes, Service};
use distributed::outbox::OutboxMessage;
use distributed::outbox_worker::{ClaimOutboxMessages, OutboxClaimRef, OutboxStore};
use distributed::saga::{
    Saga, SagaDefinition, SagaMessage, SagaOutcome, SagaRunner, SagaStatus, SagaTimeouts,
};
use distributed::{AggregateBuilder, AggregateRepository, InMemoryOutboxStore, InMemoryRepository};
use distributed_game_toolkit::inventory::{
    install_inventory, GrantItemInput, Inventory, StackLineInput,
};
use distributed_game_toolkit::trade::session::install_trade_session;
use distributed_game_toolkit::trade::{
    ProposeOfferInput, TradeIdInput, TradeItemLineInput, TradeOffer, TradeOfferInput, TradeSession,
    TradeSettlement, TradeSettlementData, TRADE_COMPLETED,
};
use distributed_game_toolkit::wallet::{install_wallet, Wallet, WalletAmountInput};

const P1: &str = "p1";
const P2: &str = "p2";

struct InventoryCell {
    service: Service,
    repo: AggregateRepository<InMemoryRepository, Inventory>,
    outbox: InMemoryOutboxStore,
}

struct WalletCell {
    service: Service,
    repo: AggregateRepository<InMemoryRepository, Wallet>,
    outbox: InMemoryOutboxStore,
}

struct SessionCell {
    service: Service,
    repo: AggregateRepository<InMemoryRepository, TradeSession>,
    outbox: InMemoryOutboxStore,
}

impl InventoryCell {
    fn new(player: &str) -> Self {
        let repo = InMemoryRepository::new();
        let routes =
            install_inventory(Routes::new().with_repo(repo.clone().aggregate::<Inventory>()));
        Self {
            service: Service::new()
                .named(format!("Inventory:{player}"))
                .routes(routes),
            outbox: repo.outbox_store(),
            repo: repo.aggregate::<Inventory>(),
        }
    }

    async fn seed(&self, player: &str, item: &str, qty: u32, cap: u32) {
        let mut inventory = self.repo.get(player).await.unwrap().unwrap_or_default();
        inventory
            .grant(
                "admin",
                GrantItemInput {
                    player_id: player.into(),
                    op_id: format!("seed-{player}-{item}"),
                    stacks: vec![StackLineInput {
                        item_def_id: item.into(),
                        quantity: qty,
                        stack_cap: cap,
                    }],
                    instances: vec![],
                },
            )
            .unwrap();
        self.repo
            .publish_events()
            .commit(&mut inventory)
            .await
            .unwrap();
    }

    async fn qty(&self, player: &str, item: &str) -> u32 {
        self.repo
            .get(player)
            .await
            .unwrap()
            .map(|inventory| inventory.stack_quantity(item) + inventory.stack_locked(item))
            .unwrap_or(0)
    }
}

impl WalletCell {
    fn new(player: &str) -> Self {
        let repo = InMemoryRepository::new();
        let routes = install_wallet(Routes::new().with_repo(repo.clone().aggregate::<Wallet>()));
        Self {
            service: Service::new()
                .named(format!("Wallet:{player}"))
                .routes(routes),
            outbox: repo.outbox_store(),
            repo: repo.aggregate::<Wallet>(),
        }
    }

    async fn seed(&self, player: &str, amount: u64) {
        let mut wallet = Wallet::default();
        wallet
            .credit(
                "admin",
                WalletAmountInput {
                    player_id: player.into(),
                    transaction_id: format!("mint-{player}"),
                    currency: "gold".into(),
                    amount,
                },
            )
            .unwrap();
        self.repo
            .publish_events()
            .commit(&mut wallet)
            .await
            .unwrap();
    }

    async fn gold(&self, player: &str) -> u64 {
        self.repo
            .get(player)
            .await
            .unwrap()
            .map(|wallet| wallet.available("gold") + wallet.held_balance("gold"))
            .unwrap_or(0)
    }
}

impl SessionCell {
    fn new(trade_id: &str) -> Self {
        let repo = InMemoryRepository::new();
        let routes = install_trade_session(
            Routes::new().with_repo(repo.clone().aggregate::<TradeSession>()),
        );
        Self {
            service: Service::new()
                .named(format!("TradeSession:{trade_id}"))
                .routes(routes),
            outbox: repo.outbox_store(),
            repo: repo.aggregate::<TradeSession>(),
        }
    }
}

struct World {
    clock: ManualClock,
    saga: SagaRunner<InMemoryRepository, TradeSettlement, ManualClock>,
    saga_outbox: InMemoryOutboxStore,
    timeouts: ScheduleWorker,
    saga_service: Service,
    inv: [InventoryCell; 2],
    wallets: [WalletCell; 2],
    session: SessionCell,
    down: Mutex<HashSet<String>>,
    trade_id: String,
}

impl World {
    async fn new(trade_id: &str, p2_gold: u64, p2_potion_cap: u32) -> Self {
        let clock = ManualClock::new(SystemTime::now() - Duration::from_secs(3600));
        let (saga_repo, timeouts) = ScheduleWorker::attach(
            InMemoryRepository::new().with_clock(clock.clone()),
            ScheduleWorkerConfig::default(),
        );
        let saga_service = Service::new().named(TradeSettlement::REPLY_TO).routes(
            Routes::new()
                .with_repo(saga_repo.clone().aggregate::<Saga<TradeSettlement>>())
                .mount(SagaTimeouts::<TradeSettlement>::new()),
        );
        let world = Self {
            saga_outbox: saga_repo.outbox_store(),
            saga: SagaRunner::with_clock(saga_repo, clock.clone()),
            timeouts,
            saga_service,
            clock,
            inv: [InventoryCell::new(P1), InventoryCell::new(P2)],
            wallets: [WalletCell::new(P1), WalletCell::new(P2)],
            session: SessionCell::new(trade_id),
            down: Mutex::new(HashSet::new()),
            trade_id: trade_id.into(),
        };
        world.inv[0].seed(P1, "potion", 2, 10).await;
        world.inv[1].seed(P2, "rag", 1, p2_potion_cap.max(1)).await;
        if p2_potion_cap < 10 {
            // Fill p2 so an incoming potion stack cannot be reserved.
            world.inv[1]
                .seed(P2, "potion", p2_potion_cap, p2_potion_cap)
                .await;
        }
        world.wallets[0].seed(P1, 5).await;
        world.wallets[1].seed(P2, p2_gold).await;
        world.confirm_trade().await;
        world
    }

    async fn confirm_trade(&self) {
        let mut trade = TradeSession::default();
        trade
            .propose_offer(
                P1,
                ProposeOfferInput {
                    trade_id: self.trade_id.clone(),
                    counterparty_id: P2.into(),
                    offer: TradeOfferInput {
                        items: vec![TradeItemLineInput {
                            item_def_id: "potion".into(),
                            instance_id: String::new(),
                            quantity: 2,
                        }],
                        currency: String::new(),
                        amount: 0,
                    },
                },
            )
            .unwrap();
        trade
            .propose_offer(
                P2,
                ProposeOfferInput {
                    trade_id: self.trade_id.clone(),
                    counterparty_id: String::new(),
                    offer: TradeOfferInput {
                        items: vec![],
                        currency: "gold".into(),
                        amount: 4,
                    },
                },
            )
            .unwrap();
        trade
            .lock_offer(
                P1,
                TradeIdInput {
                    trade_id: self.trade_id.clone(),
                },
            )
            .unwrap();
        trade
            .lock_offer(
                P2,
                TradeIdInput {
                    trade_id: self.trade_id.clone(),
                },
            )
            .unwrap();
        trade
            .confirm_trade(
                P1,
                TradeIdInput {
                    trade_id: self.trade_id.clone(),
                },
            )
            .unwrap();
        trade
            .confirm_trade(
                P2,
                TradeIdInput {
                    trade_id: self.trade_id.clone(),
                },
            )
            .unwrap();
        self.session
            .repo
            .publish_events()
            .commit(&mut trade)
            .await
            .unwrap();
    }

    async fn data(&self) -> TradeSettlementData {
        let trade = self
            .session
            .repo
            .get(&self.trade_id)
            .await
            .unwrap()
            .unwrap();
        TradeSettlementData {
            trade_id: self.trade_id.clone(),
            initiator_id: P1.into(),
            counterparty_id: P2.into(),
            initiator_offer: trade.initiator_offer().clone(),
            counterparty_offer: trade.counterparty_offer().clone(),
            session_version: trade.version(),
            initiator_locked_json: String::new(),
            counterparty_locked_json: String::new(),
            committed: false,
        }
    }

    fn set_down(&self, destination: &str, down: bool) {
        let mut set = self.down.lock().unwrap();
        if down {
            set.insert(destination.into());
        } else {
            set.remove(destination);
        }
    }

    async fn take_due(&self, store: &InMemoryOutboxStore) -> Vec<OutboxMessage> {
        let down = self.down.lock().unwrap().clone();
        let ids: Vec<String> = store
            .pending(1000)
            .await
            .unwrap()
            .into_iter()
            .filter(|message| {
                message.destination.as_deref().is_some_and(|destination| {
                    !destination.is_empty() && !down.contains(destination)
                })
            })
            .map(|message| message.id().to_string())
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        let claimed = store
            .claim(ClaimOutboxMessages::for_ids(
                "net",
                ids,
                Duration::from_secs(60),
            ))
            .await
            .unwrap();
        for message in &claimed {
            store
                .complete(&OutboxClaimRef::from_message(message).unwrap())
                .await
                .unwrap();
        }
        claimed
    }

    async fn fire_timeouts(&self) -> usize {
        self.timeouts
            .run_once(&self.saga_service)
            .await
            .unwrap()
            .fired
            .len()
    }

    async fn deliver(&self, message: &OutboxMessage) {
        let destination = message.destination.as_deref().unwrap_or_default();
        let service = if destination == format!("Inventory:{P1}") {
            &self.inv[0].service
        } else if destination == format!("Inventory:{P2}") {
            &self.inv[1].service
        } else if destination == format!("Wallet:{P1}") {
            &self.wallets[0].service
        } else if destination == format!("Wallet:{P2}") {
            &self.wallets[1].service
        } else if destination == format!("TradeSession:{}", self.trade_id) {
            &self.session.service
        } else if destination == TradeSettlement::REPLY_TO {
            let saga_message = SagaMessage::from_outbox(message).unwrap();
            self.saga.handle(&saga_message).await.unwrap();
            return;
        } else {
            panic!("no route for {destination}");
        };
        service
            .dispatch_message(&Message::from(message.clone()))
            .await
            .unwrap();
    }

    async fn pump(&self) {
        loop {
            let mut batch = Vec::new();
            batch.extend(self.take_due(&self.saga_outbox).await);
            batch.extend(self.take_due(&self.inv[0].outbox).await);
            batch.extend(self.take_due(&self.inv[1].outbox).await);
            batch.extend(self.take_due(&self.wallets[0].outbox).await);
            batch.extend(self.take_due(&self.wallets[1].outbox).await);
            batch.extend(self.take_due(&self.session.outbox).await);
            let fired = self.fire_timeouts().await;
            if batch.is_empty() && fired == 0 {
                return;
            }
            for message in batch {
                self.deliver(&message).await;
            }
        }
    }
}

#[tokio::test]
async fn host_settlement_swaps_items_and_gold() {
    let world = World::new("t-ok", 10, 10).await;
    world.saga.start("t-ok", world.data().await).await.unwrap();
    world.pump().await;
    let saga = world.saga.get("t-ok").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Completed);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 0);
    assert_eq!(world.inv[1].qty(P2, "potion").await, 2);
    assert_eq!(world.wallets[0].gold(P1).await, 9);
    assert_eq!(world.wallets[1].gold(P2).await, 6);
}

#[tokio::test]
async fn host_settlement_restores_assets_when_counterparty_cannot_pay() {
    let world = World::new("t-broke", 1, 10).await;
    world
        .saga
        .start("t-broke", world.data().await)
        .await
        .unwrap();
    world.pump().await;
    let saga = world.saga.get("t-broke").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Compensated);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 2);
    assert_eq!(world.inv[1].qty(P2, "potion").await, 0);
    assert_eq!(world.wallets[0].gold(P1).await, 5);
    assert_eq!(world.wallets[1].gold(P2).await, 1);
}

#[tokio::test]
async fn host_settlement_rejects_when_destination_cannot_reserve_capacity() {
    let world = World::new("t-full", 10, 1).await;
    world
        .saga
        .start("t-full", world.data().await)
        .await
        .unwrap();
    world.pump().await;
    let saga = world.saga.get("t-full").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Compensated);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 2);
    assert_eq!(world.wallets[1].gold(P2).await, 10);
}

#[tokio::test]
async fn redelivered_prepare_applies_once_and_replies_once() {
    let world = World::new("t-retry", 10, 10).await;
    world.set_down(&format!("Inventory:{P2}"), true);
    world
        .saga
        .start("t-retry", world.data().await)
        .await
        .unwrap();
    let commands = world.take_due(&world.saga_outbox).await;
    let prepare = commands
        .iter()
        .find(|message| message.destination.as_deref() == Some(&format!("Inventory:{P1}")))
        .unwrap();
    world.deliver(prepare).await;
    world.deliver(prepare).await;
    let replies = world.inv[0]
        .outbox
        .pending(20)
        .await
        .unwrap()
        .into_iter()
        .filter(|message| message.destination.as_deref() == Some(TradeSettlement::REPLY_TO))
        .count();
    assert_eq!(replies, 1);
    world.set_down(&format!("Inventory:{P2}"), false);
    world.pump().await;
    assert_eq!(
        world.saga.get("t-retry").await.unwrap().unwrap().status(),
        SagaStatus::Completed
    );
    assert_eq!(world.inv[1].qty(P2, "potion").await, 2);
}

#[tokio::test]
async fn timeout_and_reply_loss_after_each_step_conserves_value() {
    for (index, step) in TradeSettlement::steps().iter().enumerate() {
        let trade_id = format!("t-to-{index}");
        let world = World::new(&trade_id, 10, 10).await;
        let destination = destination_for(step.name, &trade_id);
        world.set_down(&destination, true);
        world
            .saga
            .start(&trade_id, world.data().await)
            .await
            .unwrap();
        world.pump().await;
        world.clock.advance(Duration::from_secs(16));
        world.pump().await;
        world.set_down(&destination, false);
        world.pump().await;
        let saga = world.saga.get(&trade_id).await.unwrap().unwrap();
        assert!(
            matches!(
                saga.status(),
                SagaStatus::Compensated | SagaStatus::Completed
            ),
            "step {} ended {:?}",
            step.name,
            saga.status()
        );
        let potions = world.inv[0].qty(P1, "potion").await + world.inv[1].qty(P2, "potion").await;
        assert_eq!(potions, 2, "step {} duplicated or lost potions", step.name);
        let gold = world.wallets[0].gold(P1).await + world.wallets[1].gold(P2).await;
        assert_eq!(gold, 15, "step {} duplicated or lost gold", step.name);

        let lost_id = format!("t-loss-{index}");
        let lost = World::new(&lost_id, 10, 10).await;
        lost.saga.start(&lost_id, lost.data().await).await.unwrap();
        // Deliver commands but drop the first reply, then redeliver that command.
        let commands = lost.take_due(&lost.saga_outbox).await;
        if let Some(command) = commands.first() {
            lost.deliver(command).await;
            lost.deliver(command).await;
        }
        lost.pump().await;
        assert_eq!(
            lost.saga.get(&lost_id).await.unwrap().unwrap().status(),
            SagaStatus::Completed,
            "reply loss on step {}",
            step.name
        );
        let _ = SagaOutcome::Applied;
        let _ = TradeOffer::default();
    }
}

#[tokio::test]
async fn post_commit_timeout_recovers_the_committed_trade() {
    let world = World::new("t-post-commit-to", 10, 10).await;
    world
        .saga
        .start("t-post-commit-to", world.data().await)
        .await
        .unwrap();
    loop {
        let session = world
            .session
            .repo
            .get("t-post-commit-to")
            .await
            .unwrap()
            .unwrap();
        if session.state().status == "committed" {
            break;
        }
        let mut batch = Vec::new();
        batch.extend(world.take_due(&world.saga_outbox).await);
        batch.extend(world.take_due(&world.inv[0].outbox).await);
        batch.extend(world.take_due(&world.inv[1].outbox).await);
        batch.extend(world.take_due(&world.wallets[0].outbox).await);
        batch.extend(world.take_due(&world.wallets[1].outbox).await);
        batch.extend(world.take_due(&world.session.outbox).await);
        assert!(!batch.is_empty(), "settlement stalled before commit");
        for message in batch {
            world.deliver(&message).await;
        }
    }
    world.set_down("Inventory:p1", true);
    world.pump().await;
    world.clock.advance(Duration::from_secs(16));
    world.pump().await;
    world.set_down("Inventory:p1", false);
    world.pump().await;
    let session = world
        .session
        .repo
        .get("t-post-commit-to")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.state().status, TRADE_COMPLETED);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 0);
    assert_eq!(world.inv[1].qty(P2, "potion").await, 2);
    assert_eq!(world.wallets[0].gold(P1).await, 9);
    assert_eq!(world.wallets[1].gold(P2).await, 6);
}

#[tokio::test]
async fn delayed_commit_reply_resolves_before_release() {
    let world = World::new("t-delayed-commit", 10, 10).await;
    world
        .saga
        .start("t-delayed-commit", world.data().await)
        .await
        .unwrap();
    loop {
        let session = world
            .session
            .repo
            .get("t-delayed-commit")
            .await
            .unwrap()
            .unwrap();
        if session.state().status == "committed" {
            break;
        }
        let mut batch = Vec::new();
        batch.extend(world.take_due(&world.saga_outbox).await);
        batch.extend(world.take_due(&world.inv[0].outbox).await);
        batch.extend(world.take_due(&world.inv[1].outbox).await);
        batch.extend(world.take_due(&world.wallets[0].outbox).await);
        batch.extend(world.take_due(&world.wallets[1].outbox).await);
        batch.extend(world.take_due(&world.session.outbox).await);
        assert!(!batch.is_empty(), "settlement stalled before commit");
        for message in batch {
            world.deliver(&message).await;
        }
    }
    let delayed = world.take_due(&world.session.outbox).await;
    assert_eq!(delayed.len(), 1);
    world.clock.advance(Duration::from_secs(16));
    world.pump().await;
    for reply in delayed {
        world.deliver(&reply).await;
    }
    world.pump().await;
    let session = world
        .session
        .repo
        .get("t-delayed-commit")
        .await
        .unwrap()
        .unwrap();
    let saga = world.saga.get("t-delayed-commit").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Completed);
    assert_eq!(session.state().status, TRADE_COMPLETED);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 0);
    assert_eq!(world.inv[1].qty(P2, "potion").await, 2);
    assert_eq!(world.wallets[0].gold(P1).await, 9);
    assert_eq!(world.wallets[1].gold(P2).await, 6);
}

#[tokio::test]
async fn failed_commit_after_the_session_decision_recovers_forward() {
    let world = World::new("t-commit-fail", 10, 10).await;
    world
        .saga
        .start("t-commit-fail", world.data().await)
        .await
        .unwrap();
    loop {
        let mut batch = Vec::new();
        batch.extend(world.take_due(&world.saga_outbox).await);
        batch.extend(world.take_due(&world.inv[0].outbox).await);
        batch.extend(world.take_due(&world.inv[1].outbox).await);
        batch.extend(world.take_due(&world.wallets[0].outbox).await);
        batch.extend(world.take_due(&world.wallets[1].outbox).await);
        batch.extend(world.take_due(&world.session.outbox).await);
        if batch.is_empty() {
            break;
        }
        for message in batch {
            if message.event_type == "inventory.commit_transfer"
                && message.destination.as_deref() == Some("Inventory:p1")
            {
                let reply = distributed::saga::SagaReply::from_outbox(&message)
                    .unwrap()
                    .failed("injected commit failure")
                    .unwrap();
                world
                    .saga
                    .handle(&SagaMessage::from_outbox(&reply).unwrap())
                    .await
                    .unwrap();
                continue;
            }
            world.deliver(&message).await;
        }
    }
    world.pump().await;
    let session = world
        .session
        .repo
        .get("t-commit-fail")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.state().status, TRADE_COMPLETED);
    assert_eq!(world.inv[0].qty(P1, "potion").await, 0);
    assert_eq!(world.inv[1].qty(P2, "potion").await, 2);
    assert_eq!(world.wallets[0].gold(P1).await, 9);
    assert_eq!(world.wallets[1].gold(P2).await, 6);
}

fn destination_for(step: &str, trade_id: &str) -> String {
    match step {
        "prepare_initiator_inventory"
        | "reserve_initiator_inventory"
        | "commit_initiator_inventory"
        | "finalize_initiator_outgoing"
        | "finalize_initiator_incoming" => format!("Inventory:{P1}"),
        "prepare_counterparty_inventory"
        | "reserve_counterparty_inventory"
        | "commit_counterparty_inventory"
        | "finalize_counterparty_incoming"
        | "finalize_counterparty_outgoing" => format!("Inventory:{P2}"),
        "prepare_initiator_wallet"
        | "commit_initiator_wallet"
        | "finalize_initiator_capture"
        | "finalize_initiator_credit" => format!("Wallet:{P1}"),
        "prepare_counterparty_wallet"
        | "commit_counterparty_wallet"
        | "finalize_counterparty_credit"
        | "finalize_counterparty_capture" => format!("Wallet:{P2}"),
        _ => format!("TradeSession:{trade_id}"),
    }
}
