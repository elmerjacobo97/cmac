//! Where a category's items come from: a catalog rule or a project artifact type.

use crate::domain::{Category, CleanPolicy};
use crate::rules::{Rule, projects};

/// Where a category's items come from.
pub(super) enum Source<'a> {
    Rule(&'a Rule),
    Project(Category),
}

impl Source<'_> {
    pub(super) fn category(&self) -> Category {
        match self {
            Source::Rule(r) => r.category,
            Source::Project(c) => *c,
        }
    }
    pub(super) fn policy(&self) -> CleanPolicy {
        match self {
            Source::Rule(r) => r.clean,
            Source::Project(_) => CleanPolicy::Whole,
        }
    }
}

pub(super) fn all_sources(rules: &[Rule]) -> Vec<Source<'_>> {
    rules.iter().map(Source::Rule).chain(projects::ALL.iter().copied().map(Source::Project)).collect()
}
