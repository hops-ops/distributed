//! Which frame each subscriber of one live read gets, and how large it is.
//! What the frames say is checked with every seed.

use distributed::graphql::{claim, col, follow, FilterExpr};
use distributed::table::{RowValue, RowWriteMode, TableMutation};

use super::generate::{TENANTS, TENANT_CLAIM};
use super::*;

const ROWS: usize = 50;
const READ: &str = "t0(order_by: [{ id: asc }]) {
    __typename id owner tenant is_public level seen_at children_1 { __typename id score }
}";

/// Rows of `t0`, each with one of `t1`, that a role reads under `policy` or all of them.
struct Table {
    db: Db,
    engine: GraphqlEngine,
    projector: Option<Projector>,
    state: State,
}

impl Table {
    async fn new(writes: Writes, policy: Option<FilterExpr>) -> Self {
        let db = Db::sqlite().await;
        let state = State::empty(&causal::SCHEMAS);
        let grant = |table: &model::Table| Grant {
            columns: (table.schema.columns.iter())
                .map(|column| column.column_name.clone())
                .collect(),
            rows: policy.clone(),
            limit: None,
            aggregations: false,
        };
        let role = state.tables.iter().map(grant).map(Some).collect();
        let engine = engine(&db, writes, &state, &[role]);
        db.create_tables(state.tables.iter().map(|table| table.schema))
            .await;
        let projector = (writes == Writes::Projector).then(Projector::default);
        let mut table = Self {
            db,
            engine,
            projector,
            state,
        };
        for t in [0, 1] {
            let rows = (0..ROWS).map(|n| table.row(t, n)).collect();
            table.commit(rows).await;
        }
        table
    }

    fn row(&self, table: usize, n: usize) -> TableMutation {
        let schema = |table: usize| self.state.tables[table].schema;
        // From 100, so that they have one order as text and as numbers.
        let id = |table, n| generate::id(&schema(table).columns[0].column_type, 100 + n);
        let schema = schema(table);
        let mut row = generate::random_row(&mut Rng::new(n as u64), schema, id(table, n));
        row.insert("tenant", RowValue::String(TENANTS[0].into()));
        if table == 1 {
            row.insert("t0_id", id(0, n));
        }
        generate::write(schema, row, RowWriteMode::Upsert)
    }

    async fn commit(&mut self, mutations: Vec<TableMutation>) {
        self.state = live::write(&self.db, &mut self.projector, &self.state, &mutations).await;
    }

    async fn set_level(&mut self, n: usize, level: i64) {
        let TableMutation::UpsertRow(mut write) = self.row(0, n) else {
            unreachable!("a row is an upsert");
        };
        write.values.insert("level", RowValue::I64(level));
        self.commit(vec![TableMutation::UpsertRow(write)]).await;
    }

    fn subscribe(&self, differences: bool) -> Subscriber {
        let mut request = Request::new(format!("subscription {{ {READ} }}"));
        let ask = async_graphql::Value::from_json(json!({ "differences": differences }));
        request
            .extensions
            .insert("distributed".into(), ask.unwrap());
        let mut session = session("role0", "u0");
        session.set(TENANT_CLAIM, TENANTS[0]);
        Subscriber {
            frames: self.engine.execute_stream(&session, request),
            shown: None,
        }
    }
}

struct Subscriber {
    frames: stream::BoxStream<'static, async_graphql::Response>,
    shown: Option<Json>,
}

impl Subscriber {
    /// The next frame as it was sent.
    async fn next(&mut self) -> Json {
        let frame = json!(self.frames.next().await.expect("a live query has no end"));
        assert_eq!(frame.get("errors"), None);
        self.shown = follow(self.shown.as_ref(), frame.clone());
        assert!(self.shown.is_some(), "it does not follow: {frame}");
        frame
    }

    fn level(&self, n: usize) -> &Json {
        &self.shown.as_ref().expect("a frame")["data"]["t0"][n]["level"]
    }
}

fn difference(frame: &Json) -> Option<&Json> {
    frame.pointer("/extensions/distributed/difference")
}

/// The number of a frame, and whether it is a difference.
fn kind(frame: &Json) -> (Option<u64>, bool) {
    let complete = frame.pointer("/extensions/distributed/live/frame");
    let number = difference(frame).map(|difference| &difference["frame"]);
    let number = number.or(complete).and_then(Json::as_u64);
    (number, difference(frame).is_some())
}

/// The ways a live read is written and restricted, by what its frames carry.
fn modes() -> [(Writes, Option<FilterExpr>); 3] {
    let mine = || Some(col("tenant").eq(claim(TENANT_CLAIM)));
    [
        (Writes::Projector, mine()),
        (Writes::Projector, None),
        (Writes::PlanWithProtocol, mine()),
    ]
}

#[tokio::test]
async fn each_subscriber_of_one_execution_counts_its_own_frames() {
    for (writes, policy) in modes() {
        let mode = format!("{writes:?}, row policy: {}", policy.is_some());
        let mut table = Table::new(writes, policy).await;
        let mut early = table.subscribe(true);
        assert_eq!(kind(&early.next().await), (Some(1), false));
        table.set_level(30, 1000).await;
        assert_eq!(kind(&early.next().await), (Some(2), true));

        let (mut late, mut plain) = (table.subscribe(true), table.subscribe(false));
        assert_eq!(kind(&late.next().await), (Some(1), false));
        assert_eq!(kind(&plain.next().await), (None, false));

        table.set_level(30, 2000).await;
        let (to_early, to_late, whole) =
            futures_util::join!(early.next(), late.next(), plain.next());
        assert_eq!(kind(&to_early), (Some(3), true));
        assert_eq!(kind(&to_late), (Some(2), true));
        assert_eq!(kind(&whole), (None, false));
        let row = &whole["data"]["t0"][30];
        let changed = match writes {
            Writes::Projector => json!([30, {
                "fields": { "level": { "value": 2000 } }, "revision": ["1", "3"],
            }]),
            _ => json!({ "value": row }),
        };
        let change = json!({ "items": [[0, 30], changed, [31, ROWS - 31]] });
        for frame in [&to_early, &to_late] {
            assert_eq!(frame["data"], Json::Null);
            assert_eq!(difference(frame).unwrap()["change"], change);
        }
        for subscriber in [&early, &late, &plain] {
            assert_eq!(subscriber.shown.as_ref().unwrap()["data"], whole["data"]);
        }

        let (whole, difference) = (whole.to_string().len(), to_early.to_string().len());
        println!(
            "{mode}: one changed row of {ROWS} is {whole} bytes whole, {difference} as a difference"
        );
        assert!(difference * 15 < whole, "{difference} bytes for {whole}");
    }
}

#[tokio::test]
async fn a_subscriber_that_missed_a_result_gets_the_next_one_whole() {
    for (writes, policy) in modes() {
        let mut table = Table::new(writes, policy).await;
        let (mut quick, mut slow) = (table.subscribe(true), table.subscribe(true));
        quick.next().await;
        slow.next().await;
        for (level, number) in [(1000, 2), (2000, 3)] {
            table.set_level(30, level).await;
            // A frame for each commit: `slow` does not look, and misses one.
            assert_eq!(kind(&quick.next().await), (Some(number), true));
        }
        assert_eq!(kind(&slow.next().await), (Some(2), false));
        assert_eq!(slow.level(30), 2000);

        table.set_level(30, 3000).await;
        assert_eq!(
            kind(&slow.next().await),
            (Some(3), true),
            "it has caught up"
        );
        assert_eq!(slow.level(30), 3000);
    }
}

/// The producer keeps nothing to compare with until someone asks.
#[tokio::test]
async fn whoever_asks_first_gets_differences_from_a_running_read() {
    for (writes, policy) in modes() {
        let mut table = Table::new(writes, policy).await;
        let mut plain = table.subscribe(false);
        plain.next().await;
        let mut asking = table.subscribe(true);
        asking.next().await;
        for (number, is_difference) in [(2, false), (3, true), (4, true)] {
            let level = 1000 * number as i64;
            table.set_level(30, level).await;
            assert_eq!(kind(&plain.next().await), (None, false));
            let frame = asking.next().await;
            assert_eq!(kind(&frame), (Some(number), is_difference));
            assert_eq!(asking.level(30), level);
        }
    }
}
