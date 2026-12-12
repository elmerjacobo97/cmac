# cmac architecture

Cargo workspace using a hexagonal (ports & adapters) architecture.

```
frontends (cmac-cli, future cmac-mcp / cmac-gui)
      | use
      v
cmac-core::app  (use cases: scan, stats, clean, apps, ...)  -->  cmac-core::domain (pure types)
      | depend on
      v
cmac-core::ports (traits: FileSystem, Trasher, AppInspector, ContentHasher, LaunchInspector, ProgressSink)
      ^ implemented by
cmac-infra-macos (std::fs, st_blocks, Trash, plist, ...)

cmac-api: serde DTOs + SCHEMA_VERSION (single JSON contract for CLI/MCP/GUI/skill)
```

Rules:
- `cmac-core` does not depend on clap, indicatif, serde or infra.
- Use cases return data; progress goes out through `ProgressSink`.
- Cleaning is two steps (plan -> apply) and `safety` lives in core, never in a frontend.
- Use-case tests use `cmac_core::testing::FakeFileSystem` (no real disk).

## Adding a frontend
Create `crates/cmac-<x>`, depend on `cmac-core`, `cmac-infra-macos` and `cmac-api`, and call `cmac_core::app::*`.

## Phase 1 notes
- Size = `st_blocks * 512` (real size on disk). Matches `du -sk`.
- Hardlinks are counted once; symlinks are not followed.
- Permission errors are flagged (`permission_denied`) so the Full Disk Access hint only shows when relevant.
- Scanning `/`: APFS volume groups share one `st_dev`, so `--one-file-system` cannot detect the Data volume.
  `FIRMLINK_DUPLICATES` (`/System/Volumes`) is skipped instead so `/Users` etc. are not counted twice.

## Phase 2 notes
- `rules::CATALOG` is declarative data: category (id, risk, hint) + home-relative locations.
- `app::stats` reuses `app::scan` per location; nested locations (e.g. `Caches/Homebrew` in `Caches`) are subtracted from the parent.
- `--projects DIR` searches for node_modules, Rust `target/` (needs `Cargo.toml`), `.next`, project `.gradle`, and Python venvs (needs `pyvenv.cfg`); matches are not descended into.
- `safety::is_protected` is enforced by a catalog test now and by the cleaner in Phase 3.
## Phase 3 notes
- `app::plan_clean` is pure planning (no I/O besides reads); `app::apply_clean` is the only caller of the `Trasher` port.
- `PlanItem.id` = `c-` + 10 hex of FNV-1a(path). No plan file is stored: apply re-plans against the live disk and filters by id.
- `CleanPolicy` per rule: `Contents` (children are items), `Whole` (project artifacts), `Never` (hint only: Docker, simulators, iOS backups, Xcode archives).
- A child that is, or contains, another category's location is left to that category (e.g. `Caches/Homebrew` belongs to `homebrew-cache`).
- Downloads age uses the newest mtime in a subtree; unknown mtimes keep the item.
- Tests: `FakeTrasher` records calls; infra has real-disk tests proving permanent deletion never follows symlinks.


## Phase 4 notes
- `AppInspector` port: `read_bundle` (Info.plist via the `plist` crate, XML or binary), `running_executables` (`ps -axo comm=`), `last_used` (one batched `mdls` call). `FakeAppInspector` for tests.
- `rules::apps` is data: leftover locations (each a `Category`, `by_name` where folders may be named after the app), system locations (report only), generic names, app dirs.
- Matching (`app/apps/matching.rs`): strip `.plist`/`.savedState`/`.binarycookies`, a 10-char team prefix and `group.`/`groups.`/`systemgroup.`; claim when equal to the bundle id or followed by `.`; most specific installed bundle id wins; names only in `by_name` locations.
- Uninstall reuses `CleanPlan`/`PlanItem`/`CleanReport`, so rendering and the JSON shape are shared with `clean`. Bundle first; a failed bundle keeps the leftovers.
- `app/guard.rs` holds the live checks (exists, same kind, not a mount point) and the dispose step shared by all apply use cases.
- Apply re-validates the app record (still in an app dir, same bundle id, not Apple, not running) and each leftover (direct child of a known location, inside home, still named after the app).
- Orphans: bundle-id-shaped names no installed app or vendor accounts for; plain files only when `.plist`/`.binarycookies`; Apple namespaces (`com.apple`, `is.workflow`, `tvappservices`) and `homebrew.` excluded. The CLI requires `--ids` to apply.
- `last_active` = max(Spotlight last-opened, newest mtime of the app's leftover entries).

## Phase 5 notes
- New ports: `ContentHasher` (`hash_ends`, `hash_full`; `Blake3Hasher` refuses non-regular files) and `LaunchInspector` (`read_job` via the `plist` crate, `loaded_labels` via `launchctl list`). Fakes: `FakeHasher`, `FakeLaunchInspector`.
- `FsEntry.len` (apparent size) added: duplicates are compared by length, not allocated blocks.
- `app/walk.rs` is the shared walker for `dupes` and `large`: `validate_roots` (no system folders, `~/Library` or packages), skip rules from `rules::files`, and `reachable()` which apply uses to re-check that an item is somewhere the walk would go.
- `app/dupes.rs`: size -> ends hash -> full hash; hardlinks collapsed by `FileId`; default keeper rank = (in Downloads/Trash, unknown mtime, mtime, path length, path), with oldest/newest/shortest and preferred-folder options. Apply re-hashes item and keeper and refuses when the keeper is missing, changed, the same inode, or also being removed. Clone mode uses the macOS adapter to atomically replace duplicate contents with APFS clones while retaining each path.
- `app/large.rs`: filter by `disk_size` and mtime; ids are resolved before `--top` truncation. The CLI requires `--ids` to apply.
- `app/agents.rs`: status `ok`/`broken`/`unknown` (unmounted `/Volumes/<x>` is unknown, never broken); owner via the Phase 4 matching helpers (`claims`, `vendor`); only broken user agents become plan items, and apply re-reads the plist.
- All three reuse `CleanPlan`/`CleanReport`, `guard::{check_live, dispose}` and the CLI `run_flow`.

## Phase 6 notes
- The agent skill lives in `skills/cmac/` (`SKILL.md` + `references/json.md`) and is embedded in the binary with `include_str!` (`crates/cmac-cli/src/skill.rs`), so `cmac skill install|print` works for brew/curl installs. Install never overwrites a locally edited file without `--force`.
- Distribution: `release.yml` builds both macOS targets on tags, `install.sh` downloads + verifies checksums, `scripts/update-formula.sh` renders the tap formula from `packaging/homebrew/cmac.rb.tmpl`. See `docs/releasing.md`.

## In-use protection (after reviewing Mole)
- `AppInspector::open_files` (`lsof -nPw -Fcn -u <uid>`, ~0.25 s) returns each open file with its process name.
- `app/live.rs` (`Liveness`) probes once per plan and once per apply: an item is in use when any open file sits under it, or, for children of `~/Library/Caches`, when the app it is named after is running (bundle-id `claims` or the app name, never a generic name). A failed probe counts as in use.
- `plan_clean` moves such items to `skipped` after the `--ids` filter (an explicit id in use is skipped, not an unknown-id error); `apply_clean` checks again, so an app launched after the dry run still blocks its cache.

## History
- Port `HistoryLog` (`append`, `read`); `app::record_history` turns a `CleanReport` into entries (done and failed, not skipped) and `app::history` groups them into runs.
- `FileHistory` appends JSON lines to `~/Library/Application Support/cmac/history.jsonl` (not `~/Library/Logs`, which `clean` empties). Bad lines are counted, not fatal.
- The CLI records in `run_flow`; a new frontend must call `record_history` after its apply. A failed write is a warning. A run killed mid-apply is not recorded.

## Undo
- `Trasher::trash` returns `Trashed { path, id }` (from `NSFileManager`'s resulting URL, and the inode read before the move), carried by `Outcome::Done` into the history record. This replaced the `trash` crate, which drops the resulting URL.
- `app::plan_undo` takes the newest runs that still have that same file in the Trash; `apply_undo` re-checks and calls the `Restorer` port, whose adapter uses `moveItemAtURL` (fails if the target exists, unlike `rename`).
- Records without a Trash location (older versions) are never guessed by name. Undo is not itself recorded: whether an item can be restored is read from the disk.

## Explore (`scan -i`)
- The CLI scans every level once (`depth: usize::MAX`) and `picker/browser.rs` walks that tree; about 370 MB and 7 s for a 1.1 million file home.
- What may be marked is `app::removable` in core, which looks at every folder above the item, not only those below the scanned root. `plan_explore` / `apply_explore` apply it again, with the in-use check.
- It goes through `run_flow` as `scan`, always to the Trash.

## Ignore list
- `app/ignore.rs`: `IgnoreList::parse` (fail closed), `filter` / `filter_uninstall` (plan items move to `skipped`; a protected app bundle keeps all its data) and `Guarded`, a `Trasher` wrapper that refuses protected paths.
- Matching is by path components, case-insensitive, in both directions (inside a listed path, or containing it).
- A new frontend must load the list (`read_ignore_file`), filter every plan, and wrap its `Trasher` in `Guarded`.

## Catalog additions
- Package-manager, editor and AI-model folders are plain `CATALOG` data; those with their own cleanup tool are `CleanPolicy::Never`.
- `OWNED_BY_APP` maps editor folders in `~/Library/Application Support` to a bundle id so `Liveness` skips them while the editor runs.
- Browser caches need no category: they live in `~/Library/Caches` (`user-caches`).

## Installers
- `app/installer.rs` reuses the shared walker (extensions and default folders are data in `rules::files`) and `Liveness`: a mounted `.dmg` shows up as an open file.
- Flat `.pkg` files are listed; directory-style packages are never walked into or removed.

## More project artifacts
- `build/` is matched only for Flutter and Gradle (in JavaScript projects it often holds sources, e.g. Electron icons); `dist/` and `Pods/` are `review`.
- The search never enters `vendor/` or macOS packages: their folders are installed software.
- `clean --older-than-days` also applies to project artifacts (`projects::idle_since`): anything unreadable or undated counts as recent.

## Free space
- `volumes_of` (infra, `df -kP`) measures the volumes holding the plan's items before and after apply; the CLI prints it and `--json` adds `volumes`. No port: core has no logic that depends on it.

## Interactive picker
- `cmac-cli/src/picker/` (ratatui) only returns which rows were ticked. `-i` narrows the plan to them (`commands/pick.rs`; `uninstall_pick.rs` for apps) and goes through the same confirmation and `apply_*` as `--apply`. `Selection.every_risk` lets `clean -i` offer `review` categories.
- `uninstall_blocks` (core) tells a frontend up front which apps cannot be uninstalled; plan and apply still enforce it.

## Shared stores

Some caches keep file contents in one folder that sibling folders symlink into (`~/.cache/huggingface/hub/blobs`). Such a store (`SHARED_STORES` in `rules/catalog.rs`) is planned and removed only together with every folder that links into it. `apply_clean` removes stores last and re-checks against what actually left, so an unticked, ignored, in-use or failed folder keeps the store. Linking folders are listed even at 0 B, otherwise the store could never go.

## In-use summary

Without `-v` the CLI folds everything skipped as in use into one paragraph. `in_use_by` (next to the reasons in `app/live.rs`) names the owner, grouping `SYSTEM_PROCESSES` as macOS. JSON keeps every item.

## Command-line tools

`list_tools` asks each manager through the `PackageInspector` port (`cmac-infra-macos/src/packages/`, one parser per manager) and adds the tools of `rules/tools.rs` that have their own installer. A manager that fails is reported under `skipped`; one that is not installed is silent. `npm` is also asked about other known prefixes. An own installer takes every link in `~/.local/bin` that points into it. Sizes come from `scan`, and a program installed inside its data folder is counted once.

An npm package may be installed under several prefixes. `copies.rs` takes the commands each copy put in `<prefix>/bin` and marks the copy that wins on the `PATH` the frontend passed in (`runs`); when none is found, nothing is claimed.

Removing: `plan_tool` refuses blocked tools (`tool_blocks`: needed by another, base runtime, running, or unknown) and plans a `tool-package` item (or `tool-files` for own installers) plus `tool-data` items. `select_items` drops data unless picked by id. `apply_tool` removes the program first through the `PackageRemover` port, which runs the exact `Via::uninstall_command`; data is kept if the program stayed, if the folder holds a program that stays, or if another install uses it. History records package removals as permanent, and `run_flow` asks to type `uninstall`.

## Status

`status` reads the machine through the `SystemInspector` port (`cmac-infra-macos/src/system.rs`: `sysctl`, `memory_pressure`, `ps`, `pmset`, `df`, Foundation volume capacity) and reuses `stats` for what can be freed. Disk free blocks from `df` and macOS available capacity (which may include purgeable space) are reported separately. Anything unreadable is `None`. It changes nothing, and there is deliberately no memory "cleaning".

## Prune

`rules/prune.rs` lists the tasks: id, risk, exact command and what it removes from. `plan_prune` asks the `Maintenance` port what there is to do and drops a task if anything it touches is on the ignore list. `select_tasks` keeps `safe` ones unless ids are given; `apply_prune` looks again before each command and reports `Permanent`. The adapter refuses a Docker host or buildx builder that is not local, both when previewing and running. `run_flow` asks to type `prune`.

## Configuration, `ignore` CLI, universal `--older-than-days`, and `doctor`

- `app/config.rs` parses `~/.config/cmac/config.toml` (`projects`, `min_size`, `older_than_days`, `exclude_categories`) fail-closed in `cmac-core` with zero extra dependencies. Excluded categories stay in `stats_matching`'s `all_targets` skip set so nested directories never bleed into parent rules (`user-caches`), and explicit `-c <id>` in `clean` overrides `exclude_categories`.
- `app/ignore.rs` exposes `IgnoreEntry`, `matching_entry`, `add_ignore_entry` and `remove_ignore_entry` (comment-preserving, fail-closed on broken files), backed by atomic `write_ignore_file` in `cmac-infra-macos` for `cmac ignore list|add|remove|check` and the TUI `i` shortcut.
- `app/clean/plan.rs` applies `Selection.older_than_days.or(rule.old_after_days)` uniformly across catalog rules in parallel via Rayon (`newest_mtime < cutoff`, fail-safe when unknown).
- `app/doctor.rs` probes TCC/Full Disk Access folders (`~/.Trash`, Safari, Mail, iOS backups, `/Library/LaunchDaemons`) via `FileSystem`, validates `ignore`, `config.toml` and `history.jsonl`, and summarizes macOS/optional CLI tools.

## Unified Picker/Browser and Dashboard TUI

- `Node.modified` propagates newest child timestamps so `Browser` (`scan -i`) supports sorting by size, name or oldest (`s` / `o`) alongside `/` search, `f` Finder reveal and `i` ignore (`picker/actions.rs`: `RowActions`), matching `Picker`.
- `cmac` (in a TTY) / `cmac ui` mounts `tui/` (`Dashboard`), a 6-tab Ratatui workspace (`Status`, `Clean`, `Scan`, `Apps`, `Tools`, `Undo`) backed by lazy background worker threads (`mpsc` + `AtomicU64` progress), in-TUI confirmation modals (yes/no and typed `"uninstall"` for package-manager tools), `Guarded` trashers, and `record_history`.
