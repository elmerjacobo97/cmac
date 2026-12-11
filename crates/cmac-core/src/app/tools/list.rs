//! `cmac tools`. Reads only.

use rayon::prelude::*;
use std::path::{Component, Path, PathBuf};

use super::copies::mark_copies;
use crate::app::scan::{ScanOptions, scan};
use crate::domain::{NodeKind, Skipped, Tool, ToolsReport, Via};
use crate::ports::{FileSystem, Package, PackageInspector, ProgressSink};
use crate::rules::tools::{OWN_TOOLS, TOOL_DATA};

pub fn list_tools(
    fs: &dyn FileSystem,
    packages: &dyn PackageInspector,
    home: &Path,
    search: &[PathBuf],
    progress: &dyn ProgressSink,
) -> ToolsReport {
    let mut report = ToolsReport::default();
    let answers: Vec<_> = Via::MANAGERS.into_par_iter().map(|via| (via, packages.installed(via))).collect();

    let mut found: Vec<(Via, Package)> = Vec::new();
    for (via, answer) in answers {
        match answer {
            Ok(list) => found.extend(list.unwrap_or_default().into_iter().map(|p| (via, p))),
            Err(e) => report.skipped.push(Skipped { what: via.as_str().into(), reason: e.to_string() }),
        }
    }
    for own in OWN_TOOLS {
        let mut paths: Vec<PathBuf> = own.paths.iter().map(|p| home.join(p)).filter(|p| fs.stat(p).is_ok()).collect();
        if paths.first() == own.paths.first().map(|p| home.join(p)).as_ref() {
            for link in links_into(fs, &home.join(".local/bin"), &paths) {
                if !paths.contains(&link) {
                    paths.push(link);
                }
            }
            let package = Package { name: own.name.into(), paths, requested: true, ..Default::default() };
            found.push((Via::Own, package));
        }
    }

    report.tools = found
        .par_iter()
        .map(|(via, p)| {
            let data: Vec<PathBuf> = TOOL_DATA
                .iter()
                .filter(|d| d.names.contains(&p.name.as_str()))
                .flat_map(|d| d.paths.iter().map(|x| home.join(x)))
                .filter(|x| fs.stat(x).is_ok())
                .collect();
            let size = p.paths.iter().map(|x| size_of(fs, x, &[], progress)).sum();
            // A program installed inside its data folder is not counted twice.
            let data_size = data.iter().map(|x| size_of(fs, x, &p.paths, progress)).sum();
            Tool {
                name: p.name.clone(),
                via: *via,
                version: p.version.clone(),
                paths: p.paths.clone(),
                size,
                data,
                data_size,
                requested: p.requested,
                needed_by: needed_by(&found, *via, &p.name),
                prefix: p.prefix.clone(),
                copies: 1,
                runs: None,
            }
        })
        .collect();
    mark_copies(fs, search, &mut report.tools);
    report
        .tools
        .sort_by(|a, b| (b.size + b.data_size).cmp(&(a.size + a.data_size)).then_with(|| a.name.cmp(&b.name)));
    report
}

/// The commands in `bin` that point into one of `roots`: an installer may add more than
/// the one named after the tool, and they would be left broken.
fn links_into(fs: &dyn FileSystem, bin: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
    let Ok(listing) = fs.read_dir(bin) else { return Vec::new() };
    let mut links: Vec<PathBuf> = listing
        .entries
        .into_iter()
        .filter(|e| e.kind == NodeKind::Symlink)
        .filter(|e| {
            fs.read_link(&e.path).is_ok_and(|target| {
                let target = resolve(bin, &target);
                roots.iter().any(|r| target.starts_with(r))
            })
        })
        .map(|e| e.path)
        .collect();
    links.sort();
    links
}

/// `target` as seen from `dir`, with `.` and `..` worked out.
fn resolve(dir: &Path, target: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in dir.join(target).components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn needed_by(found: &[(Via, Package)], via: Via, name: &str) -> Vec<String> {
    let mut users: Vec<String> = found
        .iter()
        .filter(|(v, p)| *v == via && p.needs.iter().any(|n| n == name))
        .map(|(_, p)| p.name.clone())
        .collect();
    users.sort();
    users
}

fn size_of(fs: &dyn FileSystem, path: &Path, skip: &[PathBuf], progress: &dyn ProgressSink) -> u64 {
    let opts = ScanOptions { depth: 0, top_files: 0, skip_paths: skip.to_vec(), ..Default::default() };
    scan(fs, path, &opts, progress).map_or(0, |r| r.total_size)
}
