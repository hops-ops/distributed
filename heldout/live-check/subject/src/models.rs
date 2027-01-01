//! Tables that are known only at run time, as read models. An application
//! derives `RelationalReadModel` on a struct per table; here each table is one
//! `Slot`, which answers the same questions from the description.

use distributed::graphql::{claim, col, rel};
use distributed::graphql::{
    read, CmpOp, FilterExpr, GraphqlEngineBuilder, LitValue, ModelPermissions, Operand,
    ReadPermission,
};
use distributed::read_model::{RelationalReadModel, RelationalReadModelIncludes};
use distributed::table::*;
use spec::{App, Cell, Commit, Grant, Policy, RelKind, Row, Ty, Write};
use std::sync::OnceLock;

static SCHEMAS: OnceLock<Vec<TableSchema>> = OnceLock::new();

/// Make the tables of `app` the read models of this process.
pub fn declare(app: &App) {
    let schemas = (0..app.tables.len()).map(|table| schema(app, table));
    SCHEMAS
        .set(schemas.collect())
        .expect("one application per process");
}

fn declared(table: usize) -> &'static TableSchema {
    &SCHEMAS.get().expect("declared")[table]
}

#[derive(Clone)]
pub struct Slot<const TABLE: usize>(RowValues);

impl<const TABLE: usize> Slot<TABLE> {
    pub fn of(row: &Row) -> Self {
        Self(values(row))
    }
}

/// `$body` with `$slot` as the read model of a table known by its place.
macro_rules! slot {
    ($table:expr, $slot:ident => $body:expr) => {
        $crate::models::slot!(@ $table, $slot, $body, 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39)
    };
    (@ $table:expr, $slot:ident, $body:expr, $($place:literal)*) => {
        match $table {
            $($place => {
                type $slot = Slot<$place>;
                $body
            })*
            _ => panic!("more tables than slots"),
        }
    };
}
pub(crate) use slot;

pub fn key_of(table: usize, row: &Row) -> Row {
    let columns = declared(table).primary_key.columns.iter();
    columns
        .map(|column| (column.clone(), row[column].clone()))
        .collect()
}

pub fn row_key(key: &Row) -> RowKey {
    RowKey::new(key.iter().map(|(column, cell)| (column, value(cell))))
}

pub fn row_patch(set: &Row) -> RowPatch {
    set.iter().fold(RowPatch::new(), |patch, (column, cell)| {
        patch.set(column, value(cell))
    })
}

impl<const TABLE: usize> RelationalReadModel for Slot<TABLE> {
    fn schema() -> &'static TableSchema {
        declared(TABLE)
    }
    fn primary_key(&self) -> Result<RowKey, TableStoreError> {
        let columns = Self::schema().primary_key.columns.iter();
        Ok(RowKey::new(columns.map(|column| {
            (
                column,
                self.0.get(column).cloned().unwrap_or(RowValue::Null),
            )
        })))
    }
    fn to_row(&self) -> Result<RowValues, TableStoreError> {
        Ok(self.0.clone())
    }
    fn from_row(row: RowValues) -> Result<Self, TableStoreError> {
        Ok(Self(row))
    }
}

impl<const TABLE: usize> RelationalReadModelIncludes for Slot<TABLE> {
    fn hydrate_include(&mut self, _: &str, _: Vec<RowValues>) -> Result<(), TableStoreError> {
        Ok(())
    }
    fn include_rows(&self, _: &str) -> Result<Vec<RowValues>, TableStoreError> {
        Ok(Vec::new())
    }
    fn include_target_schema(include: &str) -> Result<&'static TableSchema, TableStoreError> {
        let schemas = SCHEMAS.get().expect("declared");
        let rel = schemas[TABLE]
            .relationships
            .iter()
            .find(|rel| rel.field_name == include);
        rel.and_then(|rel| schemas.iter().find(|s| s.model_name == rel.target_model))
            .ok_or_else(|| TableStoreError::Metadata(format!("no relationship `{include}`")))
    }
}

pub fn catalog(app: &App) -> ReadModelCatalog {
    (0..app.tables.len()).fold(ReadModelCatalog::new(&app.name), |catalog, table| {
        catalog.table_schema(declared(table).clone())
    })
}

/// Expose the tables of `app` with its grants.
pub fn expose(mut engine: GraphqlEngineBuilder, app: &App) -> GraphqlEngineBuilder {
    for (place, table) in app.tables.iter().enumerate() {
        if !table.exposed {
            engine = engine.table_schema(declared(place).clone());
            continue;
        }
        let grants = app.grants.iter().filter(|grant| grant.table == place);
        macro_rules! slots {
            ($($slot:literal)*) => {
                match place {
                    $($slot => engine.model(grants.fold(
                        ModelPermissions::<Slot<$slot>>::new(),
                        |models, grant| models.grant(&grant.role, permission(grant)),
                    )),)*
                    _ => panic!("more tables than slots"),
                }
            };
        }
        engine = slots!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39);
    }
    engine
}

fn permission(grant: &Grant) -> ReadPermission {
    let mut permission = match &grant.columns {
        Some(columns) => read().columns(columns),
        None => read().all_columns(),
    };
    if let Some(rows) = &grant.rows {
        permission = permission.rows(policy(rows));
    }
    if let Some(limit) = grant.limit {
        permission = permission.limit(limit);
    }
    if grant.aggregations {
        permission = permission.aggregations();
    }
    permission
}

fn policy(expression: &Policy) -> FilterExpr {
    match expression {
        Policy::And(items) => FilterExpr::And(items.iter().map(policy).collect()),
        Policy::Or(items) => FilterExpr::Or(items.iter().map(policy).collect()),
        Policy::Not(item) => FilterExpr::Not(Box::new(policy(item))),
        Policy::Cmp(column, op, rhs) => FilterExpr::Cmp {
            column: column.clone(),
            op: match op {
                spec::Op::Eq => CmpOp::Eq,
                spec::Op::Neq => CmpOp::Neq,
                spec::Op::Gt => CmpOp::Gt,
                spec::Op::Gte => CmpOp::Gte,
                spec::Op::Lt => CmpOp::Lt,
                spec::Op::Lte => CmpOp::Lte,
                spec::Op::Like => CmpOp::Like,
                spec::Op::Ilike => CmpOp::Ilike,
            },
            rhs: operand(rhs),
        },
        Policy::In {
            column,
            values,
            negated,
        } => {
            let values: Vec<Operand> = values.iter().map(operand).collect();
            match negated {
                false => col(column).is_in(values),
                true => col(column).not_in(values),
            }
        }
        Policy::IsNull(column, is_null) => col(column).is_null(*is_null),
        Policy::Rel(field, predicate) => rel(field, policy(predicate)),
    }
}

fn operand(operand: &spec::Operand) -> Operand {
    match operand {
        spec::Operand::Claim(name) => claim(name).into(),
        spec::Operand::Lit(cell) => Operand::Lit(match cell.clone() {
            Cell::Null => LitValue::Null,
            Cell::Bool(value) => LitValue::Bool(value),
            Cell::Int(value) => LitValue::I64(value),
            Cell::Uint(value) => LitValue::I64(value as i64),
            Cell::Float(value) => LitValue::F64(value),
            Cell::Text(value) | Cell::Time(value) => LitValue::String(value),
            Cell::Json(value) => LitValue::Json(value),
            Cell::Bytes(_) => panic!("a row policy has no literal of bytes"),
        }),
    }
}

fn schema(app: &App, place: usize) -> TableSchema {
    let table = &app.tables[place];
    let columns = table.columns.iter().map(|column| {
        let kind = match column.ty {
            Ty::Text => ColumnType::Text,
            Ty::Bool => ColumnType::Boolean,
            Ty::Int => ColumnType::Integer,
            Ty::Uint => ColumnType::UnsignedInteger,
            Ty::Float => ColumnType::Float,
            Ty::Bytes => ColumnType::Bytes,
            Ty::Json => ColumnType::Json,
            Ty::Time => ColumnType::Timestamp,
        };
        let mut declared = TableColumn::new(&column.name, &column.name, kind);
        declared.nullable = column.nullable;
        declared.primary_key = table.key.contains(&column.name);
        declared
    });
    let relationships = table.rels.iter().map(|rel| {
        let keys = Some(rel.keys.join(","));
        let many = rel.kind == RelKind::ManyToMany;
        RelationshipDef {
            references: None,
            field_name: rel.field.clone(),
            kind: match rel.kind {
                RelKind::HasMany => RelationshipKind::HasMany,
                RelKind::BelongsTo => RelationshipKind::BelongsTo,
                RelKind::ManyToMany => RelationshipKind::ManyToMany,
            },
            target_model: app.tables[rel.target].model.clone(),
            foreign_key: keys,
            through: rel.through.map(|table| app.tables[table].name.clone()),
            target_foreign_key: many.then(|| rel.target_keys.join(",")),
        }
    });
    TableSchema {
        model_name: table.model.clone(),
        table_name: table.name.clone(),
        columns: columns.collect(),
        primary_key: PrimaryKey::new(&table.key),
        version_column: Some(DEFAULT_TABLE_VERSION_COLUMN.to_string()),
        indexes: table.indexes.iter().map(TableIndex::new).collect(),
        relationships: relationships.collect(),
        kind: TableKind::ReadModel,
    }
}

/// The write plan of one commit.
pub fn plan(commit: &Commit) -> TableWritePlan {
    TableWritePlan::new(commit.writes.iter().map(mutation).collect())
}

fn mutation(write: &Write) -> TableMutation {
    let row = |table: usize, row: &Row, mode| {
        let schema = declared(table);
        let key = schema.primary_key.columns.iter();
        TableMutation::UpsertRow(TableRowMutation {
            schema,
            key: RowKey::new(key.map(|column| (column, value(&row[column])))),
            values: values(row),
            expected_version: ExpectedVersion::Any,
            mode,
        })
    };
    match write {
        Write::Put { table, row: cells } => row(*table, cells, RowWriteMode::Upsert),
        Write::Insert { table, row: cells } => row(*table, cells, RowWriteMode::Insert),
        Write::Patch {
            table,
            key: at,
            set,
        } => TableMutation::PatchRow(PatchTableRowMutation {
            schema: declared(*table),
            key: row_key(at),
            patch: row_patch(set),
            expected_version: ExpectedVersion::Any,
            mode: PatchMode::UpdateExisting,
        }),
        Write::Delete { table, key: at } => TableMutation::DeleteRow(DeleteTableRowMutation {
            schema: declared(*table),
            key: row_key(at),
            expected_version: ExpectedVersion::Any,
        }),
    }
}

fn values(row: &Row) -> RowValues {
    let mut values = RowValues::new();
    for (column, cell) in row {
        values.insert(column, value(cell));
    }
    values
}

fn value(cell: &Cell) -> RowValue {
    match cell.clone() {
        Cell::Null => RowValue::Null,
        Cell::Bool(value) => RowValue::Bool(value),
        Cell::Int(value) => RowValue::I64(value),
        Cell::Uint(value) => RowValue::U64(value),
        Cell::Float(value) => RowValue::F64(value),
        Cell::Text(value) | Cell::Time(value) => RowValue::String(value),
        Cell::Bytes(value) => RowValue::Bytes(value),
        Cell::Json(value) => RowValue::Json(value),
    }
}
