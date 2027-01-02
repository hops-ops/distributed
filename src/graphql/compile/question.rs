//! Who may see a changed row, when only the database can tell.
//!
//! A row policy says which rows a reader sees. Turned around, it says which
//! readers see a row: its relationships become joins, what is the same for all
//! who read stays in the `WHERE`, and what is compared with a claim is selected.
//! The answer is the values that such claims have.
//!
//! It is asked with the rights of the engine, and no client gets any of it: it
//! decides which reads execute, each with its own claims. It is asked for each
//! change to a table that it reads, whoever may see the row.

use crate::graphql::engine::EngineInner;
use crate::graphql::execute::shift_binds;
use crate::graphql::live_engine::{is_the_same_for_all, Ask, Way};
use crate::microsvc::Session;
use crate::table::{ColumnType, TableSchema};

use super::binds::BindValue;
use super::dialect::SqlDialect;
use super::evidence::QueryEvidencePlan;
use super::filter::{comparand, compile_filter_expr};
use super::projection::{key_expr, SqlPlan};
use super::reads::has_identity;
use super::scan::hops;
use super::CompileError;

/// Rows one question may find. Of more, it does not say which they are.
const MAX_FOUND_ROWS: usize = 4_096;

/// Whom they may concern then. A question that finds more is not answered.
const MAX_CONCERNED: usize = 65_536;

/// What the database is asked of a row that a way to meet a policy leads to.
#[derive(Clone, Debug)]
pub(crate) struct Question {
    /// What it selects, of these [`types`](Self::types).
    selected: Vec<String>,
    /// `FROM` what, and `WHERE` what: all but which row it is of.
    from: String,
    met: String,
    binds: Vec<BindValue>,
    /// The types of what it selects: the primary key of the row, then
    /// [`Way::columns`] and [`Way::link`].
    pub(crate) types: Vec<ColumnType>,
    /// Where the row that it is of can be: first in the table that the policy is
    /// on, then in those that its relationships read.
    pub(crate) tables: Vec<Asked>,
}

/// A table of a [`Question`].
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub(crate) table: String,
    alias: String,
    /// The columns of its primary key.
    pub(crate) key: Vec<(String, ColumnType)>,
}

impl Question {
    /// Whom a row of `schema` concerns that is found by `way`.
    pub(super) fn new(
        inner: &EngineInner,
        schema: &TableSchema,
        way: &Way,
    ) -> Result<Self, CompileError> {
        let alias = |place: usize| format!("t{place}");
        let mut places = vec![schema];
        let mut from = format!("\"{}\" {}", schema.table_name, alias(0));
        let mut tables = vec![Asked::new(schema, alias(0))];
        for joined in &way.joined {
            let source = places[joined.from];
            let mut relationships = source.relationships.iter();
            let relationship = relationships
                .find(|of| of.field_name == joined.field)
                .ok_or_else(|| format!("unknown relationship `{}`", joined.field))?;
            let mut before = alias(joined.from);
            let place = places.len();
            let hops = hops(inner, source, relationship)?;
            for (step, hop) in hops.iter().enumerate() {
                let alias = match step + 1 == hops.len() {
                    true => alias(place),
                    false => format!("x{place}"),
                };
                let on = hop.on(&before, &alias);
                from.push_str(&format!(
                    " JOIN \"{}\" {alias} ON {on}",
                    hop.schema.table_name
                ));
                // Any change to another wakes the read.
                if has_identity(hop.schema) {
                    tables.push(Asked::new(hop.schema, alias.clone()));
                }
                before = alias;
                if step + 1 == hops.len() {
                    places.push(hop.schema);
                }
            }
        }

        let (mut selected, mut types) = (Vec::new(), Vec::new());
        let key = schema.primary_key.columns.iter();
        let own = key.map(|column| (0, column.clone()));
        let link = way.link().iter().map(|column| (0, column.clone()));
        for (place, name) in own.chain(way.columns()).chain(link) {
            let mut columns = places[place].columns.iter();
            let column = columns
                .find(|column| column.column_name == name)
                .ok_or_else(|| format!("unknown column `{name}`"))?;
            types.push(column.column_type.clone());
            selected.push(match column.column_type {
                ColumnType::Boolean => {
                    let value = format!("{}.\"{name}\"", alias(place));
                    format!("CASE WHEN {value} THEN 'true' WHEN NOT {value} THEN 'false' END")
                }
                _ => key_expr(inner.dialect, &alias(place), column),
            });
        }

        let mut binds = Vec::new();
        let mut met = vec!["TRUE".to_string()];
        for (place, filter) in &way.rest {
            // What a claim decides in another way than by being equal, the read
            // does.
            if is_the_same_for_all(filter) {
                met.push(compile_filter_expr(
                    inner,
                    &Session::new(),
                    places[*place],
                    filter,
                    &alias(*place),
                    &mut binds,
                    &mut Vec::new(),
                    0,
                )?);
            }
        }
        Ok(Self {
            selected,
            from,
            met: met.join(" AND "),
            binds,
            types,
            tables,
        })
    }

    /// This for the rows with these `keys` in one of its [`tables`](Self::tables).
    /// It finds a JSON list: for each row the place in `keys` of the one that leads
    /// there, and what it [selects](Self::types). If these are too many, whom they
    /// concern: the same but for the primary key. And NULL if that is too much.
    fn of(
        &self,
        place: usize,
        keys: &[Vec<BindValue>],
        dialect: SqlDialect,
    ) -> (String, Vec<BindValue>) {
        let asked = &self.tables[place];
        let mut binds = Vec::with_capacity(keys.len() + self.binds.len());
        // A few numbers of rows, so that the database has few statements to keep.
        let many = keys.len().next_power_of_two();
        let last = keys.len().saturating_sub(1);
        let rows = (0..many).filter_map(|at| {
            let at = at.min(last);
            let key = asked.key.iter().zip(keys.get(at)?);
            let key = key.map(|((_, column_type), value)| {
                comparand(dialect, column_type, value.clone(), &mut binds)
            });
            Some(format!("({at}, {})", key.collect::<Vec<_>>().join(", ")))
        });
        let rows = rows.collect::<Vec<_>>().join(", ");
        let key = asked.key.iter().enumerate();
        let is_one = key.map(|(at, (column, _))| {
            format!("{}.\"{column}\" = asked.column{}", asked.alias, at + 2)
        });
        let is_one = is_one.collect::<Vec<_>>().join(" AND ");
        // Binds go by their place in the text.
        let met = shift_binds(&self.met, binds.len());
        binds.extend_from_slice(&self.binds);
        let rows = format!(
            "FROM (VALUES {rows}) asked, {} WHERE {is_one} AND {met}",
            self.from
        );

        let ops = dialect.ops();
        let list = |from: usize, rows: &str, most: usize, more: &str| {
            let selected = self.selected.iter().enumerate().skip(from);
            let (selected, names): (String, String) = selected
                .map(|(n, of)| (format!(", {of} AS c{n}"), format!(", c{n}")))
                .unzip();
            let row = format!("{}(n{names})", ops.build_array);
            let row = match ops.json_cast_fn {
                None => row,
                Some(cast) => format!("{cast}({row})"),
            };
            format!(
                "(SELECT CASE WHEN count(*) <= {most} THEN coalesce({}({row}), {}) ELSE {more} END \
                 FROM (SELECT DISTINCT asked.column1 AS n{selected} {rows} LIMIT {}) found)",
                ops.json_agg,
                ops.empty_array,
                most + 1,
            )
        };
        let concerned = list(self.tables[0].key.len(), &rows, MAX_CONCERNED, "NULL");
        let rows = shift_binds(&rows, binds.len());
        let found = list(0, &rows, MAX_FOUND_ROWS, &concerned);
        (ops.nested_json(found), [binds.as_slice(), &binds].concat())
    }
}

impl Asked {
    fn new(schema: &TableSchema, alias: String) -> Self {
        let types = |name: &String| {
            let column = schema.columns.iter().find(|of| of.column_name == *name)?;
            Some((name.clone(), column.column_type.clone()))
        };
        Self {
            table: schema.table_name.clone(),
            alias,
            key: schema
                .primary_key
                .columns
                .iter()
                .filter_map(types)
                .collect(),
        }
    }
}

/// Arguments one function takes: PostgreSQL 100, SQLite 127.
const MAX_ARGUMENTS: usize = 64;

/// One statement that asks all of `questions`: what each finds, in lists of
/// lists. `None` when there is none that the database can be asked.
pub(crate) fn ask(questions: &[Ask], dialect: SqlDialect) -> Option<SqlPlan> {
    let mut binds = Vec::new();
    if questions.iter().all(|ask| ask.of().is_none()) {
        return None;
    }
    let found = questions.iter().map(|ask| {
        let Some((question, place, keys)) = ask.of() else {
            return "NULL".to_string();
        };
        let (sql, more) = question.of(place, &keys, dialect);
        let sql = shift_binds(&sql, binds.len());
        binds.extend(more);
        sql
    });
    let list = |found: &[String]| format!("{}({})", dialect.ops().build_array, found.join(", "));
    let found: Vec<_> = found.collect();
    let found: Vec<_> = found.chunks(MAX_ARGUMENTS).map(list).collect();
    Some(SqlPlan {
        sql: format!("SELECT {}", list(&found)).into(),
        binds,
        bytes_hex_paths: Vec::new(),
        tables_touched: Vec::new(),
        reads_from: 0,
        evidence: QueryEvidencePlan::none(),
        routed: None,
    })
}
