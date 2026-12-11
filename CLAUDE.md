# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`cmac` is a terminal-only macOS disk cleaner written in Rust (Cargo workspace, edition 2024, `unsafe_code = "forbid"`). The binary is built from `crates/cmac-cli`; the crate is named `cmac-cli` and the binary `cmac`.

## Commands

```sh
cargo build                                   # debug build -> target/debug/cmac
cargo run -p cmac-cli -- stats --json         # run any subcommand
cargo test --workspace                        # all tests (CI adds --locked)
cargo test -p cmac-core dupes                 # tests in one crate whose name contains "dupes"
cargo test -p cmac-core app::apps::tests::orphans_apply -- --exact   # a single test
cargo clippy --workspace --all-targets        # CI runs this; 5 old style warnings are known and tolerated
```

Try changes against the real disk with dry runs only (no `--apply`). If you have to apply, use a throwaway fixture: a fake `.app` or a scratch folder. Afterwards, clean those items out of `~/.Trash`. Note that `~/.cargo/bin/cmac` may be a stale install that shadows the binary you just built.

## Architecture (hexagonal)

- `cmac-core`: all logic. It must not depend on clap, indicatif, serde or the infra crate.
  - `domain/`: pure types.
  - `rules/`: declarative data. This covers the cleanup `CATALOG` (category id, risk, hint, home-relative locations, `CleanPolicy`), app leftover locations, and walker skip lists. New categories and locations are data changes here.
  - `ports/`: the traits `FileSystem`, `Trasher`, `AppInspector`, `ContentHasher`, `LaunchInspector`, `HistoryLog`, `PackageInspector`, `PackageRemover`, `SystemInspector`, `Maintenance`, `Restorer` and `ProgressSink`.
  - `app/`: use cases (scan, stats, clean, apps/uninstall/orphans, dupes, large, agents, tools, status, prune, undo, explore).
  - `safety.rs`: `is_protected`.
  - `testing.rs`: fakes for every port. Use-case tests use them and never touch the real disk.
- `cmac-infra-macos`: the real adapters (std::fs with `st_blocks*512` sizes, Trash, `plist` crate, `ps`, `lsof`, `mdls`, `launchctl`, BLAKE3). Its tests do touch a real temp disk.
- `cmac-api`: serde DTOs plus `SCHEMA_VERSION`. This is the single JSON contract shared by the CLI `--json`, the agent skill, and future MCP and GUI frontends. Changing a DTO shape means updating `skills/cmac/references/json.md`.
- `cmac-cli`: clap definitions (`cli.rs`), dispatch (`main.rs`), one handler file per command (`commands/`, shared wiring in its `mod.rs`), terminal output (`render/`), confirmation (`confirm.rs`), the full-screen `-i` picker and folder explorer (`picker/`), and the embedded skill (`skill.rs`).

A new frontend is a new `crates/cmac-<x>` that depends on core, infra and api and calls `cmac_core::app::*`.

### Removal model (applies to every command that deletes)

1. **Plan, then apply.** Each command has a `plan_*` use case that only reads and returns a `CleanPlan` of `PlanItem`s, and an `apply_*` use case that returns a `CleanReport`. Only the apply functions call the `Trasher` port, plus `apply_tool` the `PackageRemover` port and `apply_prune` the `Maintenance` port (a package manager's uninstall and other programs' own cleanups, the two removals that are not recoverable from the Trash).
2. **No plan file is stored.** Item ids are deterministic: `c-` plus 10 hex chars of FNV-1a(path). Apply re-plans against the live disk, filters by `--ids`, and re-validates every item. The shared checks live in `app/guard.rs` (`check_live`: exists, same kind, not a mount point; `dispose`). Each use case adds its own checks, for example: the app is not running and keeps the same bundle id; a duplicate's kept copy is re-hashed; an agent's plist is re-read; `clean` skips items in use (`app/live.rs`: open files via `lsof`, or the owning app running), and an unknown answer counts as in use.
3. **Safety lives in core, never in a frontend.** Every removing command also loads the user's ignore list (`~/.config/cmac/ignore`), filters its plan and wraps the `Trasher` in `Guarded` (`app/ignore.rs`); a new command or frontend must do all three. Removed items go to the Trash by default, `--permanent` is opt-in, and permanent deletion never follows symlinks. `Trasher::trash` returns where the item landed; the history keeps it with the file's inode so `app/undo.rs` can put exactly that file back, never over an existing path.
4. **The CLI shares one flow.** Every removing subcommand flattens the shared `ApplyArgs` (`--ids --apply --interactive --permanent --yes --json --verbose`) and goes through `run_flow` in `commands/flow.rs`, which also records the result with `record_history` (any new frontend must do the same). `uninstall --orphans`, `installer` and `large` refuse `--apply` without `--ids`. A new removing command also supports `-i` (`commands/pick.rs`), which only narrows the plan before `run_flow`.

### Things that need several files to understand

- Uninstall and orphan matching (`app/apps/matching.rs`) does the following:
  - Strips `.plist`/`.savedState`/`.binarycookies`, a 10-char team-id prefix, and `group.`/`groups.`/`systemgroup.`.
  - A name "claims" an app if it equals the bundle id or is the bundle id followed by `.`. The most specific installed bundle id wins.
  - Name-based matching only happens in locations flagged `by_name` in `rules/apps.rs`.
  - `agents.rs` reuses the same helpers (`claims`, `vendor`) to find an owner.
- `app/walk.rs` is the shared walker for `dupes` and `large`. `validate_roots` and `reachable()` are also used at apply time, to re-check that an item is somewhere the walk would go.
- Two sizes: `FsEntry.len` is the apparent size, used to compare duplicates; disk size is allocated blocks, used everywhere else and matching `du`.
- `docs/architecture.md` has per-phase design notes. Add to it when you add a phase.

## Agent skill and distribution

- `skills/cmac/SKILL.md` and `references/json.md` are embedded with `include_str!`. `cmac skill install` writes them to `~/.claude/skills/cmac` (`--dir` overrides). The skill can also be installed with `npx skills add elmerjacobo97/cmac`. The repo is also a Claude Code plugin (`.claude-plugin/`, checked with `claude plugin validate .`); it has no `version` on purpose, so users follow `main`. `llms.txt` points agents at the same docs. If the skill or `llms.txt` mentions a command or flag, that command or flag must exist.
- Releases happen on a `v*` tag; see `docs/releasing.md`. The tag must match the workspace `version`. CI builds `aarch64-` and `x86_64-apple-darwin` tarballs plus `SHA256SUMS`.
  - `install.sh` is the curl installer. It verifies checksums and never uses sudo.
  - The Homebrew tap (`elmerjacobo97/homebrew-tap`) is updated by hand with `scripts/update-formula.sh`.
  - The formula template must stay clean under `brew audit --strict`: use `if Hardware::CPU.arm?` and no `version` line.

## Conventions

- One responsibility per file. When a file starts mixing them, turn it into a folder (`mod.rs` holds what the parts share) rather than splitting by line count. Large test modules go in a sibling `tests.rs`.
- Code, comments, docs and CLI output are in English.
- Commit only when asked. Release tags, and pushes to this repo or the tap, are public.
- Never put the maintainer's personal email in tracked files.
