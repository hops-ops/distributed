//! A page as GraphQL text: a query, or the same as a live subscription.

use crate::world::{Dir, Field, Filter, Page, Test};
use serde_json::{json, Map, Value};
use spec::{App, Cell, Op};

pub struct Document {
    pub query: String,
    pub subscription: String,
    pub variables: Value,
}

pub fn document(app: &App, page: &Page) -> Document {
    let mut writer = Writer {
        app,
        variables: Map::new(),
        types: Vec::new(),
    };
    let root = writer.page(&app.tables[page.table].name, page);
    let types = if writer.types.is_empty() {
        String::new()
    } else {
        format!("({})", writer.types.join(", "))
    };
    Document {
        query: format!("query Q{types} {{ {root} }}"),
        subscription: format!("subscription Q{types} {{ {root} }}"),
        variables: Value::Object(writer.variables),
    }
}

struct Writer<'a> {
    app: &'a App,
    variables: Map<String, Value>,
    types: Vec<String>,
}

impl Writer<'_> {
    fn page(&mut self, field: &str, page: &Page) -> String {
        let mut arguments = Vec::new();
        if let Some(filter) = &page.filter {
            arguments.push(self.filter(page.table, filter));
        }
        if !page.order.is_empty() {
            let order = page.order.iter().map(|(column, dir)| {
                let Dir {
                    descending,
                    nulls_first,
                } = dir;
                let dir = if *descending { "desc" } else { "asc" };
                let nulls = match nulls_first {
                    None => "",
                    Some(true) => "_nulls_first",
                    Some(false) => "_nulls_last",
                };
                format!("{{{column}: {dir}{nulls}}}")
            });
            arguments.push(format!(
                "order_by: [{}]",
                order.collect::<Vec<_>>().join(", ")
            ));
        }
        arguments.extend(page.limit.map(|limit| format!("limit: {limit}")));
        arguments.extend(page.offset.map(|offset| format!("offset: {offset}")));
        let arguments = if arguments.is_empty() {
            String::new()
        } else {
            format!("({})", arguments.join(", "))
        };
        format!(
            "{field}{arguments} {}",
            self.fields(page.table, &page.fields)
        )
    }

    fn filter(&mut self, table: usize, filter: &Filter) -> String {
        let name = format!("w{}", self.types.len());
        let table = &self.app.tables[table].name;
        self.types.push(format!("${name}: {table}_bool_exp"));
        self.variables.insert(name.clone(), condition(filter));
        format!("where: ${name}")
    }

    fn fields(&mut self, table: usize, fields: &[Field]) -> String {
        let label = |alias: &str, field: &str| match alias == field {
            true => field.to_owned(),
            false => format!("{alias}: {field}"),
        };
        let target = |rel: &str| self.app.tables[table].rel(rel).target;
        let mut parts = Vec::new();
        for field in fields {
            parts.push(match field {
                Field::Typename => "__typename".to_owned(),
                Field::Column(alias, column) => label(alias, column),
                Field::One(alias, rel, fields) => {
                    let target = target(rel);
                    format!("{} {}", label(alias, rel), self.fields(target, fields))
                }
                Field::Many(alias, rel, page) => self.page(&label(alias, rel), page),
                Field::Aggregate {
                    alias,
                    rel,
                    filter,
                    count,
                    nodes,
                } => {
                    let target = target(rel);
                    let arguments = filter
                        .as_ref()
                        .map(|filter| format!("({})", self.filter(target, filter)));
                    let count = count.then(|| "aggregate { count }".to_owned());
                    let nodes = nodes
                        .as_ref()
                        .map(|nodes| format!("nodes {}", self.fields(target, nodes)));
                    format!(
                        "{}{} {{ {} }}",
                        label(alias, &format!("{rel}_aggregate")),
                        arguments.unwrap_or_default(),
                        count.into_iter().chain(nodes).collect::<Vec<_>>().join(" ")
                    )
                }
            });
        }
        format!("{{ {} }}", parts.join(" "))
    }
}

fn condition(filter: &Filter) -> Value {
    let list = |items: &[Filter]| items.iter().map(condition).collect::<Vec<_>>();
    match filter {
        Filter::All => json!({}),
        Filter::And(items) => json!({ "_and": list(items) }),
        Filter::Or(items) => json!({ "_or": list(items) }),
        Filter::Not(item) => json!({ "_not": condition(item) }),
        Filter::Rel(field, item) => json!({ field: condition(item) }),
        Filter::IsNull(column, is_null) => json!({ column: { "_is_null": is_null } }),
        Filter::In(column, negated, values) => {
            let values: Vec<Value> = values.iter().map(input).collect();
            json!({ column: { if *negated { "_nin" } else { "_in" }: values } })
        }
        Filter::Column(column, test, value) => {
            let test = match test {
                Test::Icontains => "_icontains",
                Test::Is(Op::Eq) => "_eq",
                Test::Is(Op::Neq) => "_neq",
                Test::Is(Op::Gt) => "_gt",
                Test::Is(Op::Gte) => "_gte",
                Test::Is(Op::Lt) => "_lt",
                Test::Is(Op::Lte) => "_lte",
                Test::Is(Op::Like) => "_like",
                Test::Is(Op::Ilike) => "_ilike",
            };
            json!({ column: { test: input(value) } })
        }
    }
}

/// A value as a variable. Integers that a double cannot hold travel as text.
fn input(cell: &Cell) -> Value {
    use base64::Engine as _;
    const EXACT: u64 = 1 << 53;
    match cell {
        Cell::Null => Value::Null,
        Cell::Bool(value) => json!(value),
        Cell::Int(value) if value.unsigned_abs() > EXACT => json!(value.to_string()),
        Cell::Int(value) => json!(value),
        Cell::Uint(value) if *value > EXACT => json!(value.to_string()),
        Cell::Uint(value) => json!(value),
        Cell::Float(value) => json!(value),
        Cell::Text(value) | Cell::Time(value) => json!(value),
        Cell::Bytes(value) => json!(base64::engine::general_purpose::STANDARD.encode(value)),
        Cell::Json(value) => value.clone(),
    }
}
