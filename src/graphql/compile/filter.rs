use async_graphql::Value;

use crate::graphql::filter::{CmpOp, FilterExpr, Operand};
use crate::graphql::live_engine::{all_rows, Condition};
use crate::microsvc::Session;
use crate::table::{ColumnType, TableColumn, TableSchema};

use super::super::engine::EngineInner;
use super::binds::{operand_to_bind, value_to_literal, BindValue};
use super::dialect::{placeholder, text_pattern, SqlDialect};
use super::reads::Reads;
use super::scan::{hops, relationship_link, ModelScan, ScanLink};
use super::CompileError;

impl<'a> ModelScan<'a> {
    /// Start a scan of the rows that `link` ties to the one above and
    /// `client_where` asks for, which the result shows at `path`: one of them,
    /// or `many`. Returns how `reads` knows it, and the
    /// [condition](Self::visible_rows) of its rows.
    ///
    /// Call it before the rows are projected: they show what `reads` needs of
    /// them.
    pub(super) fn show(
        &self,
        path: &str,
        many: bool,
        link: &ScanLink,
        client_where: Option<&Value>,
        reads: &mut Reads<'a>,
        depth: usize,
    ) -> Result<(usize, Condition), CompileError> {
        let scan = reads.open(self.schema, path, many);
        let condition = self.condition(client_where, depth)?;
        reads.route(scan, condition.clone(), link.linked.clone())?;
        if link.linked.is_none() && !link.on.is_empty() {
            reads.cut_off(scan);
        }
        Ok((scan, condition))
    }

    /// `FROM "table" alias [JOIN …] WHERE [link AND] (row policy AND where)`:
    /// the rows of a scan, which meet `condition`.
    ///
    /// Every `SELECT` over a model is built from this, so the row policy is
    /// applied on every access path. Binds are pushed here: call it where the
    /// clause appears in the statement text.
    pub(super) fn visible_rows(
        &self,
        alias: &str,
        link: &ScanLink,
        condition: Condition,
        binds: &mut Vec<BindValue>,
        reads: &mut Reads<'a>,
        depth: usize,
    ) -> Result<String, CompileError> {
        let visible = compile_filter_expr(
            self.inner,
            self.session,
            self.schema,
            &condition.into(),
            alias,
            binds,
            &mut reads.tables,
            depth,
        )?;
        let on = if link.on.is_empty() {
            String::new()
        } else {
            format!("{} AND ", link.on)
        };
        Ok(format!(
            "FROM \"{}\" {alias}{} WHERE {on}({visible})",
            self.schema.table_name, link.join
        ))
    }

    /// The rows the privilege may read that the client asks for: those that
    /// meet the row policy and `client_where`.
    pub(super) fn condition(
        &self,
        client_where: Option<&Value>,
        depth: usize,
    ) -> Result<Condition, CompileError> {
        if depth > self.inner.max_depth {
            return Err(CompileError::TooDeep);
        }
        let client = match client_where {
            Some(client_where) => client_filter(self, client_where, depth)?,
            None => None,
        };
        let policy = self.grant.row_policy.filter().cloned();
        Ok(Condition {
            policy: policy.unwrap_or_else(all_rows),
            client: client.unwrap_or_else(all_rows),
        })
    }
}

pub(super) fn compile_filter_expr(
    inner: &EngineInner,
    session: &Session,
    schema: &TableSchema,
    expr: &FilterExpr,
    alias: &str,
    binds: &mut Vec<BindValue>,
    tables: &mut Vec<String>,
    depth: usize,
) -> Result<String, CompileError> {
    match expr {
        FilterExpr::And(xs) => {
            if xs.is_empty() {
                return Ok("TRUE".into());
            }
            let parts: Result<Vec<_>, _> = xs
                .iter()
                .map(|x| {
                    compile_filter_expr(inner, session, schema, x, alias, binds, tables, depth + 1)
                })
                .collect();
            Ok(format!("({})", parts?.join(" AND ")))
        }
        FilterExpr::Or(xs) => {
            if xs.is_empty() {
                return Ok("FALSE".into());
            }
            let parts: Result<Vec<_>, _> = xs
                .iter()
                .map(|x| {
                    compile_filter_expr(inner, session, schema, x, alias, binds, tables, depth + 1)
                })
                .collect();
            Ok(format!("({})", parts?.join(" OR ")))
        }
        FilterExpr::Not(x) => Ok(format!(
            "NOT ({})",
            compile_filter_expr(inner, session, schema, x, alias, binds, tables, depth + 1)?
        )),
        FilterExpr::Cmp { column, op, rhs } => {
            let col = schema
                .columns
                .iter()
                .find(|c| c.column_name == *column)
                .ok_or_else(|| format!("unknown column `{column}`"))?;
            let bind = operand_to_bind(rhs, session, &col.column_type)?;
            let col_ref = format!("{alias}.\"{column}\"");
            if matches!(op, CmpOp::Like | CmpOp::Ilike) {
                let BindValue::Text(pattern) = bind else {
                    return Err(CompileError::BadRequest(
                        "a pattern comparison requires a string".into(),
                    ));
                };
                return compile_text_pattern(
                    inner.dialect,
                    &col_ref,
                    &pattern,
                    '\\',
                    *op == CmpOp::Like,
                    binds,
                );
            }
            let sql_op = match op {
                CmpOp::Eq => "=",
                CmpOp::Neq => "<>",
                CmpOp::Gt => ">",
                CmpOp::Gte => ">=",
                CmpOp::Lt => "<",
                CmpOp::Lte => "<=",
                CmpOp::Like | CmpOp::Ilike => unreachable!("compiled above"),
                CmpOp::Contains => {
                    require_postgres_json_op(inner.dialect, "_contains")?;
                    "@>"
                }
                CmpOp::ContainedIn => {
                    require_postgres_json_op(inner.dialect, "_contained_in")?;
                    "<@"
                }
                CmpOp::HasKey => {
                    require_postgres_json_op(inner.dialect, "_has_key")?;
                    "?"
                }
            };
            let compared = match op {
                CmpOp::HasKey => &ColumnType::Text,
                _ => &col.column_type,
            };
            let rhs = comparand(inner.dialect, compared, bind, binds);
            Ok(format!("{col_ref} {sql_op} {rhs}"))
        }
        FilterExpr::In {
            column,
            values,
            negated,
        } => {
            if values.is_empty() {
                return Ok(if *negated {
                    "TRUE".into()
                } else {
                    "FALSE".into()
                });
            }
            if values.len() > inner.max_in_list {
                return Err(CompileError::ListTooLong(format!(
                    "{} list length {} exceeds max_in_list {}",
                    if *negated { "_nin" } else { "_in" },
                    values.len(),
                    inner.max_in_list
                )));
            }
            let col = schema
                .columns
                .iter()
                .find(|c| c.column_name == *column)
                .ok_or_else(|| format!("unknown column `{column}`"))?;
            let col_ref = format!("{alias}.\"{column}\"");
            let mut phs = Vec::new();
            for v in values {
                let bind = operand_to_bind(v, session, &col.column_type)?;
                phs.push(comparand(inner.dialect, &col.column_type, bind, binds));
            }
            let op = if *negated { "NOT IN" } else { "IN" };
            Ok(format!("{col_ref} {op} ({})", phs.join(", ")))
        }
        FilterExpr::IsNull { column, is_null } => {
            let col_ref = format!("{alias}.\"{column}\"");
            Ok(if *is_null {
                format!("{col_ref} IS NULL")
            } else {
                format!("{col_ref} IS NOT NULL")
            })
        }
        FilterExpr::Rel { field, predicate } => {
            let rel = schema
                .relationships
                .iter()
                .find(|r| r.field_name == *field)
                .ok_or_else(|| format!("unknown relationship `{field}`"))?;
            // A row policy is authored, trusted server logic: it reads the
            // related model directly, not as the requesting privilege does.
            // A client's predicate brings the related model's own policy.
            let target = inner
                .catalog
                .get(&rel.target_model)
                .ok_or_else(|| format!("rel target `{}` not in catalog", rel.target_model))?;
            let child_alias = format!("r{depth}");
            let inner_pred = compile_filter_expr(
                inner,
                session,
                &target.schema,
                predicate,
                &child_alias,
                binds,
                tables,
                depth + 1,
            )?;
            let hops = hops(inner, schema, rel)?;
            let link = relationship_link(&hops, alias, &child_alias, &format!("j{depth}"), tables);
            Ok(format!(
                "EXISTS (SELECT 1 FROM \"{}\" {child_alias}{} WHERE {} AND ({inner_pred}))",
                target.schema.table_name, link.join, link.on
            ))
        }
    }
}

/// What a client `where` asks for, or `None` when it asks for nothing (an
/// empty object, or only soft-skipped keys).
fn client_filter(
    scan: &ModelScan<'_>,
    value: &Value,
    depth: usize,
) -> Result<Option<FilterExpr>, CompileError> {
    let (inner, schema) = (scan.inner, scan.schema);
    if depth > inner.max_depth {
        return Err(CompileError::TooDeep);
    }
    let Value::Object(map) = value else {
        return Ok(None);
    };
    let bool_list = |key: &str, items: &[Value]| -> Result<Vec<Option<FilterExpr>>, CompileError> {
        if items.len() > inner.max_bool_width {
            return Err(CompileError::ListTooLong(format!(
                "{key} list length {} exceeds max_bool_width {}",
                items.len(),
                inner.max_bool_width
            )));
        }
        items
            .iter()
            .map(|item| client_filter(scan, item, depth + 1))
            .collect()
    };
    let mut filters = Vec::new();
    for (key, value) in map {
        match (key.as_str(), value) {
            ("_and", Value::List(items)) => {
                filters.extend(bool_list("_and", items)?.into_iter().flatten());
            }
            ("_or", Value::List(items)) => {
                // An empty disjunct matches every row, so the whole `_or` does.
                let any: Vec<_> = bool_list("_or", items)?
                    .into_iter()
                    .map(|item| item.unwrap_or_else(all_rows))
                    .collect();
                filters.extend((!any.is_empty()).then_some(FilterExpr::Or(any)));
            }
            ("_and" | "_or", _) => {}
            ("_not", value) => {
                // An empty `_not` matches no row.
                let not = client_filter(scan, value, depth + 1)?.unwrap_or_else(all_rows);
                filters.push(FilterExpr::Not(Box::new(not)));
            }
            (name, value) => {
                if let Some(column) = schema.columns.iter().find(|c| c.column_name == name) {
                    if !scan.allows_column(name) {
                        if inner.strict_where {
                            return Err(CompileError::InvalidFilter(format!(
                                "ungranted where column `{name}`"
                            )));
                        }
                        continue;
                    }
                    if let Value::Object(ops) = value {
                        for (op, rhs) in ops {
                            filters.extend(client_comparison(column, op, rhs)?);
                        }
                    }
                } else if let Some(rel) = schema.relationships.iter().find(|r| r.field_name == name)
                {
                    // The target as this privilege reads it, so its row policy
                    // cannot be bypassed by a source-model predicate.
                    let Some(target) = scan.target(rel) else {
                        if inner.strict_where {
                            return Err(CompileError::InvalidFilter(format!(
                                "ungranted where relationship `{name}`"
                            )));
                        }
                        continue;
                    };
                    filters.push(FilterExpr::Rel {
                        field: name.to_string(),
                        predicate: Box::new(target.condition(Some(value), depth + 1)?.into()),
                    });
                } else if inner.strict_where {
                    return Err(CompileError::InvalidFilter(format!(
                        "unknown where field `{name}`"
                    )));
                }
                // soft-skip: ignore unknown keys when strict_where is false
            }
        }
    }
    Ok((!filters.is_empty()).then_some(FilterExpr::And(filters)))
}

/// One comparison of a client `where`, or `None` when its operand is `null`.
///
/// A `null` operand adds no predicate, as a `null` field or `_and` already
/// does. GraphQL resolves an omitted nullable variable to `null`, and the
/// client replica drops the field it fills, so an optional variable (a window
/// cursor, a search box) means "no constraint" on both sides. Use `_is_null`
/// to match SQL NULL.
fn client_comparison(
    column: &TableColumn,
    op: &str,
    rhs: &Value,
) -> Result<Option<FilterExpr>, CompileError> {
    let name = || column.column_name.clone();
    let compared = match op {
        "_has_key" => &ColumnType::Text,
        _ => &column.column_type,
    };
    let literal = |value: &Value| -> Result<Operand, CompileError> {
        Ok(Operand::Lit(value_to_literal(value, compared)?))
    };
    let text = || match rhs {
        Value::String(text) => Ok(text),
        _ => Err(CompileError::BadRequest(format!("{op} requires a string"))),
    };
    let compare = |op, rhs| FilterExpr::Cmp {
        column: name(),
        op,
        rhs,
    };
    let op = match op {
        _ if matches!(rhs, Value::Null) => return Ok(None),
        "_eq" => CmpOp::Eq,
        "_neq" => CmpOp::Neq,
        "_gt" => CmpOp::Gt,
        "_gte" => CmpOp::Gte,
        "_lt" => CmpOp::Lt,
        "_lte" => CmpOp::Lte,
        "_contains" => CmpOp::Contains,
        "_contained_in" => CmpOp::ContainedIn,
        "_has_key" => CmpOp::HasKey,
        "_like" => return Ok(Some(compare(CmpOp::Like, Operand::from(text()?.as_str())))),
        "_ilike" => return Ok(Some(compare(CmpOp::Ilike, Operand::from(text()?.as_str())))),
        "_icontains" => {
            // User text never becomes SQL or a wildcard.
            let mut pattern = String::from("%");
            for ch in text()?.chars() {
                if matches!(ch, '\\' | '%' | '_') {
                    pattern.push('\\');
                }
                pattern.push(ch);
            }
            pattern.push('%');
            return Ok(Some(compare(CmpOp::Ilike, Operand::from(pattern))));
        }
        "_is_null" => {
            return Ok(Some(FilterExpr::IsNull {
                column: name(),
                is_null: matches!(rhs, Value::Boolean(true)),
            }))
        }
        "_in" | "_nin" => {
            let Value::List(items) = rhs else {
                return Err(CompileError::BadRequest(format!("{op} requires a list")));
            };
            return Ok(Some(FilterExpr::In {
                column: name(),
                values: items.iter().map(literal).collect::<Result<_, _>>()?,
                negated: op == "_nin",
            }));
        }
        other => {
            return Err(CompileError::InvalidFilter(format!(
                "unknown comparison op `{other}`"
            )))
        }
    };
    Ok(Some(compare(op, literal(rhs)?)))
}

/// Postgres jsonb operators are not emitted on SQLite (would confuse the driver
/// and risk opaque execute errors).
fn require_postgres_json_op(dialect: SqlDialect, op: &str) -> Result<(), CompileError> {
    match dialect {
        SqlDialect::Postgres => Ok(()),
        SqlDialect::Sqlite => Err(CompileError::InvalidFilter(format!(
            "comparison op `{op}` is not supported on sqlite"
        ))),
    }
}

/// Push the pattern bind and return the predicate; see [`text_pattern`].
fn compile_text_pattern(
    dialect: SqlDialect,
    col_ref: &str,
    pattern: &str,
    escape: char,
    case_sensitive: bool,
    binds: &mut Vec<BindValue>,
) -> Result<String, CompileError> {
    let ph = placeholder(dialect, binds.len() + 1);
    let (sql, bind) = text_pattern(dialect, col_ref, &ph, pattern, escape, case_sensitive)?;
    binds.push(BindValue::Text(bind));
    Ok(sql)
}

/// A value compared with one of `column_type`, alone or in a list: a
/// placeholder for `bind`, or `NULL`.
///
/// A NULL is written into the statement rather than bound. A bound NULL has
/// to be given some type, and Postgres then rejects it against a column of
/// any other type instead of answering unknown as SQLite does. A timestamp
/// and JSON are bound as text, which Postgres compares only after a cast.
pub(super) fn comparand(
    dialect: SqlDialect,
    column_type: &ColumnType,
    bind: BindValue,
    binds: &mut Vec<BindValue>,
) -> String {
    if matches!(bind, BindValue::Null) {
        return "NULL".into();
    }
    binds.push(bind);
    let ph = placeholder(dialect, binds.len());
    match (dialect, column_type) {
        (SqlDialect::Postgres, ColumnType::Timestamp) => format!("{ph}::timestamptz"),
        (SqlDialect::Postgres, ColumnType::Json) => format!("{ph}::jsonb"),
        _ => ph,
    }
}
