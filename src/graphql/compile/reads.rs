//! What a statement reads, collected while it is compiled.
//!
//! Every statement collects its tables. A live one is also compiled in a form
//! that shows which rows it read, so that commits are routed to it row by row
//! (`crate::graphql::live_engine`). Each object carries its row's key and the
//! columns other scans link to. The rows that decide the result without being
//! in it come beside it, a list for each scan that has them: the join table's
//! rows of a many-to-many relationship, the rows of a count, those that a page
//! with an `offset` comes after, and the rows a relationship condition looks for,
//! whichever row they are related to. A row then meets the condition exactly when
//! it links to one of them.
//!
//! # What the lists may cost
//!
//! A client writes the query, so what routing adds to it has a budget. A list
//! ends at its `LIMIT`, and a scan with more rows is not known: any change to
//! its table wakes the read. The database is asked for [`MAX_HIDDEN_ROWS`]
//! rows at most, whatever the query. To find them it reads rows that the query
//! reads as well, or, for a condition, [`MAX_SOUGHT_ROWS`] by an index.

use std::sync::Arc;

use crate::graphql::engine::EngineInner;
use crate::graphql::filter::{CmpOp, FilterExpr};
use crate::graphql::live_engine::{
    column_type, identifies, relationships, Condition, Link, RowRead, Scan, Source,
};
use crate::microsvc::Session;
use crate::table::{ColumnType, TableSchema};

use super::binds::{claim_text, BindValue};
use super::dialect::placeholder;
use super::evidence::{
    QueryEvidenceKeyPlan, ScannedRowPlan, ScannedSetPlan, MAX_SCANNED_ROWS,
    QUERY_EVIDENCE_HIDDEN_PREFIX,
};
use super::filter::compile_filter_expr;
use super::projection::key_expr;
use super::scan::{hops, Hop, ScanLink};
use super::CompileError;

/// Lists one statement returns beside its result at most, but for the one of the
/// rows that the root list skips: no condition takes its place.
const MAX_SETS: usize = 64;
/// Rows all of them may have together.
const MAX_HIDDEN_ROWS: usize = 4 * MAX_SCANNED_ROWS;
/// Rows looked at to find what one condition looks for. The query looks for it
/// from the other side, and may read none of them.
const MAX_SOUGHT_ROWS: usize = 1_024;

pub(super) struct Reads<'a> {
    inner: &'a EngineInner,
    session: &'a Session,
    /// Every table the statement reads.
    pub(super) tables: Vec<String>,
    /// Whether the statement shows which rows it read.
    routed: bool,
    /// Every scan, by its number.
    opened: Vec<Opened<'a>>,
    /// The scans whose rows can be told apart, and what ties them.
    read: RowRead,
    /// Which link decides a relationship condition of a model.
    decided: Vec<(&'a str, FilterExpr, Option<Link>)>,
}

struct Opened<'a> {
    schema: &'a TableSchema,
    /// What a routed statement shows of each row: the primary key if it
    /// identifies the row, then the columns other scans link to.
    columns: Vec<String>,
    /// Where the result shows the rows. `None`: in a list beside it.
    place: Option<Place>,
    /// The scan has the rows that the root list skips: how they are ordered, and
    /// how many they are at most.
    skipped: Option<(String, u64)>,
}

struct Place {
    /// Response keys from the result to the object of a row, dot-separated.
    path: String,
    /// Whether a list of such objects is there.
    many: bool,
    /// The members of the object that hold [`Opened::columns`].
    hidden_keys: Vec<String>,
}

impl<'a> Reads<'a> {
    pub(super) fn new(inner: &'a EngineInner, session: &'a Session, routed: bool) -> Self {
        Self {
            inner,
            session,
            tables: Vec::new(),
            routed,
            opened: Vec::new(),
            read: RowRead::default(),
            decided: Vec::new(),
        }
    }

    /// Start a scan whose rows are the objects at `path` in the result: one
    /// of them, or a list.
    pub(super) fn open(&mut self, schema: &'a TableSchema, path: &str, many: bool) -> usize {
        let place = Place {
            path: path.to_string(),
            many,
            hidden_keys: Vec::new(),
        };
        self.open_at(schema, Some(place))
    }

    fn open_at(&mut self, schema: &'a TableSchema, place: Option<Place>) -> usize {
        let shows_key = self.routed && has_identity(schema);
        let columns = shows_key.then(|| schema.primary_key.columns.clone());
        self.opened.push(Opened {
            schema,
            columns: columns.unwrap_or_default(),
            place,
            skipped: None,
        });
        self.opened.len() - 1
    }

    /// The columns each row of `scan` must show.
    pub(super) fn columns(&self, scan: usize) -> &[String] {
        &self.opened[scan].columns
    }

    /// The objects of `scan` show these columns; returns where they show the
    /// ones it [must](Self::columns).
    pub(super) fn show(
        &mut self,
        scan: usize,
        keys: &[QueryEvidenceKeyPlan],
    ) -> Option<ScannedRowPlan> {
        let opened = &mut self.opened[scan];
        let shown = |column: &String| keys.iter().find(|key| key.column == *column);
        let hidden_keys: Vec<_> = opened
            .columns
            .iter()
            .filter_map(shown)
            .map(|key| key.hidden_key.clone())
            .collect();
        opened.place.as_mut()?.hidden_keys = hidden_keys.clone();
        (!hidden_keys.is_empty()).then_some(ScannedRowPlan { scan, hidden_keys })
    }

    /// Any change to `table` may alter the result.
    pub(super) fn any_row_of(&mut self, table: &str) {
        self.read.tables.insert(table.to_string());
    }

    /// `scan` has the rows that meet `condition` and are tied to one by
    /// `within`, from the first one on. A link or relationship that cannot be
    /// told from the rows is left out, which only widens the scan.
    pub(super) fn route(
        &mut self,
        scan: usize,
        condition: Condition,
        within: Option<Link>,
    ) -> Result<(), CompileError> {
        if !self.routed {
            return Ok(());
        }
        let schema = self.opened[scan].schema;
        let related = self.related(schema, &condition)?;
        if !has_identity(schema) {
            self.any_row_of(&schema.table_name);
            return Ok(());
        }
        // As [`Scan::rests_on`].
        let unseen = self.read.unseen.contains(&scan);
        let mut decides =
            std::iter::once(&condition.policy).chain(unseen.then_some(&condition.client));
        if !decides.all(|filter| is_decided(filter, &related)) {
            self.read.unsure.insert(scan);
        }
        for link in within.iter().chain(related.iter().map(|(_, link)| link)) {
            self.lead(scan, link);
        }
        let mut claims = Vec::new();
        let mut claim = |name: &str| claims.push(name.to_string());
        condition.policy.visit_claims(&mut claim);
        condition.client.visit_claims(&mut claim);
        claims.sort_unstable();
        claims.dedup();
        let bring = |claim: String| {
            let value = claim_text(&claim, self.session)?.to_string();
            Ok((claim, value))
        };
        let claims = claims
            .into_iter()
            .map(bring)
            .collect::<Result<_, CompileError>>()?;
        self.read.scans.push(Scan {
            id: scan,
            schema: Arc::clone(&self.inner.catalog[&schema.model_name].schema),
            condition,
            claims,
            within,
            related,
            found_by: Vec::new(),
        });
        Ok(())
    }

    /// The links that decide the relationships of a condition on `schema`.
    fn related(
        &mut self,
        schema: &'a TableSchema,
        condition: &Condition,
    ) -> Result<Vec<(FilterExpr, Link)>, CompileError> {
        let mut related = Vec::new();
        for (filter, of_client) in [(&condition.policy, false), (&condition.client, true)] {
            for relationship in relationships(filter) {
                let link = self.seek(schema, relationship, of_client)?;
                related.extend(link.map(|link| (relationship.clone(), link)));
            }
        }
        Ok(related)
    }

    /// Nothing known ties the rows of `scan` to those that they are shown below.
    pub(super) fn cut_off(&mut self, scan: usize) {
        self.read.unsure.insert(scan);
    }

    /// A row that is not shown leads to the rows of `scan` that `link` ties to
    /// it.
    fn lead(&mut self, scan: usize, link: &Link) {
        let Source { scan: from, values } = &self.read.sources[link.source];
        if !self.read.unseen.contains(from) {
            return;
        }
        let types = values.iter().map(|(_, column_type)| column_type.clone());
        let types: Vec<_> = types.collect();
        let source = self.source(scan, link.columns.iter().zip(types));
        let leads = (link.source, source);
        if !self.read.leads.contains(&leads) {
            self.read.leads.push(leads);
        }
    }

    /// These columns of the rows of `scan`, which show them.
    fn source<'c>(
        &mut self,
        scan: usize,
        columns: impl Iterator<Item = (&'c String, ColumnType)>,
    ) -> Source {
        let shown = &mut self.opened[scan].columns;
        let place = |column: &String| {
            let known = shown.iter().position(|known| known == column);
            known.unwrap_or_else(|| {
                shown.push(column.to_string());
                shown.len() - 1
            })
        };
        let (columns, types): (Vec<_>, Vec<_>) = columns.unzip();
        let places = columns.into_iter().map(place);
        Source {
            scan,
            values: places.zip(types).collect(),
        }
    }

    /// Tie rows of `schema` to those of `scan`: `ours` equal `theirs`. `None`
    /// when a written row does not tell whether they do, or when the rows of
    /// `scan` are not known.
    fn link(
        &mut self,
        scan: usize,
        theirs: &[&String],
        schema: &TableSchema,
        ours: &[&String],
    ) -> Option<Link> {
        let opened = &self.opened[scan];
        if !self.routed || opened.place.is_none() && !has_identity(opened.schema) {
            return None;
        }
        let types = theirs
            .iter()
            .zip(ours)
            .map(|(theirs, ours)| {
                let theirs = column_type(opened.schema, theirs).filter(|theirs| {
                    identifies(theirs) && column_type(schema, ours) == Some(*theirs)
                });
                theirs.cloned()
            })
            .collect::<Option<Vec<_>>>()?;
        let source = self.source(scan, theirs.iter().copied().zip(types));
        let sources = &mut self.read.sources;
        let known = sources.iter().position(|known| *known == source);
        Some(Link {
            source: known.unwrap_or_else(|| {
                sources.push(source);
                sources.len() - 1
            }),
            columns: ours.iter().map(|column| column.to_string()).collect(),
        })
    }

    /// Follow a relationship down from the rows of `scan`; returns what ties
    /// the target's rows to them.
    pub(super) fn descend(
        &mut self,
        scan: usize,
        hops: &[Hop<'a>],
    ) -> Result<Option<Link>, CompileError> {
        let Some((target, joins)) = hops.split_last() else {
            return Ok(None);
        };
        let mut from = scan;
        for join in joins {
            // The join table's rows, whether or not they lead to a target the
            // read may see.
            let link = self.link(from, &join.from(), join.schema, &join.to());
            let Some(joined) = self.hold(join.schema, Condition::default(), link)? else {
                return Ok(None);
            };
            self.read.unseen.insert(joined);
            from = joined;
        }
        Ok(self.link(from, &target.from(), target.schema, &target.to()))
    }

    /// Hold the rows of `schema` that meet `condition` and are tied to rows of
    /// the result by `within`; returns their scan. `None` when the table is
    /// watched as a whole instead.
    ///
    /// What several fields count or join at one place is one scan, of the rows
    /// that any of them does.
    pub(super) fn hold(
        &mut self,
        schema: &'a TableSchema,
        mut condition: Condition,
        within: Option<Link>,
    ) -> Result<Option<usize>, CompileError> {
        if !self.routed {
            return Ok(None);
        }
        let known = self.read.scans.iter().position(|known| {
            self.opened[known.id].place.is_none()
                && within.is_some()
                && known.within == within
                && known.schema.model_name == schema.model_name
                && known.condition.policy == condition.policy
        });
        let scan = if let Some(known) = known {
            let known = self.read.scans.remove(known);
            condition.client = either(known.condition.client, condition.client);
            known.id
        } else if within.is_some() && self.has_room(1) {
            self.open_at(schema, None)
        } else {
            self.related(schema, &condition)?;
            self.any_row_of(&schema.table_name);
            return Ok(None);
        };
        self.route(scan, condition, within)?;
        Ok(Some(scan))
    }

    /// Hold the rows that a page of those that meet `condition` skips: of the root
    /// the first `offset`, as `order` puts the rows of an alias; below another row
    /// all that are tied to it.
    pub(super) fn hold_skipped(
        &mut self,
        schema: &'a TableSchema,
        condition: Condition,
        link: &ScanLink,
        offset: u64,
        order: impl FnOnce(&str) -> Result<String, CompileError>,
    ) -> Result<(), CompileError> {
        if !self.routed {
            return Ok(());
        }
        if !link.on.is_empty() {
            return self.hold(schema, condition, link.linked.clone()).map(drop);
        }
        // The database would look at as many as a list may have for nothing.
        if offset > MAX_SCANNED_ROWS as u64 {
            self.any_row_of(&schema.table_name);
            return Ok(());
        }
        let scan = self.open_at(schema, None);
        self.opened[scan].skipped = Some((order(&alias(scan))?, offset));
        self.route(scan, condition, None)
    }

    /// Whether `more` lists fit beside the result.
    fn has_room(&self, more: usize) -> bool {
        let beside = self.opened.iter().filter(|scan| scan.place.is_none());
        beside.count() + more <= MAX_SETS
    }

    /// Hold every row a relationship condition on `schema` looks for; returns
    /// what ties the rows that meet the condition to them. `None` when they
    /// are not found by an index: each table the condition reads is then
    /// watched as a whole.
    fn seek(
        &mut self,
        schema: &'a TableSchema,
        relationship: &FilterExpr,
        of_client: bool,
    ) -> Result<Option<Link>, CompileError> {
        let FilterExpr::Rel { field, predicate } = relationship else {
            return Ok(None);
        };
        let known = self
            .decided
            .iter()
            .find(|(model, known, _)| *model == schema.model_name && known == relationship);
        if let Some((_, _, link)) = known {
            return Ok(link.clone());
        }
        let hops = self.hops(schema, field)?;
        let Some((target, joins)) = hops.split_last() else {
            return Ok(None);
        };
        let found_by_index = looked_up(target.schema, predicate).is_some()
            && joins.iter().zip(&hops[1..]).all(|(join, next)| {
                let key = next.from();
                indexes(join.schema).any(|index| {
                    let leads = index.iter().take(key.len());
                    leads.filter(|column| key.contains(column)).count() == key.len()
                })
            });
        let link = if found_by_index && self.has_room(hops.len()) {
            let predicate = predicate.as_ref().clone();
            let condition = match of_client {
                true => Condition {
                    client: predicate,
                    ..Condition::default()
                },
                false => Condition {
                    policy: predicate,
                    ..Condition::default()
                },
            };
            self.hold_sought(schema, &hops, condition)?
        } else {
            self.watch_whole(schema, relationship)?;
            None
        };
        let model = schema.model_name.as_str();
        self.decided
            .push((model, relationship.clone(), link.clone()));
        Ok(link)
    }

    fn hold_sought(
        &mut self,
        schema: &'a TableSchema,
        hops: &[Hop<'a>],
        sought: Condition,
    ) -> Result<Option<Link>, CompileError> {
        // From the target back to `schema`: each step is tied to the last.
        let mut sought = Some(sought);
        let mut within = None;
        for (index, hop) in hops.iter().enumerate().rev() {
            if sought.is_none() && within.is_none() {
                self.any_row_of(&hop.schema.table_name);
                continue;
            }
            let scan = self.open_at(hop.schema, None);
            self.read.unseen.insert(scan);
            self.route(scan, sought.take().unwrap_or_default(), within)?;
            let before = index
                .checked_sub(1)
                .map_or(schema, |before| hops[before].schema);
            within = self.link(scan, &hop.to(), before, &hop.from());
        }
        Ok(within)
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

    /// Compile the lists beside the result, which the statement has as
    /// `q.result`. Their binds follow all others.
    pub(super) fn beside(
        &mut self,
        binds: &mut Vec<BindValue>,
    ) -> Result<Vec<(ScannedSetPlan, String)>, CompileError> {
        let scans = std::mem::take(&mut self.read.scans);
        let beside = || {
            let is_beside = |scan: &&Scan| self.opened[scan.id].place.is_none();
            scans.iter().filter(is_beside)
        };
        let limit = MAX_SCANNED_ROWS.min(MAX_HIDDEN_ROWS / beside().count().max(1));
        let beside: Vec<_> = beside().collect();
        let mut sets = Vec::with_capacity(beside.len());
        for scan in &beside {
            // From the scan to the one all of them hang on.
            let mut chain = vec![*scan];
            while let Some(next) = chain.last().and_then(|scan| {
                let from = self.read.sources[scan.within.as_ref()?.source].scan;
                beside.iter().find(|scan| scan.id == from)
            }) {
                chain.push(next);
            }
            let plan = ScannedSetPlan {
                scan: scan.id,
                hidden_key: format!("{QUERY_EVIDENCE_HIDDEN_PREFIX}set_{}", scan.id),
            };
            sets.push((plan, self.set(&chain, limit, binds)?));
        }
        self.read.scans = scans;
        Ok(sets)
    }

    /// The rows of the first scan of `chain` as a JSON list, or NULL when the
    /// database had to look at more than `limit` to know them. Each scan hangs
    /// on the next one, and the last on rows of the result or on none.
    fn set(
        &mut self,
        chain: &[&Scan],
        limit: usize,
        binds: &mut Vec<BindValue>,
    ) -> Result<String, CompileError> {
        let ops = self.inner.dialect.ops();
        let (Some(scan), Some(last)) = (chain.first(), chain.last()) else {
            return Err(CompileError::internal("a list of no scan"));
        };
        let mut tables = std::mem::take(&mut self.tables);
        let mut compile = |scan: &Scan, filter: &FilterExpr| {
            let (inner, session, schema) = (self.inner, self.session, &scan.schema);
            compile_filter_expr(
                inner,
                session,
                schema,
                filter,
                &alias(scan.id),
                binds,
                &mut tables,
                0,
            )
        };
        let whole = |scan: &Scan| FilterExpr::from(scan.condition.clone());

        // Binds go by their place in the text: `met` is before `rows`.
        let mut met = Vec::new();
        let mut rows = Vec::new();
        let mut limit = limit;
        let skipped = self.opened[last.id].skipped.as_ref();
        if last.within.is_some() || skipped.is_some() {
            rows.push(compile(last, &whole(last))?);
        } else {
            limit = limit.min(MAX_SOUGHT_ROWS);
            // Rows are found by an index alone, and what else the condition
            // asks is checked on the ones found. A `WHERE` that has it all
            // reads on past every row that fails it.
            let condition = whole(last);
            let found = looked_up(&last.schema, &condition)
                .ok_or_else(|| CompileError::internal("a sought set without an index"))?;
            let of_found = conjuncts(&found);
            if !conjuncts(&condition).iter().all(|of| of_found.contains(of)) {
                met.push(compile(last, &condition)?);
            }
            rows.push(compile(last, &found)?);
        }
        let mut from = format!("\"{}\" {}", last.schema.table_name, alias(last.id));
        for pair in chain.windows(2).rev() {
            let [scan, on] = pair else { continue };
            let equal = self.tied(scan, on);
            let on = equal
                .iter()
                .map(|(ours, theirs)| format!("{ours} = {theirs}"))
                .collect::<Vec<_>>()
                .join(" AND ");
            let join = if last.within.is_some() {
                rows.push(compile(scan, &whole(scan))?);
                "JOIN"
            } else {
                // A row that leads to none was looked at, too.
                met.extend(equal.iter().map(|(ours, _)| format!("{ours} IS NOT NULL")));
                "LEFT JOIN"
            };
            let (table, alias) = (&scan.schema.table_name, alias(scan.id));
            from = format!("{from} {join} \"{table}\" {alias} ON {on}");
        }
        self.tables = tables;
        if let Some(link) = &last.within {
            let ours = link.columns.iter();
            let ours: Vec<_> = ours
                .map(|c| format!("{}.\"{c}\"", alias(last.id)))
                .collect();
            let shown = self.shown(&self.read.sources[link.source])?;
            rows.push(format!("({}) IN ({shown})", ours.join(", ")));
        }

        let columns: Vec<_> = self.opened[scan.id]
            .columns
            .iter()
            .filter_map(|name| scan.schema.columns.iter().find(|c| c.column_name == *name))
            .map(|column| key_expr(self.inner.dialect, &alias(scan.id), column))
            .collect();
        let row = match ops.json_cast_fn {
            None => "r".to_string(),
            Some(cast) => format!("{cast}(r)"),
        };
        let (flag, only) = if met.is_empty() {
            (String::new(), "")
        } else {
            let met = met.join(" AND ");
            (format!(", ({met}) AS met"), " FILTER (WHERE met)")
        };
        let most = limit as u64 + 1;
        let (order, most) = match skipped {
            None => ("", most.to_string()),
            // A bind, as that of the page: another page has the same statement.
            Some((order, skipped)) => {
                binds.push(BindValue::I64(most.min(*skipped) as i64));
                (order.as_str(), placeholder(self.inner.dialect, binds.len()))
            }
        };
        let set = format!(
            "(SELECT CASE WHEN count(*) <= {limit} THEN coalesce({}({row}){only}, {}) END FROM (SELECT {}({}) AS r{flag} FROM {from} WHERE {} {order} LIMIT {most}) held)",
            ops.json_agg,
            ops.empty_array,
            ops.build_array,
            columns.join(", "),
            rows.join(" AND "),
        );
        Ok(ops.nested_json(set))
    }

    /// The columns that tie a row of `scan` to one of `on`, pair by pair.
    fn tied(&self, scan: &Scan, on: &Scan) -> Vec<(String, String)> {
        let column = |scan: &Scan, column: &String| format!("{}.\"{column}\"", alias(scan.id));
        let Some(link) = &scan.within else {
            return Vec::new();
        };
        let theirs = self.read.sources[link.source].values.iter();
        let theirs = theirs.map(|(place, _)| &self.opened[on.id].columns[*place]);
        link.columns
            .iter()
            .zip(theirs)
            .map(|(ours, theirs)| (column(scan, ours), column(on, theirs)))
            .collect()
    }

    /// A subquery for what `source` selects of the rows the result shows.
    fn shown(&self, source: &Source) -> Result<String, CompileError> {
        let ops = self.inner.dialect.ops();
        let places = || {
            self.opened
                .iter()
                .filter_map(|opened| opened.place.as_ref())
        };
        let place = self.opened[source.scan].place.as_ref();
        let place = place.ok_or_else(|| CompileError::internal("a hidden row is not shown"))?;
        // Down from the result, through each list on the way.
        let mut lists: Vec<_> = places()
            .filter(|outer| outer.many && below(&outer.path, &place.path).is_some())
            .map(|outer| outer.path.as_str())
            .collect();
        lists.sort_unstable_by_key(|path| path.len());
        let (mut json, mut at) = ("q.result".to_string(), "");
        let mut from = "q".to_string();
        for (depth, list) in lists.into_iter().enumerate() {
            let elements = ops.elements(&json, below(at, list).unwrap_or_default());
            json = format!("e{depth}.value");
            at = list;
            from = format!("{from}, {elements} e{depth}");
            from.push_str(ops.element_column);
        }
        let row = below(at, &place.path).unwrap_or_default();
        let values = source.values.iter().map(|(column, column_type)| {
            let key = &place.hidden_keys[*column];
            let path = match row {
                "" => key.clone(),
                row => format!("{row}.{key}"),
            };
            let text = ops.text_at(&json, &path);
            match column_type {
                ColumnType::Integer | ColumnType::UnsignedInteger => {
                    format!("CAST({text} AS {})", ops.integer)
                }
                _ => text,
            }
        });
        let values: Vec<_> = values.collect();
        Ok(format!("SELECT {} FROM {from}", values.join(", ")))
    }

    /// How commits are routed to the read. `None` when that is by table.
    pub(super) fn finish(self) -> Option<RowRead> {
        let mut read = self.read;
        for table in self.tables {
            if !read
                .scans
                .iter()
                .any(|scan| scan.schema.table_name == table)
            {
                read.tables.insert(table);
            }
        }
        // Any change to these wakes the read. Which rows of them it holds only
        // says what is sure of the others.
        let whole = |scan: &Scan| read.tables.contains(&scan.schema.table_name);
        if read.scans.iter().all(whole) {
            return None;
        }
        self.inner.change_hub.watch(&mut read);
        // There is one for each subscriber who waits: no room to grow.
        read.scans.shrink_to_fit();
        read.sources.shrink_to_fit();
        read.leads.shrink_to_fit();
        for scan in &mut read.scans {
            scan.claims.shrink_to_fit();
            scan.found_by.shrink_to_fit();
        }
        Some(read)
    }
}

/// A scan's alias in the lists beside the result.
fn alias(scan: usize) -> String {
    format!("s{scan}")
}

/// The response keys that lead from the object at `outer` to the one at
/// `inner`, if that is on the way.
fn below<'p>(outer: &str, inner: &'p str) -> Option<&'p str> {
    let rest = inner.strip_prefix(outer)?;
    if outer.is_empty() || rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix('.')
}

/// Whether the primary key tells a written row from every other.
fn has_identity(schema: &TableSchema) -> bool {
    let key = &schema.primary_key.columns;
    !key.is_empty()
        && key
            .iter()
            .all(|column| column_type(schema, column).is_some_and(identifies))
}

/// The columns of each index of a table, first its primary key.
fn indexes(schema: &TableSchema) -> impl Iterator<Item = &[String]> {
    let declared = schema.indexes.iter().map(|index| index.columns.as_slice());
    std::iter::once(schema.primary_key.columns.as_slice()).chain(declared)
}

/// A condition that a row meets if it meets one of two.
fn either(one: FilterExpr, other: FilterExpr) -> FilterExpr {
    let mut any = match one {
        FilterExpr::Or(any) => any,
        one => vec![one],
    };
    if !any.contains(&other) {
        any.push(other);
    }
    FilterExpr::Or(any)
}

/// Whether each relationship in `filter` has a link that decides it, by a row
/// being there and not by none being there.
fn is_decided(filter: &FilterExpr, related: &[(FilterExpr, Link)]) -> bool {
    match filter {
        FilterExpr::And(all) | FilterExpr::Or(all) => {
            all.iter().all(|filter| is_decided(filter, related))
        }
        FilterExpr::Not(filter) => relationships(filter).is_empty(),
        FilterExpr::Rel { .. } => related.iter().any(|(decided, _)| decided == filter),
        _ => true,
    }
}

/// What a filter is the conjunction of.
fn conjuncts(filter: &FilterExpr) -> Vec<&FilterExpr> {
    match filter {
        FilterExpr::And(all) => all.iter().flat_map(conjuncts).collect(),
        filter => vec![filter],
    }
}

/// The part of `filter` that one index decides, so that the database reads the
/// rows that meet it and no other. `None` when it would have to read on.
fn looked_up(schema: &TableSchema, filter: &FilterExpr) -> Option<FilterExpr> {
    let gives = |filter: &FilterExpr, name: &String| match filter {
        FilterExpr::Cmp { column, op, .. } => *op == CmpOp::Eq && column == name,
        FilterExpr::In {
            column, negated, ..
        } => !negated && column == name,
        _ => false,
    };
    let all = conjuncts(filter);
    let decided = indexes(schema).map(|index| {
        let given = |name| all.iter().find(|filter| gives(filter, name));
        index.iter().map_while(given).collect::<Vec<_>>()
    });
    let most = decided.fold(Vec::new(), |most, decided| {
        if decided.len() > most.len() {
            decided
        } else {
            most
        }
    });
    if !most.is_empty() {
        return Some(FilterExpr::And(
            most.into_iter().copied().cloned().collect(),
        ));
    }
    all.iter().find_map(|filter| match filter {
        FilterExpr::Or(any) => {
            let any = any.iter().map(|filter| looked_up(schema, filter));
            any.collect::<Option<_>>().map(FilterExpr::Or)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphql::{claim, col};
    use crate::table::{PrimaryKey, TableColumn, TableIndex, TableKind};

    /// What finds rows is what one index decides, and no more: the database
    /// would read on past the rows that fail the rest.
    #[test]
    fn rows_are_looked_up_by_what_one_index_decides() {
        let columns = ["id", "tenant", "slug", "owner", "title"];
        let column = |name: &&str| TableColumn::new(*name, *name, ColumnType::Text);
        let schema = TableSchema {
            model_name: "Page".into(),
            table_name: "pages".into(),
            columns: columns.iter().map(column).collect(),
            primary_key: PrimaryKey::new(["id"]),
            version_column: None,
            indexes: vec![
                TableIndex::new(["owner"]),
                TableIndex::new(["tenant", "slug"]),
            ],
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        };
        let is = |column: &str| col(column).eq(claim(column));
        let all = |filters: &[FilterExpr]| Some(FilterExpr::And(filters.to_vec()));
        let either = |filters: &[Option<FilterExpr>]| {
            Some(FilterExpr::Or(filters.iter().flatten().cloned().collect()))
        };
        let of_two = col("owner").is_in([claim("a"), claim("b")]);
        for (filter, found) in [
            (is("id"), all(&[is("id")])),
            (of_two.clone(), all(&[of_two])),
            (is("title"), None),
            (is("slug"), None),
            (col("owner").neq("x"), None),
            (is("title").and(is("owner")), all(&[is("owner")])),
            (
                is("slug").and(is("owner").and(is("tenant"))),
                all(&[is("tenant"), is("slug")]),
            ),
            (
                is("title").and(is("id").or(is("owner").and(is("title")))),
                either(&[all(&[is("id")]), all(&[is("owner")])]),
            ),
            (is("id").or(is("title")), None),
        ] {
            assert_eq!(looked_up(&schema, &filter), found, "{filter:?}");
        }
    }
}
