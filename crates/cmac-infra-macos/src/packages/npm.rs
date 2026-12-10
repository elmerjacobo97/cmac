//! Global packages of the `npm` on PATH.

use super::*;
use std::path::Path;

pub(super) fn installed() -> io::Result<Option<Vec<Package>>> {
    let Some(list) = output("npm", &["ls", "-g", "--depth=0", "--json"])? else { return Ok(None) };
    let Some(root) = output("npm", &["root", "-g"])? else { return Ok(None) };
    parse(&list, Path::new(root.trim())).map(Some)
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
