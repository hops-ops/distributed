//! Review of the list rules (PR #628), by another hand than theirs.
//!
//! [`worlds`] holds `LiveList::change` to every table a list can come from,
//! without a database: a list decided from the wrong assumption about the rows
//! that were never sent is wrong in one of them. [`filters`] holds
//! `FilterExpr::met_by` and `time::instant` to the databases, [`sql`] the
//! rules to SQL where the author's seeds do not go, and [`contract`] shows what
//! a caller has to know and is not told. The tests that are ignored fail: each
//! names its finding.
//!
//! ```text
//! cargo test --all-features --test graphql -- graphql_live_list::review::
//! REVIEW_SEEDS=200 cargo test --all-features --test graphql -- graphql_live_list::review::filters
//! REVIEW_KEYS=4 REVIEW_LISTS=20000 cargo test --all-features --test graphql -- graphql_live_list::review::worlds
//! cargo test --all-features --test graphql -- graphql_live_list::review:: --ignored
//! ```

mod contract;
mod filters;
mod sql;
mod worlds;

fn number(name: &str, default: u64) -> u64 {
    let value = std::env::var(name).ok();
    value.map_or(default, |value| value.parse().expect(name))
}

/// `REVIEW_SEEDS` seeds from `REVIEW_SEED` on.
fn seeds() -> std::ops::Range<u64> {
    let first = number("REVIEW_SEED", 1);
    first..first + number("REVIEW_SEEDS", 2)
}
