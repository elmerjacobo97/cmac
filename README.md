# cmac

A command-line tool written in Rust to find out what is eating your Mac's disk space and, soon, to clean it up safely. No GUI, no web interface: just a fast CLI with human-readable tables and a stable JSON output that scripts and AI agents can consume.

> **Status:** early development. `scan` and `stats` are read-only. `clean` is the only command that changes your disk, and it does nothing unless you pass `--apply`.

## Features

| Phase | Feature | Status |
|-------|---------|--------|
| 1 | `cmac scan`: disk usage analyzer (what takes the most space) | Done |
| 2 | `cmac stats`: reclaimable space by known category, with risk levels | Done |
| 3 | `cmac clean`: plan, then apply (moves to Trash, dry-run by default) | Done |
| 4 | `cmac apps` / `cmac uninstall`: app uninstaller that finds leftovers in `~/Library` | Planned |
| 5 | Duplicates, large/old files, launch agents | Planned |
| 6 | Agent skill (`SKILL.md`) so an AI agent can decide what to clean, with your approval | Planned |
| 7 | MCP server and a visual frontend | Planned |

## Requirements

- macOS
- Rust 1.85+ (edition 2024). Developed with Rust 1.96.
- **Full Disk Access** for your terminal app, otherwise protected folders in `~/Library` cannot be read and sizes will be underreported. Grant it in *System Settings > Privacy & Security > Full Disk Access*, then restart the terminal. `cmac` tells you when it hits permission errors.

## Install

```sh
git clone <repo-url> clean-my-mac
cd clean-my-mac
cargo build --release
# binary: target/release/cmac
```

Optionally install it on your `PATH`:

```sh
cargo install --path crates/cmac-cli
```

## Usage

### `cmac scan`: what takes up space

```sh
cmac scan [PATH] [OPTIONS]
```

| Option | Description |
|--------|-------------|
| `PATH` | Folder to analyze (default: `.`) |
| `-d, --depth <N>` | Levels of the tree to show (default: 2). Sizes are always fully accumulated, even below the shown depth |
| `-t, --top <N>` | How many of the largest files to list (default: 10, `0` to hide) |
| `-a, --all` | Also show empty (0 B) entries |
| `-x, --one-file-system` | Do not cross into other volumes (like `du -x`) |
| `--json` | JSON output |

```sh
cmac scan ~/Library --depth 1
cmac scan ~ --top 20
cmac scan / -x --depth 1
```

Sizes are the **real size on disk** (allocated blocks), the same number `du` reports, shown in base 1000 like Finder. Hardlinks are counted once and symlinks are never followed.

### `cmac stats`: reclaimable space by category

```sh
cmac stats [OPTIONS]
```

| Option | Description |
|--------|-------------|
| `--projects <DIR>` | Also search this folder for project artifacts (repeatable) |
| `--min-size <SIZE>` | Hide categories smaller than this, e.g. `100MB`, `1.5GB` |
| `-v, --verbose` | List every path inside each category |
| `--json` | JSON output |

```sh
cmac stats
cmac stats --projects ~/Projects --min-size 500MB
cmac stats --json
```

Example output (in a terminal it is colored: red/yellow/green by size, green/yellow by risk):

```
╭──────────┬────────────────┬──────────┬───────────────────────────┬────────────────╮
│     SIZE ┆ USAGE          ┆ RISK     ┆ CATEGORY                  ┆ ID             │
╞══════════╪════════════════╪══════════╪═══════════════════════════╪════════════════╡
│  13.3 GB ┆ ██████████████ ┆ ● review ┆ ~/.cache                  ┆ dot-cache      │
│   6.5 GB ┆ ███████░░░░░░░ ┆ ● safe   ┆ App caches                ┆ user-caches    │
│   1.8 GB ┆ ██░░░░░░░░░░░░ ┆ ● review ┆ Downloads                 ┆ downloads      │
│          ┆                ┆          ┆ 6.0 MB older than 30 days ┆                │
╰──────────┴────────────────┴──────────┴───────────────────────────┴────────────────╯

╭───────────────────┬─────────╮
│ ● Safe to clean   ┆ 15.9 GB │
│ ● Needs review    ┆ 20.3 GB │
│ Total reclaimable ┆ 36.2 GB │
╰───────────────────┴─────────╯
```

Colors are disabled automatically when the output is piped or when `NO_COLOR` is set.

#### Risk levels

| Level | Meaning |
|-------|---------|
| `safe` | Regenerable data (caches, build output). Removing it only costs a slower next run. |
| `review` | May contain things you care about (Downloads, simulators, backups, Docker). A human decides. |
| `dangerous` | Never selected automatically. No category uses it yet. |

#### Known categories

App caches, logs, Xcode (DerivedData, device support, archives), iOS simulators, Homebrew, npm, pnpm, Bun, Cargo, Gradle, `~/.cache`, Trash, Downloads (with a count of files older than 30 days), iOS backups and Docker data.

With `--projects <DIR>` it also finds, inside your project folders:

| Artifact | Detected when |
|----------|---------------|
| `node_modules` | always |
| Rust `target/` | a `Cargo.toml` is next to it |
| `.next/` | a `package.json` is next to it |
| `.gradle/` | a `build.gradle(.kts)` or `settings.gradle(.kts)` is next to it |
| Python venv (`.venv`, `venv`) | it contains `pyvenv.cfg` |

Matched folders are not searched further, so nested `node_modules` are not double-counted. Nested locations such as `~/Library/Caches/Homebrew` are subtracted from their parent (`App caches`) so totals never overlap.

### `cmac clean`: plan, then apply

```sh
cmac clean [OPTIONS]            # dry run: shows the plan, changes nothing
cmac clean [OPTIONS] --apply    # moves the planned items to the Trash
```

| Option | Description |
|--------|-------------|
| `-c, --category <ID>` | Category to clean (ids from `cmac stats`). Repeatable. Default: every `safe` category |
| `--ids <ID,ID>` | Only these items, by id from a previous dry run |
| `--projects <DIR>` | Also look for project artifacts here (`node_modules`, `target/`, ...). Repeatable |
| `--older-than-days <N>` | For Downloads: only items not modified for N days (default 30) |
| `--apply` | Actually remove the items. Without it nothing is touched |
| `--permanent` | Delete for good instead of using the Trash (requires `--apply`) |
| `-y, --yes` | Skip the confirmation prompt (required when not in a terminal, and with `--json`) |
| `-v, --verbose` | List every item instead of the 15 biggest |
| `--json` | JSON output |

```sh
cmac clean                                        # plan for all safe categories
cmac clean --projects ~/Projects                  # include node_modules, target/, ...
cmac clean -c dot-cache                           # a `review` category must be named explicitly
cmac clean --ids c-b851ce68ff,c-74c3ae4e56 --apply
cmac clean -c trash --apply --permanent           # empty the Trash (permanent by nature)
```

How it works:
- **Plan, then apply.** The dry run lists items with stable ids (`c-` + a hash of the path). `--apply` re-plans against the live disk and only touches what still matches, so ids from an earlier dry run stay valid and a stale plan cannot hit anything new.
- **Items are the children of a location**, never the location itself: `~/Library/Caches` stays, each app's cache folder is one item you can drop. Project artifacts are removed whole.
- **Trash by default.** Items go to the Trash and the space is **not** freed until you empty it. cmac uses `NSFileManager`, which needs no extra permissions; Finder's "Put Back" may not be offered, but you can drag items out of the Trash. On external volumes the item goes to that volume's `.Trashes`.
- `review` categories are never included by default, only when you name them (`-c`) or pick their ids (`--ids`).
- **Never cleaned by cmac** (it points you to the right tool instead): Docker data (`docker system prune`), iOS simulators (`xcrun simctl delete unavailable`), iOS backups, Xcode archives.
- The Trash category can only be emptied with `--permanent`.
- Quit apps first: removing the cache of a running app can make it misbehave until restart.

## JSON output

Every command supports `--json`. The output carries a `schema_version` (currently `1`) and a `command` field; the shape only changes incompatibly when `schema_version` is bumped. Errors that did not stop the run (for example permission denied) are reported in `issues` with a `permission_denied` flag.

```sh
cmac stats --json | jq '.categories[] | {id, risk, bytes}'
```

## Architecture

A Cargo workspace using a hexagonal (ports and adapters) layout, so new frontends (MCP server, GUI) reuse the same logic:

```
crates/
  cmac-core         domain types, ports (traits), use cases, rules catalog, safety
  cmac-infra-macos  real adapters: std::fs, on-disk sizes, mtimes
  cmac-api          serde DTOs and the versioned JSON contract
  cmac-cli          the `cmac` binary (clap, tables, progress)
```

Dependencies point inward: `cmac-cli -> cmac-core::app -> cmac-core::domain`. `cmac-core` knows nothing about clap, terminals or the real file system, which makes use cases testable with an in-memory `FakeFileSystem`. See [docs/architecture.md](docs/architecture.md) for details.

### Safety

- `scan` and `stats` are read-only. `clean` is a dry run unless `--apply` is given.
- All removal goes through one adapter (`cmac-infra-macos::MacTrasher`), reachable from core only via `app::apply_clean`.
- Before touching each item, `apply_clean` re-checks the live disk and refuses anything that: is a protected path (`/System`, `/Applications`, `~`, `~/Library`, `~/Documents`, `~/.ssh`, ...), is not strictly inside your home or a `--projects` folder (no `..` traversal, no `/Users/me2` prefix tricks), is a category location itself, changed type since the plan, or is a mount point.
- Symlinks are never followed: a symlinked location is skipped, a symlink inside a tree is removed as a link, and permanent deletion never reaches a link's target (tested).
- Permanent deletion needs `--apply --permanent`, plus typing `delete` in a terminal (or `--yes`).

## Development

```sh
cargo build --workspace
cargo test --workspace
cargo run -p cmac-cli -- scan ~/Library/Caches --depth 1
```

Conventions: code, comments and CLI output are in English. Use cases return data and never print. The catalog (`crates/cmac-core/src/rules/catalog.rs`) is plain data: to add a category, add a `Rule` with a unique kebab-case `id`, a risk level, a hint and home-relative locations.

## Known limitations

- `scan /` skips `/System/Volumes` to avoid counting the Data volume twice (APFS firmlinks); the total can differ a few percent from `df` because of snapshots and unreadable paths.
- `cmac clean --apply` cannot be undone with Finder's "Put Back" (see above); items stay recoverable in the Trash until you empty it.
- `--projects` over very large trees can take a while (about 30 s for ~140 GB of projects).
- Generic `build/` and `dist/` folders are not detected yet (too many false positives).
- The age of Downloads files uses modification time, which can understate how old a download is if it was moved or edited.

## License

MIT
