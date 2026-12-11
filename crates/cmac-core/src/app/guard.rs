//! Checks and the removal step shared by every use case that removes things
//! (`apply_clean`, `apply_uninstall`, `apply_orphans`).

use crate::domain::{Disposal, NodeKind, Outcome, PlanItem};
use crate::ports::{FileSystem, Trasher};
use std::io::ErrorKind;

/// The item must still exist with the same type it had when planned, and must not be
/// a mount point (a different device than its parent means another volume is mounted there).
pub(crate) fn check_live(fs: &dyn FileSystem, item: &PlanItem) -> Result<(), String> {
    let now = match fs.stat(&item.path) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err("no longer exists".into()),
        Err(e) => return Err(format!("cannot stat: {e}")),
    };
    if now.kind != item.kind {
        return Err("changed type since the plan was made".into());
    }
    if let (Some(me), Some(parent)) = (now.id, item.path.parent().and_then(|p| fs.stat(p).ok()).and_then(|p| p.id))
        && me.dev != parent.dev
    {
        return Err("is a mount point".into());
    }
    Ok(())
}

/// Removes one already-validated item.
pub(crate) fn dispose(trasher: &dyn Trasher, item: &PlanItem, disposal: Disposal) -> Outcome {
    let r = match disposal {
        Disposal::Trash => trasher.trash(&item.path),
        Disposal::Permanent => trasher.remove_permanently(&item.path).map(|()| None),
    };
    match r {
        Ok(trashed) => Outcome::Done(trashed),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            Outcome::Failed(format!("{e} (owned by another user or protected; remove it with Finder)"))
        }
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

/// `true` for kinds that may be planned at all (never devices, sockets, ...).
pub(crate) fn removable_kind(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Dir | NodeKind::File | NodeKind::Symlink)
}
