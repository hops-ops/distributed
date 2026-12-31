//! The list rules against SQL where the author's seeds do not go: an
//! `order_by` that names a key column or one column twice, keys of bytes,
//! and long lives of one list.

use common::graphql::Db;
use distributed::graphql::FilterExpr;
use distributed::table::{ColumnType, RowKey, TableColumn};

use super::super::generate::{self, Shape, COLUMNS, DIRECTIONS};
use super::super::{follow, Table};
use crate::graphql_live_oracle::Rng;

const LISTS: usize = 10;
const COMMITS: usize = 120;

async fn check_seed(seed: u64, db: Db) -> [usize; 3] {
    let mut rng = Rng::new(seed);
    let key: &[ColumnType] = rng.pick(&[
        &[ColumnType::Text, ColumnType::Text][..],
        &[ColumnType::Integer, ColumnType::Text],
        &[ColumnType::Bytes],
        &[ColumnType::UnsignedInteger, ColumnType::Boolean],
    ]);
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    });
    let schema = generate::table(key, columns.into());
    let keys = &schema.columns[..key.len()];
    let sorted: Vec<&TableColumn> = schema.columns[key.len()..]
        .iter()
        .filter(|column| column.column_type != ColumnType::Json)
        .collect();
    let shapes = (0..LISTS).map(|_| {
        // Few columns, so that they repeat, and key columns among them.
        let mut few = vec![*rng.pick(&sorted), *rng.pick(&sorted)];
        few.extend(keys);
        let order_by =
            (0..rng.below(5)).map(|_| (rng.pick(&few).column_name.clone(), *rng.pick(&DIRECTIONS)));
        let order_by = order_by.collect();
        Shape {
            policy: match rng.chance(60) {
                true => FilterExpr::And(Vec::new()),
                false => distributed::graphql::col("name").is_null(rng.chance(50)),
            },
            order_by,
            limit: Some(1 + rng.below(4)),
            offset: *rng.pick(&[0, 0, 1, 2]),
        }
    });
    let shapes = shapes.collect();
    let table = Table::new(&db, schema, shapes).await;
    let lists = table.lists();
    let mut keys: Vec<RowKey> = Vec::new();
    let (_, first) = generate::commit(&mut rng, schema, &mut keys, true);
    table.commit(first).await;
    let mut held = table.places(&lists).await;
    let mut counts = [0; 3];
    for commit in 1..=COMMITS {
        let (_, mutations) = generate::commit(&mut rng, schema, &mut keys, false);
        let changes = table.commit(mutations).await;
        let answers = table.places(&lists).await;
        for (n, (list, now)) in lists.iter().zip(answers).enumerate() {
            let before = held[n].take();
            let (how, after) = follow(&table, n, list.as_ref(), before.clone(), &changes).await;
            counts[how] += 1;
            if after.is_some() {
                assert_eq!(
                    after, now,
                    "seed {seed}, commit {commit}, list {n}: the rules, then the database.\n\
                     {:#?}\nbefore: {before:#?}\nchanges: {changes:#?}",
                    table.shapes[n]
                );
            }
            held[n] = after.or(now);
        }
    }
    counts
}

async fn check<F>(dialect: &str, open: impl Fn() -> F)
where
    F: std::future::Future<Output = Option<Db>>,
{
    let (mut sums, mut failed) = ([0; 3], Vec::new());
    for seed in super::seeds() {
        let Some(db) = open().await else {
            return;
        };
        match tokio::spawn(check_seed(seed, db)).await {
            Ok(counts) => sums.iter_mut().zip(counts).for_each(|(sum, n)| *sum += n),
            Err(_) => failed.push(seed),
        }
    }
    println!("{dialect}: known, but one row, asked {sums:?}");
    assert!(failed.is_empty(), "{dialect}: {failed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite_lists() {
    check("sqlite", || async { Some(Db::sqlite().await) }).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread")]
async fn postgres_lists() {
    check("postgres", || Db::postgres("list rules review")).await;
}
