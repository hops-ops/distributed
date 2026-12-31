//! The independent model: rows in memory, and which of them a role may see.
//!
//! It reads the generated [`FilterExpr`] as plain data and evaluates it here.
//! The framework also ships an evaluator; calling it would hide a bug the two
//! share, so this file must never use it.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use distributed::graphql::{CmpOp, FilterExpr, LitValue, Operand};
use distributed::table::{
    ColumnType, DeleteTableRowMutation, PatchTableRowMutation, RelationshipDef, RelationshipKind,
    RowValue, RowValues, TableMutation, TableRowMutation, TableSchema,
};
use serde_json::Value as Json;

use super::causal::Change;
use super::generate::BLOBS;

/// What one role may read of one table.
#[derive(Clone, Debug)]
pub struct Grant {
    pub columns: Vec<String>,
    pub rows: Option<FilterExpr>,
    pub limit: Option<u64>,
    pub aggregations: bool,
}

pub type Claims = BTreeMap<&'static str, String>;

/// Who is asking: a grant (or none) per table, and claim values.
pub struct Viewer<'a> {
    pub grants: &'a [Option<Grant>],
    pub claims: &'a Claims,
}

impl Viewer<'_> {
    pub fn sees_everything(&self) -> bool {
        let open = |grant: &Option<Grant>| grant.as_ref().is_some_and(|grant| grant.rows.is_none());
        self.grants.iter().all(open)
    }
}

/// Some members are asked for under another name, or under two.
pub const RENAMED: &str = "x_";

fn original(key: &str) -> &str {
    key.strip_prefix(RENAMED).unwrap_or(key)
}

/// One selected list, object or aggregate, and what is selected inside it.
#[derive(Clone, Debug)]
pub struct Selection {
    /// The table for the root, the relationship's field below it.
    pub field: String,
    pub table: usize,
    /// Rendered with its parentheses, or empty.
    pub arguments: String,
    pub columns: Vec<String>,
    pub related: Vec<Selection>,
    /// `<field>_aggregate { aggregate { count } nodes { .. } }`.
    pub aggregate: bool,
}

impl Selection {
    pub fn key(&self) -> String {
        if self.aggregate {
            format!("{}_aggregate", self.field)
        } else {
            self.field.clone()
        }
    }

    pub fn render(&self) -> String {
        let related = self.related.iter().enumerate();
        let related: Vec<String> = related
            .map(|(n, related)| match n % 2 {
                0 => related.render(),
                _ => format!("{RENAMED}{}: {}", related.key(), related.render()),
            })
            .collect();
        let columns = self.columns.iter().enumerate();
        let columns: Vec<String> = columns
            .map(|(n, column)| match n % 3 {
                0 => column.clone(),
                1 => format!("{RENAMED}{column}: {column}"),
                _ => format!("{column} {RENAMED}{column}: {column}"),
            })
            .collect();
        // The generated clients ask for the name of each object.
        let columns = columns.join(" ");
        let rows = format!("{{ __typename {columns} {} }}", related.join(" "));
        let head = format!("{}{}", self.key(), self.arguments);
        if self.aggregate {
            format!("{head} {{ __typename aggregate {{ __typename count }} nodes {rows} }}")
        } else {
            format!("{head} {rows}")
        }
    }
}

#[derive(Clone)]
pub struct Table {
    pub schema: &'static TableSchema,
    pub rows: Vec<RowValues>,
}

impl Table {
    pub fn find(&self, id: &RowValue) -> Option<&RowValues> {
        self.rows.iter().find(|row| row.get("id") == Some(id))
    }

    fn column_type(&self, column: &str) -> &ColumnType {
        let column = self
            .schema
            .columns
            .iter()
            .find(|known| known.column_name == column);
        &column.expect("a declared column").column_type
    }
}

/// Every table's rows at one commit.
#[derive(Clone)]
pub struct State {
    pub tables: Vec<Table>,
}

impl State {
    pub fn empty(schemas: &[&'static TableSchema]) -> Self {
        let table = |schema: &&'static TableSchema| Table {
            schema,
            rows: Vec::new(),
        };
        Self {
            tables: schemas.iter().map(table).collect(),
        }
    }

    pub fn table_of(&self, model: &str) -> usize {
        self.tables
            .iter()
            .position(|table| table.schema.model_name == model)
            .expect("a declared model")
    }

    /// The table `mutation` writes, and the id of its row.
    pub fn target(&self, mutation: &TableMutation) -> (usize, RowValue) {
        let (TableMutation::UpsertRow(TableRowMutation { schema, key, .. })
        | TableMutation::PatchRow(PatchTableRowMutation { schema, key, .. })
        | TableMutation::DeleteRow(DeleteTableRowMutation { schema, key, .. })) = mutation;
        let id = key.get("id").expect("a key is an id").clone();
        (self.table_of(&schema.model_name), id)
    }

    pub fn apply(&mut self, mutation: &TableMutation) {
        let (table, id) = self.target(mutation);
        let rows = &mut self.tables[table].rows;
        let at = rows.iter().position(|row| row.get("id") == Some(&id));
        match (mutation, at) {
            (TableMutation::UpsertRow(write), Some(at)) => rows[at] = write.values.clone(),
            (TableMutation::UpsertRow(write), None) => rows.push(write.values.clone()),
            (TableMutation::PatchRow(write), Some(at)) => {
                for (column, value) in write.patch.iter() {
                    rows[at].insert(column, value.clone());
                }
            }
            (TableMutation::DeleteRow(_), Some(at)) => {
                rows.remove(at);
            }
            (_, None) => unreachable!("only an existing row is patched or deleted"),
        }
    }

    /// The row `mutation` writes, as it is here.
    pub fn change(&self, mutation: &TableMutation) -> Change {
        let (table, id) = self.target(mutation);
        let row = self.tables[table].find(&id).cloned();
        Change { table, id, row }
    }

    /// Whether the row `mutation` writes is here, and `viewer` may see it.
    pub fn sees(&self, viewer: &Viewer, mutation: &TableMutation) -> bool {
        let (table, id) = self.target(mutation);
        self.visible(viewer, table)
            .iter()
            .any(|row| row.get("id") == Some(&id))
    }

    /// The rows of `table` that `viewer`'s row policy lets through.
    pub fn visible(&self, viewer: &Viewer, table: usize) -> Vec<&RowValues> {
        let rows = self.tables[table].rows.iter().collect();
        self.permitted(viewer, table, rows)
    }

    fn permitted<'a>(
        &self,
        viewer: &Viewer,
        table: usize,
        mut rows: Vec<&'a RowValues>,
    ) -> Vec<&'a RowValues> {
        let Some(grant) = &viewer.grants[table] else {
            return Vec::new();
        };
        rows.retain(|row| match &grant.rows {
            None => true,
            Some(policy) => self.holds(table, row, policy, viewer.claims) == Some(true),
        });
        rows
    }

    /// Whether `data`, an answer to `read`, holds only what `viewer` may see.
    pub fn permits(&self, viewer: &Viewer, read: &Selection, data: &Json) -> bool {
        let rows = self.tables[read.table].rows.iter().collect();
        only_key(data, &read.key())
            .is_some_and(|shown| self.permits_field(viewer, read, rows, shown))
    }

    /// `shown` must be drawn from the permitted rows among `candidates`. A
    /// field with no arguments and no page cap must also be all of them: that
    /// keeps this model honest, since one that permitted too much would
    /// otherwise pass everything.
    fn permits_field(
        &self,
        viewer: &Viewer,
        read: &Selection,
        candidates: Vec<&RowValues>,
        shown: &Json,
    ) -> bool {
        let permitted = self.permitted(viewer, read.table, candidates);
        let unfiltered = read.arguments.is_empty();
        let capped = viewer.grants[read.table]
            .as_ref()
            .is_some_and(|grant| grant.limit.is_some());

        let shown = if read.aggregate {
            let count = shown["aggregate"]["count"].as_u64().map(|n| n as usize);
            let Some(count) = count else { return false };
            if count > permitted.len() || (unfiltered && count != permitted.len()) {
                return false;
            }
            &shown["nodes"]
        } else {
            shown
        };
        // A belongs-to object is a list of at most one row.
        let objects: Vec<&Json> = match shown {
            Json::Array(objects) => objects.iter().collect(),
            Json::Null => Vec::new(),
            object => vec![object],
        };
        objects.len() <= permitted.len()
            && (!unfiltered || capped || objects.len() == permitted.len())
            && objects.iter().all(|object| {
                permitted
                    .iter()
                    .any(|row| self.shows(viewer, read, row, object))
            })
    }

    /// Whether `object` is `row` as `viewer` may see it: granted columns with
    /// the row's values, relationships that are themselves permitted, and
    /// nothing else.
    fn shows(&self, viewer: &Viewer, read: &Selection, row: &RowValues, object: &Json) -> bool {
        let Some(object) = object.as_object() else {
            return false;
        };
        let granted = viewer.grants[read.table]
            .as_ref()
            .map_or(&[][..], |grant| &grant.columns);
        let model = &self.tables[read.table].schema.model_name;
        object.len() == 1 + read.columns.len() + read.columns.len() / 3 + read.related.len()
            && object.iter().all(|(key, value)| {
                let key = original(key);
                if key == "__typename" {
                    return value == model;
                }
                if let Some(related) = read.related.iter().find(|related| related.key() == key) {
                    let rows = self.related(read.table, row, &related.field);
                    return self.permits_field(viewer, related, rows, value);
                }
                granted.iter().any(|column| column == key)
                    && row.get(key).is_some_and(|stored| {
                        renders_as(self.tables[read.table].column_type(key), stored, value)
                    })
            })
    }

    /// The rows `field` links `row` to, before any policy. A join table can
    /// link one row twice; it is then listed twice, as SQL's join does.
    fn related(&self, table: usize, row: &RowValues, field: &str) -> Vec<&RowValues> {
        let relationship: &RelationshipDef = self.tables[table]
            .schema
            .relationships
            .iter()
            .find(|relationship| relationship.field_name == field)
            .expect("a declared relationship");
        let target = &self.tables[self.table_of(&relationship.target_model)];
        let foreign_key = relationship.foreign_key.as_deref().expect("a foreign key");
        let id = row.get("id");
        match relationship.kind {
            // No row has a NULL id, so a NULL foreign key links to nothing.
            RelationshipKind::BelongsTo => row
                .get(foreign_key)
                .and_then(|id| target.find(id))
                .into_iter()
                .collect(),
            RelationshipKind::HasMany => target
                .rows
                .iter()
                .filter(|child| child.get(foreign_key) == id)
                .collect(),
            RelationshipKind::ManyToMany => {
                let through = relationship.through.as_deref();
                let target_key = relationship.target_foreign_key.as_deref();
                let join = self
                    .tables
                    .iter()
                    .find(|table| Some(table.schema.table_name.as_str()) == through)
                    .expect("a declared join table");
                join.rows
                    .iter()
                    .filter(|link| link.get(foreign_key) == id)
                    .filter_map(|link| target.find(link.get(target_key?)?))
                    .collect()
            }
        }
    }

    /// A policy's verdict in SQL's three-valued logic. `None` is unknown (a
    /// NULL took part), and an unknown row is not visible.
    ///
    /// A relationship in a policy reads the related table as it is: the
    /// policy is server code, so the related table's own policy does not
    /// narrow it (`docs/live-query-delivery.md` and the filter compiler).
    fn holds(
        &self,
        table: usize,
        row: &RowValues,
        policy: &FilterExpr,
        claims: &Claims,
    ) -> Option<bool> {
        let all = |policies: &[FilterExpr], decisive: bool| {
            let verdicts: Vec<_> = policies
                .iter()
                .map(|policy| self.holds(table, row, policy, claims))
                .collect();
            if verdicts.contains(&Some(decisive)) {
                Some(decisive)
            } else if verdicts.contains(&None) {
                None
            } else {
                Some(!decisive)
            }
        };
        let compared = |column: &str, operand: &Operand| {
            let kind = self.tables[table].column_type(column);
            compare(row.get(column)?, &operand_value(operand, kind, claims))
        };
        match policy {
            FilterExpr::And(policies) => all(policies, false),
            FilterExpr::Or(policies) => all(policies, true),
            FilterExpr::Not(policy) => self.holds(table, row, policy, claims).map(|held| !held),
            FilterExpr::Cmp { column, op, rhs } => {
                let ordering = compared(column, rhs)?;
                Some(match op {
                    CmpOp::Eq => ordering.is_eq(),
                    CmpOp::Neq => ordering.is_ne(),
                    CmpOp::Lt => ordering.is_lt(),
                    CmpOp::Lte => ordering.is_le(),
                    CmpOp::Gt => ordering.is_gt(),
                    CmpOp::Gte => ordering.is_ge(),
                    other => unreachable!("{other:?} is not generated in a policy"),
                })
            }
            FilterExpr::In {
                column,
                values,
                negated,
            } => {
                let verdicts: Vec<_> = values
                    .iter()
                    .map(|operand| compared(column, operand).map(Ordering::is_eq))
                    .collect();
                if verdicts.contains(&Some(true)) {
                    Some(!negated)
                } else if verdicts.contains(&None) {
                    None
                } else {
                    Some(*negated)
                }
            }
            FilterExpr::IsNull { column, is_null } => {
                Some((row.get(column) == Some(&RowValue::Null)) == *is_null)
            }
            FilterExpr::Rel { field, predicate } => {
                let relationship = self.tables[table]
                    .schema
                    .relationships
                    .iter()
                    .find(|relationship| relationship.field_name == *field)
                    .expect("a declared relationship");
                let target = self.table_of(&relationship.target_model);
                Some(
                    self.related(table, row, field)
                        .into_iter()
                        .any(|row| self.holds(target, row, predicate, claims) == Some(true)),
                )
            }
        }
    }
}

/// The value of `data`'s only key, when that key is `key` or its other name.
pub fn only_key<'a>(data: &'a Json, key: &str) -> Option<&'a Json> {
    data.as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.iter().next())
        .and_then(|(name, value)| (original(name) == key).then_some(value))
}

/// A literal, or a claim header parsed as the column it is compared with.
fn operand_value(operand: &Operand, kind: &ColumnType, claims: &Claims) -> RowValue {
    match operand {
        Operand::Lit(LitValue::String(text)) => RowValue::String(text.clone()),
        Operand::Lit(LitValue::I64(number)) => RowValue::I64(*number),
        Operand::Lit(LitValue::Bool(flag)) => RowValue::Bool(*flag),
        Operand::Lit(other) => unreachable!("{other:?} is not generated in a policy"),
        Operand::Claim(claim) => {
            let raw = &claims[claim.header.as_str()];
            match kind {
                ColumnType::Integer => RowValue::I64(raw.parse().expect("an integer claim")),
                _ => RowValue::String(raw.clone()),
            }
        }
    }
}

/// `None` when a NULL is on either side. Text compares by bytes, the order
/// both dialects give the framework's text columns.
fn compare(left: &RowValue, right: &RowValue) -> Option<Ordering> {
    match (left, right) {
        (RowValue::Null, _) | (_, RowValue::Null) => None,
        (RowValue::String(left), RowValue::String(right)) => Some(left.cmp(right)),
        (RowValue::I64(left), RowValue::I64(right)) => Some(left.cmp(right)),
        (RowValue::Bool(left), RowValue::Bool(right)) => Some(left.cmp(right)),
        (left, right) => unreachable!("{left:?} is never compared with {right:?} in a policy"),
    }
}

/// Whether `shown` is how the surface renders the stored value.
fn renders_as(kind: &ColumnType, stored: &RowValue, shown: &Json) -> bool {
    match (kind, stored) {
        (_, RowValue::Null) => shown.is_null(),
        // SQLite returns the text that was written, Postgres its own spelling
        // of the same instant (`2026-01-02 00:00:00+00`).
        (ColumnType::Timestamp, RowValue::String(text)) => shown
            .as_str()
            .is_some_and(|shown| shown.replace(' ', "T").get(..19) == text.get(..19)),
        (_, RowValue::F64(number)) => shown.as_f64() == Some(*number),
        (_, RowValue::Bytes(bytes)) => BLOBS
            .iter()
            .any(|(blob, base64)| bytes == blob && shown == base64),
        (_, stored) => *shown == stored.clone().into_json(),
    }
}
