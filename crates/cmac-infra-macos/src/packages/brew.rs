//! Homebrew formulae (casks are apps; `cmac uninstall` covers those).

use super::*;
use std::path::Path;

pub(super) fn installed() -> io::Result<Option<Vec<Package>>> {
    let Some(info) = output("brew", &["info", "--json=v2", "--installed"])? else { return Ok(None) };
    let Some(cellar) = output("brew", &["--cellar"])? else { return Ok(None) };
    parse(&info, Path::new(cellar.trim())).map(Some)
}

fn parse(info: &str, cellar: &Path) -> io::Result<Vec<Package>> {
    let value = json(info)?;
    let formulae = value["formulae"].as_array().ok_or_else(|| io::Error::other("unexpected output: no formulae"))?;
    Ok(formulae
        .iter()
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let installed = f["installed"].as_array()?;
            let short = |n: &str| n.rsplit('/').next().unwrap_or(n).to_string();
            Some(Package {
                name: name.into(),
                version: installed.last().and_then(|i| i["version"].as_str()).map(Into::into),
                paths: vec![cellar.join(name)],
                requested: installed.iter().any(|i| i["installed_on_request"].as_bool() == Some(true)),
                needs: f["dependencies"].as_array().into_iter().flatten().filter_map(|d| d.as_str()).map(short).collect(),
                prefix: None,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_formulae() {
        let info = r#"{"formulae":[{"name":"qwen-code","dependencies":["node","a/tap/rg"],
            "installed":[{"version":"0.14.2","installed_on_request":true}]}],"casks":[]}"#;
        let p = &parse(info, Path::new("/c")).unwrap()[0];
        assert_eq!((p.name.as_str(), p.version.as_deref(), p.requested), ("qwen-code", Some("0.14.2"), true));
        assert_eq!(p.paths, [Path::new("/c/qwen-code")]);
        assert_eq!(p.needs, ["node", "rg"]);
    }
}
