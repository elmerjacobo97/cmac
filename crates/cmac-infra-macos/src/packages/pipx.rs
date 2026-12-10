//! `pipx` installs.

use super::*;
use std::path::Path;

pub(super) fn installed() -> io::Result<Option<Vec<Package>>> {
    let Some(list) = output("pipx", &["list", "--json"])? else { return Ok(None) };
    let Some(venvs) = output("pipx", &["environment", "--value", "PIPX_LOCAL_VENVS"])? else { return Ok(None) };
    parse(&list, Path::new(venvs.trim())).map(Some)
}

fn parse(list: &str, venvs: &Path) -> io::Result<Vec<Package>> {
    let value = json(list)?;
    let Some(all) = value["venvs"].as_object() else { return Ok(Vec::new()) };
    Ok(all
        .iter()
        .map(|(name, v)| Package {
            name: name.clone(),
            version: v["metadata"]["main_package"]["package_version"].as_str().map(Into::into),
            paths: vec![venvs.join(name)],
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
    fn reads_venvs() {
        let list = r#"{"venvs":{"sqlfluff":{"metadata":{"main_package":{"package_version":"4.3.0"}}}}}"#;
        let p = &parse(list, Path::new("/v")).unwrap()[0];
        assert_eq!((p.name.as_str(), p.version.as_deref()), ("sqlfluff", Some("4.3.0")));
        assert_eq!(p.paths, [Path::new("/v/sqlfluff")]);
    }
}
