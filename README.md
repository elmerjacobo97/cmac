# cmac

A command-line tool written in Rust to find out what is eating your Mac's disk space and, soon, to clean it up safely. No GUI, no web interface: just a fast CLI with human-readable tables and a stable JSON output that scripts and AI agents can consume.

> **Status:** early development. Everything shipped so far is **read-only**: `cmac` never deletes or modifies anything yet.

## Features

| Phase | Feature | Status |
|-------|---------|--------|
| 1 | `cmac scan`: disk usage analyzer (what takes the most space) | Done |
| 2 | `cmac stats`: reclaimable space by known category, with risk levels | Done |
| 3 | `cmac clean`: plan, then apply (moves to Trash, dry-run by default) | Planned |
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

- Everything shipped so far is read-only.
- `cmac-core::safety::is_protected` lists paths that must never be removed (`/System`, `/Applications`, `~`, `~/Library`, `~/Documents`, `~/.ssh`, ...). A test ensures no catalog rule points at one. The upcoming cleaner will enforce it for every deletion, whichever frontend asks.
- The planned cleaner moves items to the Trash by default and does a dry run first; permanent deletion will require an explicit flag.

## Development

```sh
cargo build --workspace
cargo test --workspace
cargo run -p cmac-cli -- scan ~/Library/Caches --depth 1
```

Conventions: code, comments and CLI output are in English. Use cases return data and never print. The catalog (`crates/cmac-core/src/rules/catalog.rs`) is plain data: to add a category, add a `Rule` with a unique kebab-case `id`, a risk level, a hint and home-relative locations.

## Known limitations

- `scan /` skips `/System/Volumes` to avoid counting the Data volume twice (APFS firmlinks); the total can differ a few percent from `df` because of snapshots and unreadable paths.
- `--projects` over very large trees can take a while (about 30 s for ~140 GB of projects).
- Generic `build/` and `dist/` folders are not detected yet (too many false positives).
- The age of Downloads files uses modification time, which can understate how old a download is if it was moved or edited.

## License

MIT
