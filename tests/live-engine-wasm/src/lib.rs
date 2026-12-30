//! The live engine in a browser: a spike (`docs/live/browser-engine.md`).
//!
//! `src/graphql/filter.rs`, `src/graphql/live_engine.rs`, the table metadata
//! and the row-change type are compiled from the framework's own files.
//! [`graphql::compile`] stands in for the SQL compiler's module, whose types
//! the engine borrows and which cannot be built for a browser.
//!
//! The module imports nothing. JavaScript asks [`reserve`] for room, writes
//! its argument there, and passes the length.
#![allow(dead_code)]

#[path = "../../../src/canonical_json.rs"]
mod canonical_json;
#[path = "../../../src/read_model/change.rs"]
mod change;
#[cfg_attr(feature = "json", path = "json.rs")]
#[cfg_attr(not(feature = "json"), path = "compact.rs")]
mod codec;
mod graphql;
#[cfg(feature = "lists")]
mod lists;
mod table;
mod wire;

mod read_model {
    #[cfg(feature = "routing")]
    pub use crate::change::{ReadModelChange, RowChange};
}

/// `TableStoreError` wraps the framework's lock error.
mod lock {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LockError;

    impl std::fmt::Display for LockError {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Ok(())
        }
    }
}

use std::cell::RefCell;

use serde_json::{Map, Value};

use graphql::filter::{ClaimRef, FilterExpr, LitValue, Truth};
use table::{ColumnType, TableSchema};

/// One read as a client describes it: a table, what the role may see of it,
/// what the client asks for, and the viewer's claims.
pub(crate) struct Plan {
    pub(crate) schema: TableSchema,
    pub(crate) policy: FilterExpr,
    pub(crate) client: FilterExpr,
    pub(crate) claims: Map<String, Value>,
    #[cfg(feature = "lists")]
    pub(crate) order: Vec<lists::Key>,
    #[cfg(feature = "lists")]
    pub(crate) limit: Option<usize>,
}

pub(crate) type Row = Map<String, Value>;

impl Plan {
    /// Whether `row` is in the read, as SQL decides it.
    fn admits(&self, row: &Row) -> Truth {
        let claims = |claim: &ClaimRef, column_type: &ColumnType| {
            let value = self.claims.get(&claim.header)?;
            Some(match column_type {
                ColumnType::Text | ColumnType::Timestamp => {
                    LitValue::String(value.as_str()?.to_string())
                }
                ColumnType::Boolean => LitValue::Bool(value.as_bool()?),
                ColumnType::Integer | ColumnType::UnsignedInteger => LitValue::I64(value.as_i64()?),
                ColumnType::Float => LitValue::F64(value.as_f64()?),
                _ => return None,
            })
        };
        let policy = self.policy.evaluate(&self.schema, row, &claims);
        if policy == Truth::False {
            return policy;
        }
        match self.client.evaluate(&self.schema, row, &claims) {
            Truth::True => policy,
            client => client,
        }
    }
}

#[derive(Default)]
struct State {
    input: Vec<u8>,
    output: Vec<u32>,
    plans: Vec<Plan>,
    #[cfg(feature = "routing")]
    engine: graphql::live_engine::LiveEngine<u32>,
    #[cfg(feature = "routing")]
    reads: Vec<(graphql::live_engine::ReadId, graphql::live_engine::RowRead)>,
    #[cfg(feature = "lists")]
    lists: Vec<(usize, lists::List)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// What a call answers when its argument does not decode or cannot be used.
const REFUSED: i32 = -1;

fn with(call: impl FnOnce(&mut State) -> Option<i32>) -> i32 {
    STATE.with_borrow_mut(|state| call(state).unwrap_or(REFUSED))
}

#[no_mangle]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    STATE.with_borrow_mut(|state| {
        state.input.resize(len, 0);
        state.input.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn output() -> *const u32 {
    STATE.with_borrow(|state| state.output.as_ptr())
}

/// Take a plan from the input; returns its number.
#[no_mangle]
pub extern "C" fn plan() -> i32 {
    with(|state| {
        state.plans.push(codec::plan(&state.input)?);
        Some(state.plans.len() as i32 - 1)
    })
}

/// Whether the plan admits the row in the input: 1 yes, 0 no, 2 undecided.
#[no_mangle]
pub extern "C" fn evaluate(plan: usize) -> i32 {
    with(|state| {
        let row = codec::row(&state.input)?;
        Some(match state.plans.get(plan)?.admits(&row) {
            Truth::False => 0,
            Truth::True => 1,
            Truth::Unknown => 2,
        })
    })
}

/// Open a live read of the plan; returns its number.
#[cfg(feature = "routing")]
#[no_mangle]
pub extern "C" fn open(plan: usize) -> i32 {
    with(|state| {
        let plan = state.plans.get(plan)?;
        let shape = state.engine.shape(&plan.schema, Some(&plan.policy));
        let claims = shape.claims().iter().map(|claim| {
            Some(match plan.claims.get(claim)? {
                Value::String(text) => text.clone(),
                Value::Bool(value) => String::from(if *value { "true" } else { "false" }),
                Value::Number(number) => number.to_string(),
                _ => return None,
            })
        });
        let claims = claims.collect::<Option<Vec<_>>>()?;
        let read = graphql::live_engine::RowRead::new(shape, claims);
        state.reads.push((state.engine.open(), read));
        Some(state.reads.len() as i32 - 1)
    })
}

/// The read waits, holding the rows whose keys are in the input.
#[cfg(feature = "routing")]
#[no_mangle]
pub extern "C" fn wait(number: usize) -> i32 {
    with(|state| {
        let held = codec::keys(&state.input)?;
        let (id, read) = state.reads.get(number)?;
        let held = read.hold(&held)?;
        state.engine.skip(*id);
        state.engine.wait(*id, &read.interest(&held), number as u32);
        Some(0)
    })
}

/// Publish the change in the input; returns how many reads it wakes, whose
/// numbers are in the output.
#[cfg(feature = "routing")]
#[no_mangle]
pub extern "C" fn publish(plan: usize) -> i32 {
    with(|state| {
        let change = codec::change(&state.plans.get(plan)?.schema, &state.input)?;
        state.output = state.engine.publish(change);
        Some(state.output.len() as i32)
    })
}

/// Start a list of the plan from the rows in the input, in their order.
#[cfg(feature = "lists")]
#[no_mangle]
pub extern "C" fn list(plan: usize) -> i32 {
    with(|state| {
        let rows = codec::rows(&state.input)?;
        state.lists.push((plan, lists::List::new(rows)));
        Some(state.lists.len() as i32 - 1)
    })
}

/// Put the row in the input into the list, or move or remove it. Returns 0
/// when the list stays as it was, 1 when it changed (the output says where a
/// row left and where one entered, `u32::MAX` for neither), and 2 when only
/// the server can tell.
#[cfg(feature = "lists")]
#[no_mangle]
pub extern "C" fn apply(list: usize) -> i32 {
    with(|state| {
        let row = codec::row(&state.input)?;
        let (plan, list) = state.lists.get_mut(list)?;
        let plan = &state.plans[*plan];
        Some(match list.apply(plan, row) {
            lists::Applied::Unchanged => 0,
            lists::Applied::Changed { left, entered } => {
                let place = |place: Option<usize>| place.map_or(u32::MAX, |place| place as u32);
                state.output = vec![place(left), place(entered)];
                1
            }
            lists::Applied::Undecided => 2,
        })
    })
}
