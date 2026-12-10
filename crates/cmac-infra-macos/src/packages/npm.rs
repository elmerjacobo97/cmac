//! Global packages of the `npm` on PATH.

use super::*;
use std::path::Path;

/// The `npm` on PATH, plus other folders `npm -g` is known to install under.
pub(super) fn installed(home: &Path) -> io::Result<Option<Vec<Package>>> {
    let Some(list) = output("npm", &["ls", "-g", "--depth=0", "--json"])? else { return Ok(None) };
    let Some(root) = output("npm", &["root", "-g"])? else { return Ok(None) };
    let root = PathBuf::from(root.trim());
    let mut packages = parse(&list, &root)?;

    let mut seen = vec![real(&root)];
    for prefix in other_prefixes(home) {
        let modules = prefix.join("lib/node_modules");
        if !modules.is_dir() || seen.contains(&real(&modules)) {
            continue;
        }
        seen.push(real(&modules));
        let dir = prefix.to_string_lossy();
        // An extra folder that cannot be read does not hide the main list.
        let Ok(Some(list)) = output("npm", &["ls", "-g", "--prefix", &dir, "--depth=0", "--json"]) else { continue };
        let Ok(more) = parse(&list, &modules) else { continue };
        packages.extend(
            more.into_iter()
                // Each Node install brings its own copy of these.
                .filter(|p| p.name != "npm" && p.name != "corepack")
                .map(|p| Package { prefix: Some(prefix.clone()), ..p }),
        );
    }
    Ok(Some(packages))
}

fn other_prefixes(home: &Path) -> Vec<PathBuf> {
    let mut prefixes = vec![
        home.join(".local"),
        home.join(".npm-global"),
        PathBuf::from("/opt/homebrew"),
        PathBuf::from("/usr/local"),
    ];
    // Node versions installed with fnm and nvm.
    for (versions, inside) in [(".local/share/fnm/node-versions", "installation"), (".nvm/versions/node", "")] {
        let Ok(dirs) = std::fs::read_dir(home.join(versions)) else { continue };
        let mut found: Vec<PathBuf> = dirs.flatten().map(|d| d.path().join(inside)).collect();
        found.sort();
        prefixes.extend(found);
    }
    prefixes
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn parse(list: &str, root: &Path) -> io::Result<Vec<Package>> {
    let value = json(list)?;
    let Some(dependencies) = value["dependencies"].as_object() else { return Ok(Vec::new()) };
    Ok(dependencies
        .iter()
        .map(|(name, d)| Package {
            name: name.clone(),
            version: d["version"].as_str().map(Into::into),
            paths: vec![root.join(name)],
            requested: true,
            needs: Vec::new(),
            prefix: None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_global_packages() {
        let list = r#"{"dependencies":{"@canva/cli":{"version":"2.8.1"}}}"#;
        let p = &parse(list, Path::new("/n")).unwrap()[0];
        assert_eq!((p.name.as_str(), p.version.as_deref()), ("@canva/cli", Some("2.8.1")));
        assert_eq!(p.paths, [Path::new("/n/@canva/cli")]);
        assert!(parse("{}", Path::new("/n")).unwrap().is_empty());
    }
}
