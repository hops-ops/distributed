//! Stable JSON bytes for protocol codecs, even with serde_json's preserve_order.

use serde::Serialize;
use serde_json::Value;

pub(crate) fn sorted(mut value: Value) -> Value {
    value.sort_all_objects();
    value
}

pub(crate) fn to_vec(value: &impl Serialize) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&sorted(serde_json::to_value(value)?))
}
