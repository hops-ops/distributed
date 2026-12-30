//! What a statement reads, collected while it is compiled.
//!
//! Every statement collects its tables. A live one is also compiled in a form
//! that shows which rows it read, so that commits are routed to it row by row
//! (`crate::graphql::live_engine`): each object carries its row's key and the
//! columns other scans link to, and the rows that decide the result without
//! being in it come along in hidden sets:
//!
//! - under a row, the join table's rows of each many-to-many relationship and
//!   the rows of each count;
//! - beside the result, the rows each relationship condition looks for,
//!   whichever row they are related to. A row then meets the condition exactly
//!   when it links to one of them.

use crate::graphql::engine::EngineInner;
use crate::graphql::filter::{CmpOp, FilterExpr};
use crate::graphql::live_engine::{
    argument, column_type, identifies, parameterize, Link, RowRead, Scan, Source,
};
use crate::microsvc::Session;
use crate::table::TableSchema;

use super::binds::{claim_text, BindValue};
use super::evidence::{ScannedSetPlan, MAX_SET_ROWS, QUERY_EVIDENCE_HIDDEN_PREFIX};
use super::filter::compile_filter_expr;
use super::projection::key_expr;
use super::scan::{hops, Hop};
use super::CompileError;

pub(super) struct Reads<'a> {
    inner: &'a EngineInner,
    session: &'a Session,
    /// Every table the statement reads.
    pub(super) tables: Vec<String>,
    /// Only for the routed form of a live statement.
    routing: Option<Routing<'a>>,
}

#[derive(Default)]
struct Routing<'a> {
    read: RowRead,
    /// Every scan, by its number.
    opened: Vec<Opened<'a>>,
    /// The sets beside the result.
    sought: Vec<Sought<'a>>,
    /// Which link decides a relationship condition of a model.
    decided: Vec<(&'a str, FilterExpr, Option<Linked>)>,
}

struct Opened<'a> {
    schema: &'a TableSchema,
    /// What the statement shows of each row: the primary key if it identifies
    /// the row, then the columns other scans link to.
    columns: Vec<String>,
    /// The sets under each row: a scan, its alias, and its `FROM … WHERE …`.
    under: Vec<(usize, String, String)>,
}

/// The rows of `target` that meet `predicate`, or the join table's rows that
/// lead to them.
struct Sought<'a> {
    scan: usize,
    alias: String,
    from: String,
    target: &'a TableSchema,
    target_alias: String,
    predicate: FilterExpr,
}

/// The rows of a scan are tied to those another scan holds: `columns` equal
/// what `source` selects of them.
#[derive(Clone)]
pub(super) struct Linked {
    source: usize,
    columns: Vec<String>,
}

pub(super) fn all_rows() -> FilterExpr {
    FilterExpr::And(Vec::new())
}

impl<'a> Reads<'a> {
    pub(super) fn new(inner: &'a EngineInner, session: &'a Session, routed: bool) -> Self {
        Self {
            inner,
            session,
            tables: Vec::new(),
            routing: routed.then(Routing::default),
        }
    }

    pub(super) fn routed(&self) -> bool {
        self.routing.is_some()
    }

    /// Start a scan of `schema`. Its number means nothing unless the
    /// statement is routed.
    pub(super) fn open(&mut self, schema: &'a TableSchema) -> usize {
        let Some(routing) = &mut self.routing else {
            return 0;
        };
        let columns = if has_identity(schema) {
            schema.primary_key.columns.clone()
        } else {
            Vec::new()
        };
        routing.opened.push(Opened {
            schema,
            columns,
            under: Vec::new(),
        });
        routing.opened.len() - 1
    }

    /// The columns each row of `scan` must show.
    pub(super) fn columns(&self, scan: usize) -> &[String] {
        self.routing
            .as_ref()
            .map_or(&[], |routing| &routing.opened[scan].columns)
    }

    /// Any change to `table` may alter the result.
    pub(super) fn any_row_of(&mut self, table: &str) {
        if let Some(routing) = &mut self.routing {
            routing.read.tables.insert(table.to_string());
        }
    }

    /// `scan` has the rows that meet a row policy and a client's filter and
    /// are `linked`, from the first one on. A link or relationship that cannot
    /// be told from the rows is left out, which only widens the scan.
    ///
    /// Only the client's values become arguments: a policy has the same ones
    /// for every read, so a written row is held against them just once.
    pub(super) fn route(
        &mut self,
        scan: usize,
        [policy, client]: &[FilterExpr; 2],
        linked: Option<&Linked>,
    ) -> Result<(), CompileError> {
        let Some(routing) = &self.routing else {
            return Ok(());
        };
        let schema = routing.opened[scan].schema;
        let (open_client, arguments) = parameterize(client);
        let mut links = Vec::new();
        let mut sources = Vec::new();
        let mut link = |relationship, linked: &Linked| {
            sources.push(linked.source);
            links.push(Link {
                relationship,
                columns: linked.columns.clone(),
            });
        };
        if let Some(linked) = linked {
            link(None, linked);
        }
        for (of_client, given, open) in [(false, policy, policy), (true, client, &open_client)] {
            for (relationship, open) in relationships(given).into_iter().zip(relationships(open)) {
                if let Some(linked) = self.seek(schema, relationship, of_client)? {
                    link(Some(open.clone()), &linked);
                }
            }
        }
        let open = FilterExpr::And(vec![policy.clone(), open_client]);
        let shape = has_identity(schema)
            .then(|| self.inner.change_hub.shape(schema, open, links))
            .flatten();
        let Some(shape) = shape else {
            self.any_row_of(&schema.table_name);
            return Ok(());
        };
        let claims = shape
            .claims()
            .iter()
            .map(|claim| match argument(claim) {
                Some(place) => Ok(arguments[place].clone()),
                None => claim_text(claim, self.session).map(str::to_string),
            })
            .collect::<Result<_, _>>()?;
        if let Some(routing) = &mut self.routing {
            routing.read.scans.push(Scan {
                id: scan,
                shape,
                claims,
                links: sources,
            });
        }
        Ok(())
    }

    /// Tie rows of `schema` to those of `scan`: `ours` equal `theirs`. `None`
    /// when a written row does not tell whether they do.
    fn link(
        &mut self,
        scan: usize,
        theirs: &[&String],
        schema: &TableSchema,
        ours: &[&String],
    ) -> Option<Linked> {
        let routing = self.routing.as_mut()?;
        let opened = &mut routing.opened[scan];
        let types = theirs
            .iter()
            .zip(ours)
            .map(|(theirs, ours)| {
                column_type(opened.schema, theirs).filter(|theirs| {
                    identifies(theirs) && column_type(schema, ours) == Some(*theirs)
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let values = theirs
            .iter()
            .zip(types)
            .map(|(column, column_type)| {
                let known = opened.columns.iter().position(|known| known == *column);
                let place = known.unwrap_or_else(|| {
                    opened.columns.push(column.to_string());
                    opened.columns.len() - 1
                });
                (place, column_type.clone())
            })
            .collect();
        let source = Source { scan, values };
        let sources = &mut routing.read.sources;
        let known = sources.iter().position(|known| *known == source);
        Some(Linked {
            source: known.unwrap_or_else(|| {
                sources.push(source);
                sources.len() - 1
            }),
            columns: ours.iter().map(|column| column.to_string()).collect(),
        })
    }

    /// Follow a relationship down from the row of `scan` at `alias`; returns
    /// what ties the target's rows to it.
    pub(super) fn descend(
        &mut self,
        scan: usize,
        hops: &[Hop<'a>],
        alias: &str,
        join_alias: &str,
    ) -> Result<Option<Linked>, CompileError> {
        let Some((target, joins)) = hops.split_last() else {
            return Ok(None);
        };
        let mut from = scan;
        for join in joins {
            // The join table's rows, whether or not they lead to a target the
            // read may see.
            let linked = self.link(from, &join.from(), join.schema, &join.to());
            let joined = self.open(join.schema);
            self.route(joined, &[all_rows(), all_rows()], linked.as_ref())?;
            if let Some(routing) = &mut self.routing {
                let (table, on) = (&join.schema.table_name, join.on(alias, join_alias));
                let rows = format!("FROM \"{table}\" {join_alias} WHERE {on}");
                routing.opened[scan]
                    .under
                    .push((joined, join_alias.to_string(), rows));
            }
            from = joined;
        }
        Ok(self.link(from, &target.from(), target.schema, &target.to()))
    }

    /// Hold every row a relationship condition on `schema` looks for; returns
    /// what ties the rows that meet the condition to them. `None` when finding
    /// them could take reading a whole table: each table the condition reads
    /// is then watched as a whole.
    fn seek(
        &mut self,
        schema: &'a TableSchema,
        relationship: &FilterExpr,
        of_client: bool,
    ) -> Result<Option<Linked>, CompileError> {
        let FilterExpr::Rel { field, predicate } = relationship else {
            return Ok(None);
        };
        let Some(routing) = &self.routing else {
            return Ok(None);
        };
        let known = routing
            .decided
            .iter()
            .find(|(model, known, _)| *model == schema.model_name && known == relationship);
        if let Some((_, _, linked)) = known {
            return Ok(linked.clone());
        }
        let hops = self.hops(schema, field)?;
        let Some((target, joins)) = hops.split_last() else {
            return Ok(None);
        };
        let found_by_index = is_looked_up(target.schema, predicate)
            && joins.iter().zip(&hops[1..]).all(|(join, next)| {
                next.from()
                    .iter()
                    .any(|column| leads_an_index(join.schema, column))
            });
        let linked = if found_by_index {
            let predicate = predicate.as_ref().clone();
            let condition = match of_client {
                true => [all_rows(), predicate],
                false => [predicate, all_rows()],
            };
            self.hold_sought(schema, &hops, condition)?
        } else {
            self.watch_whole(schema, relationship)?;
            None
        };
        if let Some(routing) = &mut self.routing {
            let decided = (
                schema.model_name.as_str(),
                relationship.clone(),
                linked.clone(),
            );
            routing.decided.push(decided);
        }
        Ok(linked)
    }

    fn hold_sought(
        &mut self,
        schema: &'a TableSchema,
        hops: &[Hop<'a>],
        sought: [FilterExpr; 2],
    ) -> Result<Option<Linked>, CompileError> {
        let mut linked = None;
        let mut from = String::new();
        let mut target: Option<(&'a TableSchema, String)> = None;
        // From the target back to `schema`: each step is tied to the last.
        for (index, hop) in hops.iter().enumerate().rev() {
            let scan = self.open(hop.schema);
            let alias = format!("s{scan}");
            let table = &hop.schema.table_name;
            match &target {
                None => {
                    from = format!("FROM \"{table}\" {alias}");
                    target = Some((hop.schema, alias.clone()));
                    self.route(scan, &sought, None)?;
                }
                Some((_, target_alias)) => {
                    let on = hops[index + 1].on(&alias, target_alias);
                    from = format!("{from} JOIN \"{table}\" {alias} ON {on}");
                    self.route(scan, &[all_rows(), all_rows()], linked.as_ref())?;
                }
            }
            let before = index
                .checked_sub(1)
                .map_or(schema, |before| hops[before].schema);
            linked = self.link(scan, &hop.to(), before, &hop.from());
            if let (Some(routing), Some((target, target_alias))) = (&mut self.routing, &target) {
                routing.sought.push(Sought {
                    scan,
                    alias,
                    from: from.clone(),
                    target,
                    target_alias: target_alias.clone(),
                    predicate: FilterExpr::And(sought.to_vec()),
                });
            }
        }
        Ok(linked)
    }

    /// Any change to a table that `relationship` reads may alter the result.
    fn watch_whole(
        &mut self,
        schema: &'a TableSchema,
        relationship: &FilterExpr,
    ) -> Result<(), CompileError> {
        let FilterExpr::Rel { field, predicate } = relationship else {
            return Ok(());
        };
        let hops = self.hops(schema, field)?;
        for hop in &hops {
            self.any_row_of(&hop.schema.table_name);
        }
        if let Some(target) = hops.last() {
            for nested in relationships(predicate) {
                self.watch_whole(target.schema, nested)?;
            }
        }
        Ok(())
    }

    fn hops(&self, schema: &'a TableSchema, field: &str) -> Result<Vec<Hop<'a>>, CompileError> {
        let relationship = schema
            .relationships
            .iter()
            .find(|relationship| relationship.field_name == field)
            .ok_or_else(|| format!("unknown relationship `{field}`"))?;
        hops(self.inner, schema, relationship)
    }

    /// The rows at `alias` as a hidden set of `scan`: one row more than may
    /// be held shows that there are more.
    fn set(&self, scan: usize, alias: &str, rows: &str) -> (ScannedSetPlan, String) {
        let dialect = self.inner.dialect;
        let ops = dialect.ops();
        let schema = self
            .routing
            .as_ref()
            .map(|routing| routing.opened[scan].schema);
        let columns = self
            .columns(scan)
            .iter()
            .filter_map(|name| {
                schema?
                    .columns
                    .iter()
                    .find(|column| column.column_name == *name)
            })
            .map(|column| key_expr(dialect, alias, column))
            .collect::<Vec<_>>()
            .join(", ");
        let row = match ops.json_cast_fn {
            None => "r".to_string(),
            Some(cast) => format!("{cast}(r)"),
        };
        let set = format!(
            "(SELECT coalesce({}({row}), {}) FROM (SELECT {}({columns}) AS r {rows} LIMIT {}) held)",
            ops.json_agg,
            ops.empty_array,
            ops.build_array,
            MAX_SET_ROWS + 1
        );
        let plan = ScannedSetPlan {
            scan,
            hidden_key: format!("{QUERY_EVIDENCE_HIDDEN_PREFIX}set_{scan}"),
        };
        (plan, ops.nested_json(set))
    }

    /// The rows of `scan` that no object shows, as a set where `rows` is its
    /// `FROM … WHERE …`.
    pub(super) fn hidden_set(
        &self,
        scan: usize,
        alias: &str,
        rows: &str,
    ) -> Option<(ScannedSetPlan, String)> {
        self.routed().then(|| self.set(scan, alias, rows))
    }

    /// The sets each row of `scan` carries.
    pub(super) fn under(&mut self, scan: usize) -> Vec<(ScannedSetPlan, String)> {
        let Some(routing) = &mut self.routing else {
            return Vec::new();
        };
        let under = std::mem::take(&mut routing.opened[scan].under);
        under
            .iter()
            .map(|(scan, alias, rows)| self.set(*scan, alias, rows))
            .collect()
    }

    /// Compile the sets beside the result. Their binds follow all others.
    pub(super) fn beside(
        &mut self,
        binds: &mut Vec<BindValue>,
    ) -> Result<Vec<(ScannedSetPlan, String)>, CompileError> {
        let Some(routing) = &mut self.routing else {
            return Ok(Vec::new());
        };
        let sought = std::mem::take(&mut routing.sought);
        let mut sets = Vec::with_capacity(sought.len());
        for sought in sought {
            let predicate = compile_filter_expr(
                self.inner,
                self.session,
                sought.target,
                &sought.predicate,
                &sought.target_alias,
                binds,
                &mut self.tables,
                0,
            )?;
            let rows = format!("{} WHERE ({predicate})", sought.from);
            sets.push(self.set(sought.scan, &sought.alias, &rows));
        }
        Ok(sets)
    }

    /// How commits are routed to the read. `None` when that is by table.
    pub(super) fn finish(self) -> Option<RowRead> {
        let RowRead {
            mut scans,
            sources,
            mut tables,
        } = self.routing?.read;
        for table in self.tables {
            if !scans.iter().any(|scan| scan.shape.table() == table) {
                tables.insert(table);
            }
        }
        // Any change to these wakes the read: nothing is left to tell apart.
        scans.retain(|scan| !tables.contains(scan.shape.table()));
        (!scans.is_empty()).then_some(RowRead {
            scans,
            sources,
            tables,
        })
    }
}

/// Whether the primary key tells a written row from every other.
fn has_identity(schema: &TableSchema) -> bool {
    let key = &schema.primary_key.columns;
    !key.is_empty()
        && key
            .iter()
            .all(|column| column_type(schema, column).is_some_and(identifies))
}

/// The relationship conditions on a model's own rows, outermost first.
fn relationships(filter: &FilterExpr) -> Vec<&FilterExpr> {
    match filter {
        FilterExpr::And(filters) | FilterExpr::Or(filters) => {
            filters.iter().flat_map(relationships).collect()
        }
        FilterExpr::Not(filter) => relationships(filter),
        FilterExpr::Rel { .. } => vec![filter],
        FilterExpr::Cmp { .. } | FilterExpr::In { .. } | FilterExpr::IsNull { .. } => Vec::new(),
    }
}

fn leads_an_index(schema: &TableSchema, column: &str) -> bool {
    let leads = |columns: &[String]| columns.first().is_some_and(|first| first == column);
    leads(&schema.primary_key.columns) || schema.indexes.iter().any(|index| leads(&index.columns))
}

/// Whether the rows that meet `filter` are found by an index: every way to
/// meet it gives an indexed column its value.
fn is_looked_up(schema: &TableSchema, filter: &FilterExpr) -> bool {
    match filter {
        FilterExpr::And(all) => all.iter().any(|filter| is_looked_up(schema, filter)),
        FilterExpr::Or(any) => any.iter().all(|filter| is_looked_up(schema, filter)),
        FilterExpr::Cmp {
            column,
            op: CmpOp::Eq,
            ..
        }
        | FilterExpr::In {
            column,
            negated: false,
            ..
        } => leads_an_index(schema, column),
        _ => false,
    }
}
