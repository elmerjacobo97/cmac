//! Paths that must never be removed, regardless of which rule or frontend asks.

use std::path::{Component, Path, PathBuf};

const PROTECTED_PREFIXES: &[&str] = &[
    "/System", "/usr", "/bin", "/sbin", "/etc", "/private", "/Applications", "/Library", "/Users/Shared",
];

const PROTECTED_HOME_DIRS: &[&str] = &[
    "", "Library", "Documents", "Desktop", "Pictures", "Movies", "Music", "Public", "Applications",
    ".ssh", ".gnupg", ".config",
];

/// True if `path` is a protected location: the file system root, a system
/// directory (or anything inside), or a top-level user folder itself.
pub fn is_protected(path: &Path, home: &Path) -> bool {
    if path == Path::new("/") || path == Path::new("/Users") || path == Path::new("/Volumes") {
        return true;
    }
    if PROTECTED_PREFIXES.iter().any(|p| path.starts_with(p)) {
        return true;
    }
    PROTECTED_HOME_DIRS.iter().any(|d| path == home.join(d))
}

/// True if `path` lies strictly inside one of `roots` (never a root itself) and
/// contains no `..` components. Comparison is by path component, so `/Users/me2`
/// is not inside `/Users/me`.
pub fn is_within_allowed_roots(path: &Path, roots: &[PathBuf]) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) || !path.is_absolute() {
        return false;
    }
    roots.iter().any(|r| path != r && path.starts_with(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_system_and_home_roots() {
        let home = Path::new("/Users/me");
        for p in ["/", "/System/Library", "/Applications/Safari.app", "/Users/me", "/Users/me/Library", "/Users/me/Documents", "/Users/me/.ssh"] {
            assert!(is_protected(Path::new(p), home), "{p}");
        }
    }

    #[test]
    fn allowed_roots_are_strict() {
        let roots = vec![PathBuf::from("/Users/me"), PathBuf::from("/Volumes/T7/Projects")];
        let ok = |p: &str| is_within_allowed_roots(Path::new(p), &roots);
        assert!(ok("/Users/me/Library/Caches/foo"));
        assert!(ok("/Volumes/T7/Projects/app/node_modules"));
        assert!(!ok("/Users/me"), "a root itself is never allowed");
        assert!(!ok("/Users/me2/x"), "sibling with the same string prefix");
        assert!(!ok("/Users/me/../other/x"), "parent traversal");
        assert!(!ok("/etc/passwd"));
        assert!(!ok("relative/path"));
    }

    #[test]
    fn allows_cache_locations() {
        let home = Path::new("/Users/me");
        for p in ["/Users/me/Library/Caches", "/Users/me/Downloads", "/Users/me/.npm", "/Users/me/Library/Caches/Homebrew"] {
            assert!(!is_protected(Path::new(p), home), "{p}");
        }
    }
}
