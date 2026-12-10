# cmac

A command-line tool written in Rust to find out what is eating your Mac's disk space, clean it up safely and uninstall apps together with the files they leave behind. No GUI, no web interface: just a fast CLI with human-readable tables and a stable JSON output that scripts and AI agents can consume.

> **Status:** early development. `scan`, `stats` and `apps` are read-only. `clean`, `uninstall`, `dupes`, `large` and `agents` can change your disk, and they do nothing unless you pass `--apply`.

## Features

| Phase | Feature | Status |
|-------|---------|--------|
| 1 | `cmac scan`: disk usage analyzer (what takes the most space) | Done |
| 2 | `cmac stats`: reclaimable space by known category, with risk levels | Done |
| 3 | `cmac clean`: plan, then apply (moves to Trash, dry-run by default) | Done |
| 4 | `cmac apps` / `cmac uninstall`: app uninstaller that finds leftovers in `~/Library` | Done |
| 5 | `cmac dupes`, `cmac large`, `cmac agents`: duplicates, large/old files, launch agents | Done |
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

### `cmac apps`: installed apps and their footprint

```sh
cmac apps                          # biggest footprint (app + its data) first
cmac apps --sort last-used         # least recently active first
cmac apps --unused-days 90         # only apps not active for 90+ days
```

Lists apps in `/Applications` and `~/Applications` (plus one level of subfolders) with the size of the `.app`, the size of the data it keeps in `~/Library` (**DATA**) and when it was last active. **LAST ACTIVE** is the later of Spotlight's last-opened date (often missing) and the newest change to the app's data, so it is an estimate. Options: `--sort size|name|last-used`, `--unused-days <N>`, `--json`.

### `cmac uninstall`: remove an app and its leftovers

```sh
cmac uninstall notion                      # dry run: the app plus every file it left in ~/Library
cmac uninstall com.raycast.macos           # by bundle id
cmac uninstall ~/Applications/Foo.app      # by path
cmac uninstall notion --apply              # move them all to the Trash (asks first)
cmac uninstall notion --ids c-898b3e326c --apply   # only some items
cmac uninstall --orphans                   # data left by apps that are no longer installed
cmac uninstall --orphans --ids c-3e008b0566 --apply
```

Same flags as `clean`: `--ids`, `--apply`, `--permanent`, `-y/--yes`, `--json`, `-v`.

How leftovers are found: cmac reads the app's bundle id from `Contents/Info.plist` and looks at the **direct children** of `~/Library/{Application Support, Caches, Preferences, Preferences/ByHost, Containers, Group Containers, Logs, Saved Application State, HTTPStorages, WebKit, Cookies, LaunchAgents, Application Scripts}`:
- **By bundle id** (`safe`): `com.foo.app`, `com.foo.app.helper`, `com.foo.app.plist`, `com.foo.app.savedState`, `com.foo.app.binarycookies`, team-prefixed group containers (`ABCDE12345.com.foo.app.shared`), `group.com.foo.app`. The most specific bundle id wins, so `com.foo` never takes `com.foo.bar`'s files.
- **By app name** (`review`, only in Application Support, Caches and Logs): e.g. `Application Support/Notion`. Generic vendor names (`Google`, `Adobe`, `Microsoft`, ...) are never matched.
- **System-wide files** (`/Library/LaunchDaemons`, `/Library/PrivilegedHelperTools`, ...) are listed as skipped: they need admin rights and cmac does not remove them.

Safety:
- Apple apps (`com.apple.*`) are refused. The app must not be running (checked again right before removing).
- The `.app` is moved first; if that fails (for example an app installed by another user), its data is kept so the app keeps working.
- If two copies of the same app are installed, their shared data is kept.
- On apply, every leftover must still be a direct child of one of the folders above and still be named after the app.
- `--orphans` lists data named after a bundle id that no installed app accounts for (Apple, Homebrew and the vendors of installed apps are excluded). It may still belong to a command-line tool or an app installed elsewhere, so items are `review` and `--apply` requires `--ids`.
- Removed launch agents stay loaded until you log out.

### `cmac dupes`: duplicate files

```sh
cmac dupes ~/Downloads ~/Documents ~/Desktop       # dry run: groups, the kept copy and the extra copies
cmac dupes ~/Pictures --min-size 10MB
cmac dupes ~/Downloads --apply                     # move every extra copy to the Trash
cmac dupes ~/Downloads --ids c-d0c55e6368 --apply  # only some copies
```

Files are compared by size, then a BLAKE3 hash of their first and last 64 KiB, then a full BLAKE3 hash. Hardlinks are not duplicates. **One copy of each file is always kept**: the one outside Downloads/Trash, then the oldest, then the shortest path. Right before removing a copy, cmac re-hashes it and the kept copy; if the kept copy is gone or changed, nothing is removed. APFS copies made with Finder can share disk blocks, so the space actually freed can be smaller than shown. Options: `--min-size` (default 1MB) plus the usual `--ids`, `--apply`, `--permanent`, `-y`, `--json`, `-v`.

### `cmac large`: big and old files

```sh
cmac large ~ --min-size 1GB
cmac large ~/Movies /Volumes/Backup --older-than-days 365 --top 20
cmac large ~ --ids c-a2392109e7 --apply     # these are your files: --apply needs --ids
```

Options: `--min-size` (default 500MB), `--older-than-days N` (by modification time), `--top N` (default 50).

What `dupes` and `large` never look into: hidden folders (`.git`, `.cargo`, ...), `node_modules`, `~/Library`, `~/.Trash`, and macOS packages (`.app`, `.photoslibrary`, `.framework`, `.xcframework`, `.dSYM`, `.logicx`, `.pages`, ...), because removing a file inside one breaks it. Docker disk images (`Docker.raw`) are never listed. Searching `~/Library` or a system folder is refused.

### `cmac agents`: background jobs

```sh
cmac agents               # every launch agent/daemon, who installed it, and whether it can still run
cmac agents --apply       # move broken ones in ~/Library/LaunchAgents to the Trash
```

Lists `~/Library/LaunchAgents`, `/Library/LaunchAgents` and `/Library/LaunchDaemons` with label, program, whether it starts at login or is kept alive, whether it is loaded (your user's jobs), the owning app (matched by bundle id like `uninstall`; `homebrew.mxcl.*` is Homebrew) and a status:
- `ok`: the program exists.
- `broken`: the plist is empty or unreadable, has no program, or the program no longer exists.
- `unknown`: the program is on a volume that is not mounted, or the path is relative.

Only **broken jobs in `~/Library/LaunchAgents`** can be removed; system jobs need admin rights and are never touched. Each one is checked again right before removing it. Removed jobs that are loaded stay loaded until you log out.

## JSON output

Every command supports `--json`. The output carries a `schema_version` (currently `1`) and a `command` field; the shape only changes incompatibly when `schema_version` is bumped. Errors that did not stop the run (for example permission denied) are reported in `issues` with a `permission_denied` flag.

```sh
cmac stats --json | jq '.categories[] | {id, risk, bytes}'
cmac apps --json | jq '.apps[] | {name, bytes, leftover_bytes, last_active_unix}'
```

`dupes --json` adds a `groups` array (`keep`, `copies`, `wasted_bytes`) and `agents --json` an `agents` array (`status`, `reason`, `scope`, `owner`, `loaded`, ...); both keep the `clean` shape for `items`/`results`. `large --json` uses `command: "large"`.

`uninstall --json` has the same shape as `clean --json` (`command: "uninstall"`) plus an `app` object and a `running` flag; `uninstall --orphans --json` uses `command: "orphans"`.

## Architecture

A Cargo workspace using a hexagonal (ports and adapters) layout, so new frontends (MCP server, GUI) reuse the same logic:

```
crates/
  cmac-core         domain types, ports (traits), use cases, rules catalog, safety
  cmac-infra-macos  real adapters: std::fs, on-disk sizes, Trash, Info.plist, ps, Spotlight, BLAKE3, launchctl
  cmac-api          serde DTOs and the versioned JSON contract
  cmac-cli          the `cmac` binary (clap, tables, progress)
```

Dependencies point inward: `cmac-cli -> cmac-core::app -> cmac-core::domain`. `cmac-core` knows nothing about clap, terminals or the real file system, which makes use cases testable with an in-memory `FakeFileSystem`. See [docs/architecture.md](docs/architecture.md) for details.

### Safety

- `scan`, `stats` and `apps` are read-only. `clean`, `uninstall`, `dupes`, `large` and `agents` are dry runs unless `--apply` is given.
- All removal goes through one adapter (`cmac-infra-macos::MacTrasher`), reachable from core only via the `app::apply_*` use cases.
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
- `uninstall` does not remove system-wide files (they need admin rights), apps installed outside `/Applications` and `~/Applications`, or Apple apps. Apps whose `.app` is a symlink (Safari) are not listed.
- `dupes` cannot tell APFS clones apart from real copies, so "wasted" is an upper bound.
- Login items registered with Background Task Management (System Settings > General > Login Items) are not listed by `agents` (reading them needs admin rights).
- LAST ACTIVE is an estimate: Spotlight often has no last-opened date, and data can change while an app is not in use (background helpers).

## License

MIT
