//! What the checker and the application under test say to each other: an
//! application (tables, grants, identity) and a stream of commits. It knows
//! nothing of the framework.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Ty {
    Text,
    Bool,
    Int,
    Uint,
    Float,
    Bytes,
    Json,
    Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub ty: Ty,
    pub nullable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelKind {
    HasMany,
    BelongsTo,
    ManyToMany,
}

/// A relationship of a table to the table at `target`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rel {
    pub field: String,
    pub kind: RelKind,
    pub target: usize,
    /// `HasMany`: columns of the target. `BelongsTo`: columns of this table.
    /// `ManyToMany`: columns of the join table that name this table.
    pub keys: Vec<String>,
    /// The join table of a `ManyToMany`, and its columns that name the target.
    pub through: Option<usize>,
    pub target_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// The GraphQL object type.
    pub model: String,
    /// The SQL table and GraphQL root field.
    pub name: String,
    pub columns: Vec<Column>,
    /// The key columns, in key order.
    pub key: Vec<String>,
    pub indexes: Vec<Vec<String>>,
    pub rels: Vec<Rel>,
    /// Whether GraphQL has a type for it at all.
    pub exposed: bool,
}

impl Table {
    pub fn column(&self, name: &str) -> &Column {
        self.columns
            .iter()
            .find(|column| column.name == name)
            .unwrap_or_else(|| panic!("{} has no column {name}", self.name))
    }
    pub fn rel(&self, field: &str) -> &Rel {
        self.rels
            .iter()
            .find(|rel| rel.field == field)
            .unwrap_or_else(|| panic!("{} has no relationship {field}", self.name))
    }
}

/// One value of one column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    /// As its shortest text, so that no JSON reader rounds it.
    Float(#[serde(with = "float_text")] f64),
    Text(String),
    Bytes(Vec<u8>),
    Json(serde_json::Value),
    Time(String),
}

mod float_text {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{value:e}"))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

pub type Row = BTreeMap<String, Cell>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Eq,
    Neq,
    Gt,
    Gte,
    Lt,
    Lte,
    Like,
    Ilike,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Operand {
    Lit(Cell),
    Claim(String),
}

/// A row policy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Policy {
    And(Vec<Policy>),
    Or(Vec<Policy>),
    Not(Box<Policy>),
    Cmp(String, Op, Operand),
    In {
        column: String,
        values: Vec<Operand>,
        negated: bool,
    },
    IsNull(String, bool),
    Rel(String, Box<Policy>),
}

/// What one role may read of one table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub role: String,
    pub table: usize,
    /// `None` grants every column.
    pub columns: Option<Vec<String>>,
    /// `None` grants every row.
    pub rows: Option<Policy>,
    pub limit: Option<u64>,
    pub aggregations: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub tables: Vec<Table>,
    pub roles: Vec<String>,
    pub grants: Vec<Grant>,
    pub issuer: String,
    pub audience: String,
    pub jwks: String,
    /// The secret of the causal protocol, or nothing to run without it.
    pub protocol_key: Option<[u8; 32]>,
    /// Whether a projector writes the tables, or the application itself.
    #[serde(default)]
    pub projected: bool,
}

impl App {
    pub fn grant(&self, role: &str, table: usize) -> Option<&Grant> {
        self.grants
            .iter()
            .find(|grant| grant.role == role && grant.table == table)
    }
}

/// One write of a commit. Each names the table by its place in the
/// application.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Write {
    /// Writes the whole row, which may exist or not.
    Put {
        table: usize,
        row: Row,
    },
    /// Writes a row that must not exist.
    Insert {
        table: usize,
        row: Row,
    },
    /// Changes some columns of a row that exists.
    Patch {
        table: usize,
        key: Row,
        set: Row,
    },
    Delete {
        table: usize,
        key: Row,
    },
}

/// A line to an application process: writes that commit as one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub writes: Vec<Write>,
}

/// A line from an application process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    /// It listens at this address (empty for a process that only writes).
    Ready(String),
    Committed,
    Refused(String),
}
