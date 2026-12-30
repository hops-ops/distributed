//! `src/table`, without its registry, migrations and SQL.

#[path = "../../../src/table/error.rs"]
mod error;
#[path = "../../../src/table/json_type.rs"]
mod json_type;
#[path = "../../../src/table/metadata.rs"]
mod metadata;

pub use error::TableStoreError;
pub use json_type::JsonShape;
pub use metadata::{
    ColumnType, PrimaryKey, RowKey, RowValue, RowValues, TableColumn, TableKind, TableSchema,
};
