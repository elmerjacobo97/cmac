//! Paths that must never be removed, regardless of which rule or frontend asks.

use std::path::Path;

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
    fn allows_cache_locations() {
        let home = Path::new("/Users/me");
        for p in ["/Users/me/Library/Caches", "/Users/me/Downloads", "/Users/me/.npm", "/Users/me/Library/Caches/Homebrew"] {
            assert!(!is_protected(Path::new(p), home), "{p}");
        }
    }
}
