//! Declarative catalog of known cleanable categories (data, not logic).

pub mod apps;
mod catalog;
pub mod files;

pub use catalog::{CATALOG, Rule, projects};
