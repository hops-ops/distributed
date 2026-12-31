//! `LiveList::change` against every world.
//!
//! A world is the whole table: each row's sort values, key, and whether it
//! meets the filter. The rules see only the page of it, the change, and what
//! the change's row meets. So each edit is applied and compared with the page
//! of the world after the change, for every world of a small domain. The order
//! here is written from the SQL and shares nothing with the module.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use distributed::graphql::live_list::LiveList;
use distributed::graphql::{FilterExpr, Truth};
use distributed::read_model::RowChange;
use distributed::table::{
    ColumnType, PrimaryKey, RowKey, RowValue, RowValues, TableColumn, TableKind, TableSchema,
    TableSqlDialect,
};

use super::super::apply;
use crate::graphql_live_oracle::Rng;

const KEYS: [&str; 2] = ["k0", "k1"];
const COLUMNS: [&str; 2] = ["a", "b"];

/// `a`, `b`, `k0`, `k1`, and whether it meets the filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Row {
    a: Option<i64>,
    b: Option<i64>,
    key: [i64; 2],
    meets: bool,
}

impl Row {
    fn value(&self, column: &str) -> Option<i64> {
        match column {
            "a" => self.a,
            "b" => self.b,
            "k0" => Some(self.key[0]),
            _ => Some(self.key[1]),
        }
    }

    fn values(&self) -> RowValues {
        let mut values = RowValues::new();
        for column in COLUMNS.iter().chain(&KEYS) {
            let value = self.value(column).map_or(RowValue::Null, RowValue::I64);
            values.insert(*column, value);
        }
        values
    }
}

fn schema() -> TableSchema {
    let nullable = COLUMNS.map(|name| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, ColumnType::Integer)
    });
    let key = KEYS.map(|name| TableColumn {
        primary_key: true,
        ..TableColumn::new(name, name, ColumnType::Integer)
    });
    TableSchema {
        model_name: "World".into(),
        table_name: "worlds".into(),
        columns: nullable.into_iter().chain(key).collect(),
        primary_key: PrimaryKey::new(KEYS),
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
}

#[derive(Clone, Debug)]
struct Config {
    postgres: bool,
    order_by: Vec<(&'static str, &'static str)>,
    limit: usize,
    offset: usize,
}

impl Config {
    /// `ORDER BY` as `compile_order_by` writes it, read by the manuals.
    fn order(&self, left: &Row, right: &Row) -> Ordering {
        let key = KEYS.map(|key| (key, "asc"));
        for (column, direction) in self.order_by.iter().chain(&key) {
            let nulls_first = match *direction {
                "asc_nulls_first" | "desc_nulls_first" => true,
                "asc_nulls_last" | "desc_nulls_last" => false,
                "asc" => !self.postgres,
                "desc" => self.postgres,
                other => panic!("{other}"),
            };
            let order = match (left.value(column), right.value(column)) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) if nulls_first => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) if nulls_first => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) if direction.starts_with("desc") => right.cmp(&left),
                (Some(left), Some(right)) => left.cmp(&right),
            };
            if order.is_ne() {
                return order;
            }
        }
        Ordering::Equal
    }

    fn sorted(&self, world: &[Row]) -> Vec<Row> {
        let mut rows: Vec<Row> = world.iter().filter(|row| row.meets).copied().collect();
        rows.sort_by(|left, right| self.order(left, right));
        rows
    }

    fn page(&self, world: &[Row]) -> Vec<Row> {
        let rows = self.sorted(world).into_iter();
        rows.skip(self.offset).take(self.limit).collect()
    }

    fn list(&self, schema: &TableSchema) -> LiveList {
        let dialect = match self.postgres {
            true => TableSqlDialect::Postgres,
            false => TableSqlDialect::Sqlite,
        };
        let every_row = FilterExpr::And(Vec::new());
        let Self { limit, offset, .. } = *self;
        LiveList::new(schema, dialect, &every_row, &self.order_by, limit, offset).expect("integers")
    }
}

fn places(list: &LiveList, rows: &[Row]) -> Vec<Vec<RowValue>> {
    let place = |row: &Row| {
        let values = row.values();
        list.place(|column| values.get(column)).expect("integers")
    };
    rows.iter().map(place).collect()
}

#[derive(Debug, Default)]
struct Count {
    known: usize,
    next: usize,
    empty_next: usize,
    asked: usize,
    /// The row that `next` found was on the page already.
    held: usize,
}

/// A change to `world`: the row at `key` is now `row`.
fn after(world: &[Row], key: [i64; 2], row: Option<Row>) -> Vec<Row> {
    let others = world.iter().filter(|other| other.key != key).copied();
    others.chain(row).collect()
}

fn published(key: [i64; 2], row: Option<Row>) -> RowChange {
    let [k0, k1] = key.map(RowValue::I64);
    RowChange {
        key: RowKey::new([("k0", k0), ("k1", k1)]),
        row: row.map(|row| row.values()),
    }
}

/// `held` after the change as the rules have it, with `next` answered from
/// `now`. `None` when they ask.
#[allow(clippy::too_many_arguments)]
fn follow(
    config: &Config,
    schema: &TableSchema,
    list: &LiveList,
    held: &[Vec<RowValue>],
    change: &RowChange,
    meets: Option<bool>,
    now: &[Row],
    count: &mut Count,
) -> Option<Vec<Vec<RowValue>>> {
    let Some(edit) = list.change(held, change, meets) else {
        count.asked += 1;
        return None;
    };
    let mut held = held.to_vec();
    let next = edit.next.clone();
    apply(edit, &mut held, config.limit);
    let Some(next) = next else {
        count.known += 1;
        return Some(held);
    };
    let behind = config.sorted(now).into_iter().find(|row| {
        let met = next.met_by(schema, &row.values(), &|_, _| None, &|_| Truth::Unknown);
        met.expect("a cursor over integers is decided")
    });
    count.empty_next += usize::from(behind.is_none());
    let found = behind.map(|row| row.values());
    let Some(edit) = list.answer(&held, found.as_ref()) else {
        count.held += 1;
        return None;
    };
    apply(edit, &mut held, config.limit);
    count.next += 1;
    Some(held)
}

const DIRECTIONS: [&str; 6] = super::super::generate::DIRECTIONS;

fn check(
    config: &Config,
    schema: &TableSchema,
    list: &LiveList,
    world: &[Row],
    key: [i64; 2],
    row: Option<Row>,
    count: &mut Count,
) {
    let held = places(list, &config.page(world));
    let now = after(world, key, row);
    let expected = places(list, &config.page(&now));
    let change = published(key, row);
    let known = Some(row.is_some_and(|row| row.meets));
    for meets in [known, None] {
        if row.is_none() && meets.is_none() {
            continue;
        }
        let given = follow(config, schema, list, &held, &change, meets, &now, count);
        if let Some(given) = given {
            assert_eq!(
                given,
                expected,
                "{config:?}\nworld {:?}\nchange {key:?} to {row:?}, meets {meets:?}\nheld {held:?}",
                config.sorted(world),
            );
        }
    }
}

/// Every table of at most three rows (four with `REVIEW_KEYS=4`) whose sort value is NULL, 1 or 2 and that
/// meet the filter or not, in every order, page and dialect, and every change
/// of one row, also of one that is new.
#[test]
fn every_small_world() {
    let schema = schema();
    let mut states = vec![None];
    for a in [None, Some(1), Some(2)] {
        for meets in [true, false] {
            states.push(Some((a, meets)));
        }
    }
    let keys = super::number("REVIEW_KEYS", 3) as usize;
    let row = |key: usize, state: Option<(Option<i64>, bool)>| {
        state.map(|(a, meets)| Row {
            a,
            b: None,
            key: [0, key as i64],
            meets,
        })
    };
    let mut worlds = Vec::new();
    for n in 0..states.len().pow(keys as u32) {
        let digit = |key: usize| n / states.len().pow(key as u32) % states.len();
        let rows = (0..keys).filter_map(|key| row(key, states[digit(key)]));
        worlds.push(rows.collect::<Vec<Row>>());
    }
    let mut orders: Vec<Vec<(&'static str, &'static str)>> =
        DIRECTIONS.map(|direction| vec![("a", direction)]).into();
    orders.extend([vec![], vec![("k1", "desc")]]);
    let mut count = Count::default();
    for order_by in orders {
        for postgres in [false, true] {
            for limit in 0..=3 {
                for offset in 0..=2 {
                    let config = Config {
                        postgres,
                        order_by: order_by.clone(),
                        limit,
                        offset,
                    };
                    let list = config.list(&schema);
                    for world in &worlds {
                        // The other keys change alike: only the place matters.
                        for key in 0..keys {
                            for state in &states {
                                let now = row(key, *state);
                                let key = [0, key as i64];
                                check(&config, &schema, &list, world, key, now, &mut count);
                            }
                        }
                    }
                }
            }
        }
    }
    println!("{count:?}");
    assert!(
        count.known > 1_000_000 && count.empty_next > 10_000,
        "{count:?}"
    );
}

fn some_config(rng: &mut Rng) -> Config {
    let columns = ["a", "b", "k0", "k1"];
    let order_by = (0..rng.below(5)).map(|_| {
        // A column may come twice, and a key column in either direction.
        (*rng.pick(&columns), *rng.pick(&DIRECTIONS))
    });
    Config {
        order_by: order_by.collect(),
        postgres: rng.chance(50),
        limit: rng.below(6),
        offset: *rng.pick(&[0, 0, 1, 2, 3]),
    }
}

fn some_row(rng: &mut Rng, key: [i64; 2]) -> Row {
    let value = |rng: &mut Rng| *rng.pick(&[None, Some(1), Some(2), Some(3)]);
    Row {
        a: value(rng),
        b: value(rng),
        key,
        meets: rng.chance(75),
    }
}

/// Two sort columns, a key of two, any `order_by`; and each list is carried
/// from change to change, so that one row changes, leaves, returns and is
/// deleted again and again.
#[test]
fn long_carried_lists() {
    let schema = schema();
    let mut count = Count::default();
    for seed in 0..super::number("REVIEW_LISTS", 2_000) {
        let mut rng = Rng::new(seed);
        let config = some_config(&mut rng);
        let list = config.list(&schema);
        let keys: Vec<[i64; 2]> = (0..3).flat_map(|a| [[a, 0], [a, 1], [a, 2]]).collect();
        let mut world: Vec<Row> = Vec::new();
        for key in &keys {
            if rng.chance(60) {
                world.push(some_row(&mut rng, *key));
            }
        }
        let mut held = places(&list, &config.page(&world));
        let mut trail = Vec::new();
        for _ in 0..100 {
            let key = *rng.pick(&keys);
            let row = (!rng.chance(30)).then(|| some_row(&mut rng, key));
            world = after(&world, key, row);
            let change = published(key, row);
            trail.push((key, row));
            let meets = Some(row.is_some_and(|row| row.meets));
            let given = follow(
                &config, &schema, &list, &held, &change, meets, &world, &mut count,
            );
            let expected = places(&list, &config.page(&world));
            if let Some(given) = given {
                assert_eq!(given, expected, "seed {seed} {config:?}\n{trail:#?}");
            }
            held = expected;
        }
    }
    println!("{count:?}");
    assert!(count.known > 50_000, "{count:?}");
}

/// The database is ahead of the changes, by up to six of them: they arrive in
/// the order of the commits, and the first list, every list that is asked for
/// and every `next` comes from the table as it is by then. A list is SQL's
/// whenever it has taken all that the database has.
#[test]
fn the_database_is_ahead() {
    let schema = schema();
    let mut count = Count::default();
    let mut caught_up = 0;
    for seed in 0..super::number("REVIEW_LISTS", 2_000) {
        let mut rng = Rng::new(seed);
        let config = some_config(&mut rng);
        let list = config.list(&schema);
        let keys: Vec<[i64; 2]> = (0..3).flat_map(|a| [[a, 0], [a, 1], [a, 2]]).collect();
        let mut world: Vec<Row> = Vec::new();
        let mut held = Vec::new();
        let mut pending = VecDeque::new();
        let mut trail = Vec::new();
        for _ in 0..200 {
            if pending.len() < 6 && rng.chance(50) {
                let key = *rng.pick(&keys);
                let row = (!rng.chance(30)).then(|| some_row(&mut rng, key));
                world = after(&world, key, row);
                pending.push_back((key, row));
                trail.push(format!("commit {key:?} {row:?}"));
                continue;
            }
            let Some((key, row)) = pending.pop_front() else {
                continue;
            };
            let change = published(key, row);
            let meets = Some(row.is_some_and(|row| row.meets));
            let given = follow(
                &config, &schema, &list, &held, &change, meets, &world, &mut count,
            );
            trail.push(format!("change {key:?} {row:?}: {given:?}"));
            let now = places(&list, &config.page(&world));
            held = given.unwrap_or_else(|| now.clone());
            if pending.is_empty() {
                caught_up += 1;
                assert_eq!(held, now, "seed {seed} {config:?}\n{trail:#?}");
            }
        }
    }
    println!("{caught_up} times caught up, {count:?}");
    assert!(
        caught_up > 10_000 && count.next > 1_000 && count.held > 10,
        "{caught_up} {count:?}"
    );
}

/// What the rules ask for although every world they cannot tell apart gives
/// one answer. Not a defect: the price of the rules, to print.
#[test]
fn what_is_asked_in_vain() {
    let schema = schema();
    let states: Vec<Option<(Option<i64>, bool)>> = [None]
        .into_iter()
        .chain([None, Some(1), Some(2)].map(|a| Some((a, true))))
        .collect();
    let mut asked = BTreeMap::<(usize, usize, bool), [usize; 2]>::new();
    for offset in 0..=1 {
        for limit in 1..=2 {
            for by_key in [false, true] {
                let config = Config {
                    postgres: false,
                    order_by: if by_key { vec![] } else { vec![("a", "asc")] },
                    limit,
                    offset,
                };
                let list = config.list(&schema);
                // What each question may have as its answer.
                let mut answers = BTreeMap::<String, (bool, BTreeSet<Vec<Row>>)>::new();
                for n in 0..states.len().pow(4) {
                    let rows = (0..4_u32).filter_map(|key| {
                        let state = states[n / states.len().pow(key) % states.len()]?;
                        Some(Row {
                            a: state.0,
                            b: None,
                            key: [0, i64::from(key)],
                            meets: state.1,
                        })
                    });
                    let world: Vec<Row> = rows.collect();
                    for key in 0..4_i64 {
                        for state in &states {
                            let key = [0, key];
                            let row = state.map(|(a, meets)| Row {
                                a,
                                b: None,
                                key,
                                meets,
                            });
                            let held = places(&list, &config.page(&world));
                            let change = published(key, row);
                            let edit = list.change(&held, &change, Some(row.is_some()));
                            let answer = config.page(&after(&world, key, row));
                            answers
                                .entry(format!("{held:?} {change:?}"))
                                .or_insert((edit.is_none(), BTreeSet::new()))
                                .1
                                .insert(answer);
                        }
                    }
                }
                let sums = asked.entry((offset, limit, by_key)).or_default();
                for (ask, answers) in answers.values() {
                    sums[0] += usize::from(*ask);
                    sums[1] += usize::from(*ask && answers.len() == 1);
                }
            }
        }
    }
    for ((offset, limit, by_key), [asked, in_vain]) in asked {
        println!("offset {offset} limit {limit} by key alone {by_key}: {in_vain} of {asked}");
    }
}
