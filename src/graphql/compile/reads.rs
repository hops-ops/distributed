//! What a statement reads, collected while it is compiled.
//!
//! Every statement collects its tables. A live one is also compiled in a form
//! that shows which rows it read, so that commits are routed to it row by row
//! (`crate::graphql::live_engine`). Each object carries its row's key and the
//! columns other scans link to. The rows that decide the result without being
//! in it come beside it, a list for each scan that has them: the join table's
//! rows of a many-to-many relationship, the rows of a count, those that a page
//! with an `offset` comes after, and the rows by which these meet a relationship
//! condition.
//!
//! Of the last, a list has those that go with the rows of the read ([`By::Near`]).
//! They say when one of these stops to meet the condition. Who comes to meet it,
//! the database is asked ([`super::question`]). It has all that the condition looks
//! for ([`By::Whole`]), whichever row they are related to, if a client asks for
//! them and an index finds them, or if the condition is met by none being there.
//! A row then meets it exactly when it links to one of them, or to none.
//!
//! # What the lists may cost
//!
//! A client writes the query, so what routing adds to it has a budget. A list
//! ends at its `LIMIT`, and a scan with more rows is not known: any change to
//! its table wakes the read. The database is asked for [`MAX_HIDDEN_ROWS`]
//! rows at most, whatever the query. To find them it reads rows that the query
//! reads as well, or, for all that a condition looks for, [`MAX_SOUGHT_ROWS`] by an
//! index.

use std::sync::Arc;

use crate::graphql::engine::EngineInner;
use crate::graphql::filter::{CmpOp, FilterExpr};
use crate::graphql::live_engine::{
    column_type, identifies, is_split, relationships, Condition, Link, RowRead, Scan, Source,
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
use super::question::Question;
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
    decided: Vec<Decided<'a>>,
}

/// How a read knows whether a relationship condition is met.
struct Decided<'a> {
    model: &'a str,
    relationship: FilterExpr,
    of_client: bool,
    by: Option<By>,
}

/// The link that decides it.
#[derive(Clone)]
enum By {
    /// To every row that the condition looks for.
    Whole(Link),
    /// To those alone that go with rows the read has. Of another row, the engine
    /// asks the database; or if a client looks for it, any that comes to wakes
    /// the read.
    Near(Link),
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
    /// The scan has only rows that go with one of these: its columns equal what
    /// each selects.
    near: Option<(Vec<String>, Vec<Source>)>,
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
            near: None,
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
        let [related, near] = self.related(Some(scan), schema, &condition)?;
        if !has_identity(schema) {
            self.any_row_of(&schema.table_name);
            return Ok(());
        }
        // As [`Scan::rests_on`].
        let unseen = self.read.unseen.contains(&scan);
        let mut decides =
            std::iter::once(&condition.policy).chain(unseen.then_some(&condition.client));
        let linked = || related.iter().chain(&near);
        if !decides.all(|filter| is_decided(filter, &|of| linked().any(|(by, _)| by == of))) {
            self.read.unsure.insert(scan);
        }
        for link in within.iter().chain(linked().map(|(_, link)| link)) {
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
            near,
            only_tells: false,
            found_by: Vec::new(),
        });
        Ok(())
    }

    /// The links that decide the relationships of a condition on `schema`, which
    /// the rows of `scan` meet: [`Scan::related`] and [`Scan::near`].
    fn related(
        &mut self,
        scan: Option<usize>,
        schema: &'a TableSchema,
        condition: &Condition,
    ) -> Result<[Vec<(FilterExpr, Link)>; 2], CompileError> {
        let [mut related, mut near] = [Vec::new(), Vec::new()];
        // Who comes to see a row by one that it is related to, the engine asks of
        // the rows of a scan that it knows.
        let scan = scan.filter(|_| has_identity(schema));
        for (filter, of_client) in [(&condition.policy, false), (&condition.client, true)] {
            let scan = scan.filter(|_| of_client || is_split(filter));
            let hides = by_not_being_there(filter);
            for relationship in relationships(filter) {
                let scan = scan.filter(|_| !hides.contains(&relationship));
                match self.seek(scan, schema, relationship, of_client)? {
                    Some(By::Whole(link)) => related.push((relationship.clone(), link)),
                    Some(By::Near(link)) => near.push((relationship.clone(), link)),
                    None => {}
                }
            }
        }
        Ok([related, near])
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
            self.related(None, schema, &condition)?;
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
        // The database would look at as many as a list may have for nothing. What
        // goes with the rows is then not known either.
        if offset > MAX_SCANNED_ROWS as u64 {
            self.related(None, schema, &condition)?;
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

    /// Hold what tells whether a row of `schema` meets a relationship condition.
    /// If it meets it by a row being there, and is one of `scan`, those that go
    /// with the rows of `scan` will do. Else that is every row the condition looks
    /// for. `None` when they are not found by an index: each table the condition
    /// reads is then watched as a whole.
    fn seek(
        &mut self,
        scan: Option<usize>,
        schema: &'a TableSchema,
        relationship: &FilterExpr,
        of_client: bool,
    ) -> Result<Option<By>, CompileError> {
        let FilterExpr::Rel { field, predicate } = relationship else {
            return Ok(None);
        };
        let hops = self.hops(schema, field)?;
        let known = self.decided.iter().find(|known| {
            known.model == schema.model_name
                && known.relationship == *relationship
                && match known.by {
                    Some(By::Near(_)) => scan.is_some() && known.of_client == of_client,
                    _ => true,
                }
        });
        if let Some(by) = known.map(|known| known.by.clone()) {
            if let (Some(By::Near(link)), Some(scan)) = (&by, scan) {
                let first = self.read.sources[link.source].scan;
                self.hold_near(first, &hops[0], scan);
            }
            return Ok(by);
        }
        let Some((target, joins)) = hops.split_last() else {
            return Ok(None);
        };
        // What a client looks for comes with the row policy of its table.
        let condition = match (of_client, predicate.as_ref()) {
            (true, FilterExpr::And(all)) if all.len() == 2 => Condition {
                policy: all[0].clone(),
                client: all[1].clone(),
            },
            _ => Condition {
                policy: predicate.as_ref().clone(),
                ..Condition::default()
            },
        };
        let found_by_index = looked_up(target.schema, predicate).is_some()
            && joins.iter().zip(&hops[1..]).all(|(join, next)| {
                let key = next.from();
                indexes(join.schema).any(|index| {
                    let leads = index.iter().take(key.len());
                    leads.filter(|column| key.contains(column)).count() == key.len()
                })
            });
        let has_room = self.has_room(hops.len());
        let scan = scan.filter(|scan| has_room && self.can_be_near(*scan, &hops));
        // Of what a client looks for, the whole tells more.
        let by = if let Some(scan) = scan.filter(|_| !(of_client && found_by_index)) {
            self.hold_those_near(scan, schema, &hops, condition, of_client)?
                .map(By::Near)
        } else if found_by_index && has_room {
            self.hold_sought(schema, &hops, condition)?.map(By::Whole)
        } else {
            self.watch_whole(schema, relationship)?;
            None
        };
        self.decided.push(Decided {
            model: &schema.model_name,
            relationship: relationship.clone(),
            of_client,
            by: by.clone(),
        });
        Ok(by)
    }

    /// Hold every row that `sought` looks for along `hops`; returns what ties the
    /// rows of `schema` to them.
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

    /// The same of those rows alone that go with one of `scan`.
    fn hold_those_near(
        &mut self,
        scan: usize,
        schema: &'a TableSchema,
        hops: &[Hop<'a>],
        sought: Condition,
        of_client: bool,
    ) -> Result<Option<Link>, CompileError> {
        let link = self.hold_sought(schema, hops, sought)?;
        // The scans along `hops`, from `scan` on. What they look for themselves
        // came between.
        let mut along = Vec::new();
        let mut next = link.as_ref().map(|link| link.source);
        while let Some(source) = next {
            let step = self.read.sources[source].scan;
            along.push(step);
            let of_step = self.read.scans.iter().find(|scan| scan.id == step);
            next = of_step.and_then(|scan| Some(scan.within.as_ref()?.source));
        }
        let mut before = scan;
        for (step, hop) in along.iter().zip(hops) {
            self.hold_near(*step, hop, before);
            before = *step;
        }
        let target = along.last().copied();
        for scan in &mut self.read.scans {
            scan.only_tells |= along.contains(&scan.id) && (!of_client || Some(scan.id) != target);
        }
        if of_client {
            // Who sees a row by one of these, no policy says.
            for join in &hops[..hops.len() - 1] {
                self.any_row_of(&join.schema.table_name);
            }
        }
        Ok(link)
    }

    /// The list of `scan` has the rows that `hop` leads to from those of `before`.
    fn hold_near(&mut self, scan: usize, hop: &Hop<'a>, before: usize) {
        let types = hop.from().into_iter().filter_map(|column| {
            let column_type = column_type(self.opened[before].schema, column)?;
            Some((column, column_type.clone()))
        });
        let types: Vec<_> = types.collect();
        let source = self.source(before, types.into_iter());
        let ours = || hop.to().into_iter().cloned().collect();
        let (_, near) = self.opened[scan]
            .near
            .get_or_insert_with(|| (ours(), Vec::new()));
        if !near.contains(&source) {
            near.push(source);
        }
    }

    /// Whether written rows tell what goes along `hops` with a row of `scan`.
    fn can_be_near(&self, scan: usize, hops: &[Hop<'a>]) -> bool {
        let mut before = self.opened[scan].schema;
        hops.iter().all(|hop| {
            let of = std::mem::replace(&mut before, hop.schema);
            let mut pairs = hop.from().into_iter().zip(hop.to());
            has_identity(hop.schema)
                && pairs.all(|(from, to)| {
                    let from = column_type(of, from);
                    from.is_some_and(identifies) && from == column_type(hop.schema, to)
                })
        })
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
        let scans = self.read.scans.clone();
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
        let (Some(scan), Some(last)) = (chain.first(), chain.last()) else {
            return Err(CompileError::internal("a list of no scan"));
        };
        if self.opened[scan.id].near.is_some() {
            return self.set_near(scan, limit, binds);
        }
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
        let rows = format!(
            "FROM {from} WHERE {} {order} LIMIT {most}",
            rows.join(" AND ")
        );
        Ok(self.list(scan, limit, &flag, only, &rows))
    }

    /// What `scan` shows of each of `rows`, a `FROM` and what follows it, as a JSON
    /// list: of those alone that pass `only`, and NULL if they are more than
    /// `limit`.
    fn list(&self, scan: &Scan, limit: usize, flag: &str, only: &str, rows: &str) -> String {
        let ops = self.inner.dialect.ops();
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
        ops.nested_json(format!(
            "(SELECT CASE WHEN count(*) <= {limit} THEN coalesce({}({row}){only}, {}) END FROM (SELECT {}({}) AS r{flag} {rows}) held)",
            ops.json_agg,
            ops.empty_array,
            ops.build_array,
            columns.join(", "),
        ))
    }

    /// As [`set`](Self::set), for a scan that has only rows near to others.
    fn set_near(
        &mut self,
        scan: &Scan,
        limit: usize,
        binds: &mut Vec<BindValue>,
    ) -> Result<String, CompileError> {
        let rows = self.met(scan, binds)?;
        // A row of a join table that leads to none of those looked for says
        // nothing.
        let leads = match &scan.within {
            None => String::new(),
            Some(link) => {
                let source = self.read.sources[link.source].clone();
                let on = self.scan_of(source.scan)?;
                let of = self.met(&on, binds)?;
                let of = format!("SELECT {} {of}", self.theirs(&source).join(", "));
                format!(" AND ({}) IN ({of})", columns_of(scan.id, &link.columns))
            }
        };
        let near = self.near(scan.id, binds)?;
        let most = limit + 1;
        Ok(self.list(
            scan,
            limit,
            "",
            "",
            &format!("{rows}{leads} AND {near} LIMIT {most}"),
        ))
    }

    /// `FROM … WHERE …` for the rows of `scan`, whatever they are tied to.
    fn met(&mut self, scan: &Scan, binds: &mut Vec<BindValue>) -> Result<String, CompileError> {
        let met = compile_filter_expr(
            self.inner,
            self.session,
            &scan.schema,
            &scan.condition.clone().into(),
            &alias(scan.id),
            binds,
            &mut self.tables,
            0,
        )?;
        let table = &scan.schema.table_name;
        Ok(format!("FROM \"{table}\" {} WHERE {met}", alias(scan.id)))
    }

    /// That a row of `scan` goes with one that it is to be [near](Opened::near).
    fn near(&mut self, scan: usize, binds: &mut Vec<BindValue>) -> Result<String, CompileError> {
        let Some((ours, near)) = self.opened[scan].near.clone() else {
            return Err(CompileError::internal("a list of rows near to none"));
        };
        let mut rows = Vec::with_capacity(near.len());
        for source in &near {
            rows.push(self.rows_of(source, binds)?);
        }
        Ok(format!(
            "({}) IN ({})",
            columns_of(scan, &ours),
            rows.join(" UNION ALL ")
        ))
    }

    /// A subquery for what `source` selects of the rows of its scan, wherever the
    /// statement has them.
    fn rows_of(
        &mut self,
        source: &Source,
        binds: &mut Vec<BindValue>,
    ) -> Result<String, CompileError> {
        if self.opened[source.scan].place.is_some() {
            return self.shown(source);
        }
        let scan = self.scan_of(source.scan)?;
        let mut rows = format!("SELECT {} ", self.theirs(source).join(", "));
        rows.push_str(&self.met(&scan, binds)?);
        if self.opened[scan.id].near.is_some() {
            rows.push_str(&format!(" AND {}", self.near(scan.id, binds)?));
        } else if let Some(link) = &scan.within {
            let on = self.read.sources[link.source].clone();
            let on = self.rows_of(&on, binds)?;
            rows.push_str(&format!(
                " AND ({}) IN ({on})",
                columns_of(scan.id, &link.columns)
            ));
        } else {
            let (order, most) = match &self.opened[scan.id].skipped {
                Some((order, skipped)) => (order.as_str(), *skipped),
                None => ("", MAX_SOUGHT_ROWS as u64),
            };
            binds.push(BindValue::I64(most as i64));
            let most = placeholder(self.inner.dialect, binds.len());
            rows = format!("SELECT * FROM ({rows} {order} LIMIT {most}) first_of");
        }
        Ok(rows)
    }

    fn scan_of(&self, id: usize) -> Result<Scan, CompileError> {
        let mut scans = self.read.scans.iter();
        let scan = scans.find(|scan| scan.id == id).cloned();
        scan.ok_or_else(|| CompileError::internal("a list beside rows that are not known"))
    }

    /// The columns that `source` selects of a row of its scan.
    fn theirs(&self, source: &Source) -> Vec<String> {
        let columns = &self.opened[source.scan].columns;
        let names = source
            .values
            .iter()
            .map(|(place, _)| columns[*place].clone());
        names
            .map(|name| format!("{}.\"{name}\"", alias(source.scan)))
            .collect()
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
        let model = |name: &str| Some(Arc::clone(&self.inner.catalog.get(name)?.schema));
        let mut ways = Vec::with_capacity(read.scans.len());
        for scan in &read.scans {
            let mut of_scan = scan.ways(&model);
            for way in &mut of_scan {
                // What compiles in the statement does here. If not, the tables
                // are watched.
                way.question = Some(Question::new(self.inner, &scan.schema, way).ok()?);
            }
            ways.push(of_scan);
        }
        self.inner.change_hub.watch(&mut read, ways);
        // There is one for each subscriber who waits: no room to grow.
        read.scans.shrink_to_fit();
        read.sources.shrink_to_fit();
        read.leads.shrink_to_fit();
        for scan in &mut read.scans {
            scan.claims.shrink_to_fit();
            scan.found_by.shrink_to_fit();
            scan.near.shrink_to_fit();
        }
        Some(read)
    }
}

/// A scan's alias in the lists beside the result.
fn alias(scan: usize) -> String {
    format!("s{scan}")
}

/// These columns of a scan there.
fn columns_of(scan: usize, columns: &[String]) -> String {
    let columns = columns.iter();
    let columns = columns.map(|column| format!("{}.\"{column}\"", alias(scan)));
    columns.collect::<Vec<_>>().join(", ")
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
pub(super) fn has_identity(schema: &TableSchema) -> bool {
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

/// Whether each relationship in `filter` has a link that decides it, which is
/// what `has_link` says, by a row being there and not by none being there.
fn is_decided(filter: &FilterExpr, has_link: &impl Fn(&FilterExpr) -> bool) -> bool {
    match filter {
        FilterExpr::And(all) | FilterExpr::Or(all) => {
            all.iter().all(|filter| is_decided(filter, has_link))
        }
        FilterExpr::Not(filter) => relationships(filter).is_empty(),
        FilterExpr::Rel { .. } => has_link(filter),
        _ => true,
    }
}

/// Those of its [`relationships`] by which a row can meet `filter` because no
/// related row is there.
fn by_not_being_there(filter: &FilterExpr) -> Vec<&FilterExpr> {
    match filter {
        FilterExpr::And(all) | FilterExpr::Or(all) => {
            all.iter().flat_map(by_not_being_there).collect()
        }
        FilterExpr::Not(filter) => relationships(filter),
        _ => Vec::new(),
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
