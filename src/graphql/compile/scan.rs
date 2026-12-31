//! The one way the compiler reads a model.
//!
//! A [`ModelScan`] is a model as one privilege may read it. It is the only
//! source of a grant (columns, limit, aggregations) and, through
//! [`ModelScan::visible_rows`], the only source of a `FROM … WHERE`: the row
//! policy is part of the scan, so an access path cannot be written without it.

use async_graphql::Value;

use crate::graphql::live_engine::Link;
use crate::graphql::surface::{model_has_client_normalized_identity, SurfaceModel};
use crate::microsvc::Session;
use crate::table::{
    resolve_direct_join_keys, resolve_m2m_join_keys, RelationshipDef, RelationshipKind, TableSchema,
};

use super::super::engine::EngineInner;
use super::reads::Reads;
use super::CompileError;

/// Ties a scan to what encloses it: an optional `JOIN` (many-to-many through
/// table) and the predicate selecting the enclosing row's related rows, or one
/// primary key. Empty for a root scan.
#[derive(Default)]
pub(super) struct ScanLink {
    pub(super) join: String,
    pub(super) on: String,
    /// How a live read is told that a row meets `on`.
    pub(super) linked: Option<Link>,
}

/// One step along a relationship: the rows of `schema` that go with a row of
/// the step before, or of the relationship's source.
pub(super) struct Hop<'a> {
    pub(super) schema: &'a TableSchema,
    /// A column of the row before and the column of `schema` equal to it.
    columns: Vec<(String, String)>,
}

impl Hop<'_> {
    pub(super) fn from(&self) -> Vec<&String> {
        self.columns.iter().map(|(from, _)| from).collect()
    }

    pub(super) fn to(&self) -> Vec<&String> {
        self.columns.iter().map(|(_, to)| to).collect()
    }

    /// The predicate that ties a row at `alias` to the one at `before`.
    pub(super) fn on(&self, before: &str, alias: &str) -> String {
        self.columns
            .iter()
            .map(|(from, to)| format!("{alias}.\"{to}\" = {before}.\"{from}\""))
            .collect::<Vec<_>>()
            .join(" AND ")
    }
}

#[derive(Clone, Copy)]
pub(super) struct ModelScan<'a> {
    pub(super) inner: &'a EngineInner,
    pub(super) session: &'a Session,
    pub(super) role: &'a str,
    /// Complete catalog schema: a row policy may reference columns and
    /// relationships the privilege cannot select.
    pub(super) schema: &'a TableSchema,
    pub(super) grant: &'a SurfaceModel,
}

impl<'a> ModelScan<'a> {
    pub(super) fn open(
        inner: &'a EngineInner,
        session: &'a Session,
        role: &'a str,
        model_name: &str,
    ) -> Result<Self, CompileError> {
        let entry = inner
            .catalog
            .get(model_name)
            .ok_or_else(|| format!("unknown model `{model_name}`"))?;
        let grant = inner
            .role_surfaces
            .get(role)
            .and_then(|surface| surface.models.get(model_name))
            .ok_or_else(|| format!("role `{role}` has no permission on `{model_name}`"))?;
        Ok(Self {
            inner,
            session,
            role,
            schema: &entry.schema,
            grant,
        })
    }

    /// The relationship's target as this privilege may read it, or `None`
    /// when the privilege has no grant on it.
    pub(super) fn target(&self, rel: &RelationshipDef) -> Option<ModelScan<'a>> {
        Self::open(self.inner, self.session, self.role, &rel.target_model).ok()
    }

    /// The target scan and its link to the row of this scan at `alias`, which
    /// `reads` knows as `scan`.
    ///
    /// The per-privilege schema never offers a relationship to an ungranted
    /// model, so reaching one here is a schema/compiler disagreement.
    pub(super) fn related(
        &self,
        rel: &RelationshipDef,
        scan: usize,
        alias: &str,
        target_alias: &str,
        join_alias: &str,
        reads: &mut Reads<'a>,
    ) -> Result<(ModelScan<'a>, ScanLink), CompileError> {
        let target = self.target(rel).ok_or_else(|| {
            CompileError::internal(format!(
                "relationship `{}` reached ungranted model `{}`",
                rel.field_name, rel.target_model
            ))
        })?;
        let hops = hops(self.inner, self.schema, rel)?;
        let link = relationship_link(&hops, alias, target_alias, join_alias, &mut reads.tables);
        let linked = reads.descend(scan, &hops)?;
        Ok((target, ScanLink { linked, ..link }))
    }

    pub(super) fn allows_column(&self, column: &str) -> bool {
        self.grant.allows_column(column)
    }

    pub(super) fn aggregations(&self) -> bool {
        self.grant.aggregations
    }

    /// Whether rows of this scan carry an identity the client can address.
    pub(super) fn has_client_normalized_identity(&self) -> bool {
        model_has_client_normalized_identity(self.grant)
    }

    /// Page size: the client's request, capped by the grant and the engine.
    pub(super) fn limit(&self, client: Option<&Value>) -> u64 {
        resolve_limit(
            client,
            self.grant.role_limit,
            self.inner.default_limit,
            self.inner.max_limit,
        )
    }

    pub(super) fn order_by(
        &self,
        order_arg: Option<&Value>,
        alias: &str,
    ) -> Result<String, CompileError> {
        compile_order_by(
            self.schema,
            order_arg,
            alias,
            |column| self.allows_column(column),
            self.inner.strict_where,
        )
    }
}

/// The steps from a `source` row to its `rel` rows: through the join table, if
/// there is one.
pub(super) fn hops<'a>(
    inner: &'a EngineInner,
    source: &TableSchema,
    rel: &RelationshipDef,
) -> Result<Vec<Hop<'a>>, CompileError> {
    let internal = |error: crate::table::TableStoreError| CompileError::internal(error.to_string());
    let schema = |model: &str| inner.catalog.get(model).map(|entry| &*entry.schema);
    let target = schema(&rel.target_model)
        .ok_or_else(|| format!("rel target `{}` not in catalog", rel.target_model))?;
    let hops = if matches!(rel.kind, RelationshipKind::ManyToMany) {
        let through = rel
            .through
            .as_deref()
            .ok_or_else(|| CompileError::internal("m2m missing through"))?;
        let through = inner
            .by_table
            .get(through)
            .and_then(|model| schema(model))
            .ok_or_else(|| {
                CompileError::internal(format!("through table `{through}` not in catalog"))
            })?;
        let keys = resolve_m2m_join_keys(source, rel, through, target).map_err(internal)?;
        let to_through = keys.parent.into_iter();
        let to_target = keys.target.into_iter();
        vec![
            Hop {
                schema: through,
                columns: to_through
                    .map(|pair| (pair.end_column, pair.through_column))
                    .collect(),
            },
            Hop {
                schema: target,
                columns: to_target
                    .map(|pair| (pair.through_column, pair.end_column))
                    .collect(),
            },
        ]
    } else {
        let pairs = resolve_direct_join_keys(source, rel, target).map_err(internal)?;
        let columns = pairs.into_iter().map(|pair| match rel.kind {
            RelationshipKind::HasMany => (pair.primary_key_column, pair.foreign_key_column),
            _ => (pair.foreign_key_column, pair.primary_key_column),
        });
        vec![Hop {
            schema: target,
            columns: columns.collect(),
        }]
    };
    // A step without a key would lead to every row.
    if hops.iter().any(|hop| hop.columns.is_empty()) {
        let field = &rel.field_name;
        return Err(CompileError::internal(format!(
            "relationship `{field}` has no key column"
        )));
    }
    Ok(hops)
}

/// The rows a relationship leads to from the row at `source_alias`, scanned
/// at `target_alias`. Records every table the link reads.
pub(super) fn relationship_link(
    hops: &[Hop<'_>],
    source_alias: &str,
    target_alias: &str,
    join_alias: &str,
    tables: &mut Vec<String>,
) -> ScanLink {
    tables.extend(hops.iter().rev().map(|hop| hop.schema.table_name.clone()));
    match hops {
        [through, target] => ScanLink {
            join: format!(
                " JOIN \"{}\" {join_alias} ON {}",
                through.schema.table_name,
                target.on(join_alias, target_alias)
            ),
            on: through.on(source_alias, join_alias),
            linked: None,
        },
        direct => ScanLink {
            on: direct
                .iter()
                .map(|hop| hop.on(source_alias, target_alias))
                .collect(),
            ..ScanLink::default()
        },
    }
}

pub(super) fn resolve_limit(
    client: Option<&Value>,
    role_limit: Option<u64>,
    default_limit: u64,
    max_limit: u64,
) -> u64 {
    let client = client.and_then(value_as_u64).unwrap_or(default_limit);
    let with_role = role_limit.map(|r| client.min(r)).unwrap_or(client);
    with_role.min(max_limit)
}

pub(super) fn value_as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_i64().and_then(|i| u64::try_from(i).ok())),
        _ => None,
    }
}

/// What a scan sorts by in front of the primary key: the columns of
/// `order_arg` that the role may read, each with its direction. `strict`
/// refuses the others.
pub(super) fn order_columns<'v>(
    schema: &TableSchema,
    order_arg: Option<&'v Value>,
    allows_column: impl Fn(&str) -> bool,
    strict: bool,
) -> Result<Vec<(&'v str, &'v str)>, CompileError> {
    let mut columns = Vec::new();
    if let Some(Value::List(items)) = order_arg {
        for item in items {
            if let Value::Object(map) = item {
                if map.len() > 1 {
                    return Err(CompileError::InvalidFilter(
                        "ambiguous order_by entry: use one field per list entry to declare priority"
                            .into(),
                    ));
                }
                for (col, dir) in map {
                    if !schema.columns.iter().any(|c| c.column_name == *col) {
                        if strict {
                            return Err(CompileError::InvalidFilter(format!(
                                "unknown order_by column `{col}`"
                            )));
                        }
                        continue;
                    }
                    if !allows_column(col) {
                        if strict {
                            return Err(CompileError::InvalidFilter(format!(
                                "ungranted order_by column `{col}`"
                            )));
                        }
                        continue;
                    }
                    let direction = match dir {
                        Value::Enum(e) => e.as_str(),
                        Value::String(s) => s.as_str(),
                        _ => "asc",
                    };
                    columns.push((col.as_str(), direction));
                }
            }
        }
    }
    Ok(columns)
}

pub(super) fn compile_order_by(
    schema: &TableSchema,
    order_arg: Option<&Value>,
    alias: &str,
    allows_column: impl Fn(&str) -> bool,
    strict: bool,
) -> Result<String, CompileError> {
    let mut parts = Vec::new();
    for (col, direction) in order_columns(schema, order_arg, allows_column, strict)? {
        let sql_dir = match direction {
            "desc" | "desc_nulls_first" | "desc_nulls_last" => "DESC",
            _ => "ASC",
        };
        let nulls = match direction {
            "asc_nulls_first" | "desc_nulls_first" => " NULLS FIRST",
            "asc_nulls_last" | "desc_nulls_last" => " NULLS LAST",
            _ => "",
        };
        parts.push(format!("{alias}.\"{col}\" {sql_dir}{nulls}"));
    }
    // Always append PK asc tiebreaker.
    for pk in &schema.primary_key.columns {
        parts.push(format!("{alias}.\"{pk}\" ASC"));
    }
    if parts.is_empty() {
        Ok(String::new())
    } else {
        Ok(format!("ORDER BY {}", parts.join(", ")))
    }
}

#[cfg(test)]
mod hop_tests {
    use super::*;
    use crate::table::{PrimaryKey, TableKind};

    fn hop<'a>(schema: &'a TableSchema, columns: &[(&str, &str)]) -> Hop<'a> {
        let pair = |(from, to): &(&str, &str)| (from.to_string(), to.to_string());
        Hop {
            schema,
            columns: columns.iter().map(pair).collect(),
        }
    }

    fn table(name: &str) -> TableSchema {
        TableSchema {
            model_name: name.into(),
            table_name: name.into(),
            columns: Vec::new(),
            primary_key: PrimaryKey::new(["id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    #[test]
    fn a_direct_link_equates_every_key_pair() {
        let files = table("files");
        let hops = [hop(
            &files,
            &[("workspace", "workspace_id"), ("path", "path")],
        )];
        let mut tables = Vec::new();
        let link = relationship_link(&hops, "t0", "t1", "j1", &mut tables);
        assert_eq!(link.join, "");
        assert_eq!(
            link.on,
            r#"t1."workspace_id" = t0."workspace" AND t1."path" = t0."path""#
        );
        assert_eq!(tables, ["files"]);
    }

    #[test]
    fn a_many_to_many_link_joins_through_its_table() {
        let (tagged, tags) = (table("tagged"), table("tags"));
        let hops = [
            hop(&tagged, &[("id", "post_id")]),
            hop(&tags, &[("tag_id", "id")]),
        ];
        let mut tables = Vec::new();
        let link = relationship_link(&hops, "t0", "t1", "j1", &mut tables);
        assert_eq!(link.join, r#" JOIN "tagged" j1 ON t1."id" = j1."tag_id""#);
        assert_eq!(link.on, r#"j1."post_id" = t0."id""#);
        assert_eq!(tables, ["tags", "tagged"]);
    }
}

#[cfg(test)]
mod strict_order_by_tests {
    use super::*;
    use crate::table::{ColumnType, PrimaryKey, TableColumn, TableKind, TableSchema};
    use async_graphql::indexmap::IndexMap;
    use async_graphql::Value as GqlValue;

    fn item_schema() -> TableSchema {
        TableSchema {
            model_name: "Item".into(),
            table_name: "items".into(),
            columns: vec![
                TableColumn {
                    primary_key: true,
                    ..TableColumn::new("id", "id", ColumnType::Text)
                },
                TableColumn::new("name", "name", ColumnType::Text),
                TableColumn::new("secret", "secret", ColumnType::Text),
            ],
            primary_key: PrimaryKey::new(["id"]),
            version_column: None,
            indexes: Vec::new(),
            relationships: Vec::new(),
            kind: TableKind::ReadModel,
        }
    }

    fn order_list(entries: Vec<(&str, &str)>) -> GqlValue {
        let mut items = Vec::new();
        for (col, dir) in entries {
            let mut map = IndexMap::new();
            map.insert(
                async_graphql::Name::new(col),
                GqlValue::Enum(async_graphql::Name::new(dir)),
            );
            items.push(GqlValue::Object(map));
        }
        GqlValue::List(items)
    }

    #[test]
    fn strict_rejects_unknown_order_column() {
        let schema = item_schema();
        let perm = |_: &str| true;
        let arg = order_list(vec![("nope", "asc")]);
        let err = compile_order_by(&schema, Some(&arg), "t0", perm, true).unwrap_err();
        assert!(err.to_string().contains("unknown order_by"), "{err}");
    }

    #[test]
    fn strict_rejects_ungranted_order_column() {
        let schema = item_schema();
        let perm = |column: &str| matches!(column, "id" | "name");
        let arg = order_list(vec![("secret", "asc")]);
        let err = compile_order_by(&schema, Some(&arg), "t0", perm, true).unwrap_err();
        assert!(err.to_string().contains("ungranted order_by"), "{err}");
    }

    #[test]
    fn soft_skip_ignores_unknown_and_ungranted_order() {
        let schema = item_schema();
        let perm = |column: &str| matches!(column, "id" | "name");
        let arg = order_list(vec![("secret", "asc"), ("nope", "desc"), ("name", "desc")]);
        let sql = compile_order_by(&schema, Some(&arg), "t0", perm, false).unwrap();
        assert!(sql.contains(r#"t0."name" DESC"#), "{sql}");
        assert!(!sql.contains("secret"), "{sql}");
        assert!(!sql.contains("nope"), "{sql}");
        assert!(sql.contains(r#"t0."id" ASC"#), "pk tiebreak: {sql}");
    }

    /// The statement does not sort by `secret`, so neither may the rules that
    /// keep its list.
    #[test]
    fn the_list_rules_take_the_compiled_order() {
        use crate::graphql::live_list::LiveList;
        use crate::table::{RowValue, TableSqlDialect};
        let schema = item_schema();
        let perm = |column: &str| matches!(column, "id" | "name");
        let arg = order_list(vec![("secret", "asc"), ("name", "desc")]);
        let order_by = order_columns(&schema, Some(&arg), perm, false).unwrap();
        assert_eq!(order_by, [("name", "desc")]);

        let every_row = crate::graphql::live_engine::all_rows();
        let sqlite = TableSqlDialect::Sqlite;
        let list = LiveList::new(&schema, sqlite, &every_row, &order_by, 10, 0).unwrap();
        let row = ["id", "name", "secret"].map(|column| RowValue::String(column.into()));
        let place = list.place(|column| {
            row.iter()
                .find(|value| **value == RowValue::String(column.into()))
        });
        assert_eq!(place, Some(vec![row[1].clone(), row[0].clone()]));
    }

    #[test]
    fn strict_accepts_granted_order_with_pk_tiebreak() {
        let schema = item_schema();
        let perm = |_: &str| true;
        let arg = order_list(vec![("name", "desc")]);
        let sql = compile_order_by(&schema, Some(&arg), "t0", perm, true).unwrap();
        assert!(sql.contains(r#"t0."name" DESC"#), "{sql}");
        assert!(sql.contains(r#"t0."id" ASC"#), "{sql}");
    }

    #[test]
    fn multi_field_order_object_is_rejected_even_in_soft_mode() {
        let schema = item_schema();
        let perm = |_: &str| true;
        let mut entry = IndexMap::new();
        entry.insert(
            async_graphql::Name::new("name"),
            GqlValue::Enum(async_graphql::Name::new("desc")),
        );
        entry.insert(
            async_graphql::Name::new("id"),
            GqlValue::Enum(async_graphql::Name::new("asc")),
        );
        let arg = GqlValue::List(vec![GqlValue::Object(entry)]);

        let error = compile_order_by(&schema, Some(&arg), "t0", perm, false).unwrap_err();
        assert!(
            matches!(&error, CompileError::InvalidFilter(detail)
                if detail.contains("ambiguous order_by") && detail.contains("one field per list entry")),
            "{error}"
        );
    }

    #[test]
    fn separate_order_entries_preserve_declared_priority() {
        let schema = item_schema();
        let perm = |_: &str| true;
        let arg = order_list(vec![("name", "desc"), ("secret", "asc")]);

        let sql = compile_order_by(&schema, Some(&arg), "t0", perm, true).unwrap();
        assert!(sql.contains(r#"t0."name" DESC"#), "{sql}");
        assert!(sql.contains(r#"t0."secret" ASC"#), "{sql}");
        let name_position = sql.find(r#"t0."name" DESC"#).expect("name ordering");
        let secret_position = sql.find(r#"t0."secret" ASC"#).expect("secret ordering");
        assert!(name_position < secret_position, "{sql}");
    }
}
