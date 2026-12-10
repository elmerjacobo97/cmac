//! Duplicate groups inside a `dupes` result.

use cmac_core::domain::DupeGroup;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct DupeGroupDto {
    /// Size of one copy.
    pub bytes: u64,
    /// Space taken by the removable copies (upper bound: APFS clones share blocks).
    pub wasted_bytes: u64,
    pub keep: String,
    pub copies: Vec<String>,
}

impl From<&DupeGroup> for DupeGroupDto {
    fn from(g: &DupeGroup) -> Self {
        Self {
            bytes: g.size,
            wasted_bytes: g.wasted(),
            keep: g.keep.to_string_lossy().into_owned(),
            copies: g.copies.iter().map(|c| c.to_string_lossy().into_owned()).collect(),
        }
    }
}
