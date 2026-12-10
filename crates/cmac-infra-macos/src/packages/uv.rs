//! `uv tool` installs.

use super::*;

pub(super) fn installed() -> io::Result<Option<Vec<Package>>> {
    Ok(output("uv", &["tool", "list", "--show-paths"])?.map(|t| parse(&t)))
}

/// Tool lines read `name v1.2.3 (/path)`; the lines starting with `-` are its commands.
fn parse(text: &str) -> Vec<Package> {
    text.lines()
        .filter(|l| !l.starts_with('-'))
        .filter_map(|l| {
            let (head, path) = l.split_once(" (")?;
            let (name, version) = head.split_once(" v")?;
            Some(Package {
                name: name.into(),
                version: version.split_whitespace().next().map(Into::into),
                paths: vec![path.strip_suffix(')')?.into()],
                requested: true,
                needs: Vec::new(),
                prefix: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tools_and_ignores_their_commands() {
        let text = "graphifyy v0.9.61 (/t/graphifyy)\n- graphify (/b/graphify)\n";
        let p = parse(text);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].version.as_deref()), ("graphifyy", Some("0.9.61")));
        assert_eq!(p[0].paths, [std::path::Path::new("/t/graphifyy")]);
    }
}
