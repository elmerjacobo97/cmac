//! Declarative catalog of known cleanable categories (data, not logic).

pub mod apps;
mod catalog;
pub mod files;
pub mod prune;
pub mod tools;

pub use catalog::{CATALOG, OWNED_BY_APP, Rule, SHARED_STORES, SYSTEM_PROCESSES, projects};
