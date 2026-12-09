# cmac architecture

Cargo workspace using a hexagonal (ports & adapters) architecture.

```
frontends (cmac-cli, future cmac-mcp / cmac-gui)
      | use
      v
cmac-core::app  (use cases: scan, ...)  -->  cmac-core::domain (pure types)
      | depend on
      v
cmac-core::ports (traits: FileSystem, ProgressSink, ...)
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

- Not included yet: generic `build/` and `dist/` (too many false positives without per-ecosystem markers).
