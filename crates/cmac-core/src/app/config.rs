//! Persistent configuration (`~/.config/cmac/config.toml`).
//!
//! Parsed strictly (fail-closed) without external dependencies so `cmac-core` stays pure.

use crate::domain::Size;
use crate::rules::{Rule, projects};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub projects: Vec<PathBuf>,
    pub min_size: Option<Size>,
    pub older_than_days: Option<u64>,
    pub exclude_categories: Vec<String>,
    pub history_max_days: Option<u64>,
    pub history_max_runs: Option<usize>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("line {line}: {why}: {text}")]
pub struct ConfigError {
    pub line: usize,
    pub text: String,
    pub why: &'static str,
}

/// Every valid category id (catalog rules + project artifact categories).
pub fn all_category_ids(rules: &[Rule]) -> Vec<&'static str> {
    rules.iter().map(|r| r.category.id).chain(projects::ALL.iter().map(|c| c.id)).collect()
}

struct PendingArray {
    key: &'static str,
    start_line: usize,
    items: Vec<(usize, String)>,
    expect_comma: bool,
}

impl Config {
    pub fn parse(text: &str, home: &Path, valid_categories: &[&str]) -> Result<Self, ConfigError> {
        let mut config = Config::default();
        let mut seen_keys: HashSet<&'static str> = HashSet::new();
        let mut pending: Option<PendingArray> = None;

        for (idx, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line_no = idx + 1;
            let stripped = strip_comment(raw).map_err(|why| ConfigError {
                line: line_no,
                text: raw.trim().to_string(),
                why,
            })?;
            let line = stripped.trim();
            if line.is_empty() {
                continue;
            }
            let err = |why: &'static str| ConfigError {
                line: line_no,
                text: line.to_string(),
                why,
            };

            if let Some(mut arr) = pending.take() {
                if let Some(items) = parse_array_fragment(line, &mut arr, line_no)? {
                    apply_array(&mut config, arr.key, items, home, valid_categories)?;
                } else {
                    pending = Some(arr);
                }
                continue;
            }

            if line.starts_with('[') {
                return Err(err("section headers are not supported"));
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                return Err(err("expected `key = value`"));
            };
            let key = raw_key.trim();
            let val = raw_val.trim();

            let canonical = match key {
                "projects" => "projects",
                "min_size" => "min_size",
                "older_than_days" => "older_than_days",
                "exclude_categories" => "exclude_categories",
                "history_max_days" => "history_max_days",
                "history_max_runs" => "history_max_runs",
                _ => return Err(err("unknown setting")),
            };
            if !seen_keys.insert(canonical) {
                return Err(err("duplicate setting"));
            }

            match canonical {
                "min_size" => {
                    let s = parse_single_string(val).map_err(&err)?;
                    let size: Size = s.parse().map_err(|_| err("invalid size"))?;
                    config.min_size = Some(size);
                }
                "older_than_days" => {
                    if val.is_empty() || !val.chars().all(|c| c.is_ascii_digit()) {
                        return Err(err("expected a non-negative integer"));
                    }
                    let days: u64 = val.parse().map_err(|_| err("invalid number of days"))?;
                    config.older_than_days = Some(days);
                }
                "history_max_days" => {
                    if val.is_empty() || !val.chars().all(|c| c.is_ascii_digit()) {
                        return Err(err("expected a positive integer"));
                    }
                    let days: u64 = val.parse().map_err(|_| err("invalid number of days"))?;
                    if days == 0 {
                        return Err(err("must be at least 1"));
                    }
                    config.history_max_days = Some(days);
                }
                "history_max_runs" => {
                    if val.is_empty() || !val.chars().all(|c| c.is_ascii_digit()) {
                        return Err(err("expected a positive integer"));
                    }
                    let runs: usize = val.parse().map_err(|_| err("invalid number of runs"))?;
                    if runs == 0 {
                        return Err(err("must be at least 1"));
                    }
                    config.history_max_runs = Some(runs);
                }
                "projects" | "exclude_categories" => {
                    let Some(rest) = val.strip_prefix('[') else {
                        return Err(err("expected an array `[...]`"));
                    };
                    let mut arr = PendingArray {
                        key: canonical,
                        start_line: line_no,
                        items: Vec::new(),
                        expect_comma: false,
                    };
                    if let Some(items) = parse_array_fragment(rest, &mut arr, line_no)? {
                        apply_array(&mut config, arr.key, items, home, valid_categories)?;
                    } else {
                        pending = Some(arr);
                    }
                }
                _ => unreachable!(),
            }
        }

        if let Some(arr) = pending {
            return Err(ConfigError {
                line: arr.start_line,
                text: format!("{} = [...", arr.key),
                why: "unclosed array",
            });
        }

        Ok(config)
    }
}

fn apply_array(
    config: &mut Config,
    key: &'static str,
    items: Vec<(usize, String)>,
    home: &Path,
    valid_categories: &[&str],
) -> Result<(), ConfigError> {
    match key {
        "projects" => {
            for (line, raw) in items {
                let path = parse_config_path(&raw, home).map_err(|why| ConfigError {
                    line,
                    text: raw,
                    why,
                })?;
                if !config.projects.contains(&path) {
                    config.projects.push(path);
                }
            }
        }
        "exclude_categories" => {
            for (line, raw) in items {
                if !valid_categories.contains(&raw.as_str()) {
                    return Err(ConfigError {
                        line,
                        text: raw,
                        why: "unknown category id",
                    });
                }
                if !config.exclude_categories.contains(&raw) {
                    config.exclude_categories.push(raw);
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn parse_config_path(raw: &str, home: &Path) -> Result<PathBuf, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty path");
    }
    if trimmed.contains(['*', '?']) {
        return Err("wildcards are not supported, list the folder instead");
    }
    let path = match trimmed.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) => match rest.strip_prefix('/') {
            Some(rel) => home.join(rel),
            None => return Err("only ~ and ~/ are understood"),
        },
        None => PathBuf::from(trimmed),
    };
    if !path.is_absolute() {
        return Err("not an absolute path (start it with / or ~/)");
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return Err("`..` is not allowed");
    }
    Ok(path)
}

/// Strips a `#` comment outside single- or double-quoted strings.
fn strip_comment(line: &str) -> Result<&str, &'static str> {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return Ok(&line[..idx]),
                _ => {}
            }
        }
    }
    if in_double || in_single {
        return Err("unclosed string");
    }
    Ok(line)
}

fn parse_single_string(val: &str) -> Result<String, &'static str> {
    let (parsed, rest) = take_string(val.trim())?;
    if !rest.trim().is_empty() {
        return Err("unexpected trailing characters");
    }
    Ok(parsed)
}

fn parse_array_fragment(
    mut s: &str,
    arr: &mut PendingArray,
    line_no: usize,
) -> Result<Option<Vec<(usize, String)>>, ConfigError> {
    let err = |why: &'static str| ConfigError {
        line: line_no,
        text: s.trim().to_string(),
        why,
    };
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Ok(None);
        }
        if let Some(after) = s.strip_prefix(']') {
            if !after.trim().is_empty() {
                return Err(err("unexpected trailing characters after `]`"));
            }
            return Ok(Some(std::mem::take(&mut arr.items)));
        }
        if arr.expect_comma {
            let Some(after) = s.strip_prefix(',') else {
                return Err(err("expected `,` between array items"));
            };
            arr.expect_comma = false;
            s = after;
            continue;
        }
        if s.starts_with(',') {
            return Err(err("unexpected `,`"));
        }
        let (item, rest) = take_string(s).map_err(&err)?;
        arr.items.push((line_no, item));
        arr.expect_comma = true;
        s = rest;
    }
}

fn take_string(s: &str) -> Result<(String, &str), &'static str> {
    if let Some(rest) = s.strip_prefix('"') {
        let mut out = String::new();
        let mut escaped = false;
        for (idx, ch) in rest.char_indices() {
            if escaped {
                match ch {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    _ => return Err("unsupported escape sequence"),
                }
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                return Ok((out, &rest[idx + 1..]));
            } else {
                out.push(ch);
            }
        }
        Err("unclosed string")
    } else if let Some(rest) = s.strip_prefix('\'') {
        if let Some(end) = rest.find('\'') {
            Ok((rest[..end].to_string(), &rest[end + 1..]))
        } else {
            Err("unclosed string")
        }
    } else {
        Err("expected quoted string")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::CATALOG;

    fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse(text, Path::new("/Users/me"), &all_category_ids(CATALOG))
    }

    #[test]
    fn parses_empty_comments_and_full_config() {
        assert_eq!(parse("\n# comment\n").unwrap(), Config::default());

        let text = "\u{feff}# cmac config
projects = [
  \"~/Projects\", # workspace
  '/Volumes/T7SHIELD/Code',
  \"~/Projects\",
]
min_size = \"100MB\" # inline comment
older_than_days = 30
exclude_categories = [\"jetbrains-cache\", \"project-node-modules\"]
history_max_days = 90
history_max_runs = 100
";
        let cfg = parse(text).unwrap();
        assert_eq!(
            cfg.projects,
            vec![
                PathBuf::from("/Users/me/Projects"),
                PathBuf::from("/Volumes/T7SHIELD/Code"),
            ]
        );
        assert_eq!(cfg.min_size, Some(Size(100_000_000)));
        assert_eq!(cfg.older_than_days, Some(30));
        assert_eq!(
            cfg.exclude_categories,
            vec!["jetbrains-cache".to_string(), "project-node-modules".to_string()]
        );
        assert_eq!(cfg.history_max_days, Some(90));
        assert_eq!(cfg.history_max_runs, Some(100));
    }

    #[test]
    fn allows_empty_arrays_and_preserves_hash_inside_quotes() {
        let cfg = parse("projects = ['~/a#b']\nexclude_categories = []\n").unwrap();
        assert_eq!(cfg.projects, vec![PathBuf::from("/Users/me/a#b")]);
        assert!(cfg.exclude_categories.is_empty());
    }

    #[test]
    fn fails_closed_with_exact_line_numbers() {
        let cases = [
            ("[section]\nprojects = []", 1),
            ("unknown_key = 1", 1),
            ("older_than_days = 1\nolder_than_days = 2", 2),
            ("min_size = \"nope\"", 1),
            ("older_than_days = -5", 1),
            ("older_than_days = 3.5", 1),
            ("projects = [\"relative/path\"]", 1),
            ("projects = [\"~/a/../b\"]", 1),
            ("projects = [\"~/a/*\"]", 1),
            ("exclude_categories = [\"not-a-category\"]", 1),
            ("projects = [\n  \"~/a\"\n  \"~/b\"\n]", 3),
            ("projects = [\n  \"~/a\"", 1),
            ("min_size = \"100MB", 1),
            ("projects = \"~/Projects\"", 1),
            ("history_max_days = 0", 1),
            ("history_max_runs = 0", 1),
            ("history_max_days = -1", 1),
            ("history_max_runs = 10\nhistory_max_runs = 20", 2),
        ];
        for (text, expected_line) in cases {
            let err = parse(text).unwrap_err();
            assert_eq!(err.line, expected_line, "text={text:?}, err={err}");
        }
    }
}
