# cmac JSON reference (schema_version 1)

Every command prints one JSON object with `schema_version` (currently `1`) and `command`. Fields are only added within a schema version; an incompatible change bumps it. Sizes are bytes on disk (`bytes`, `*_bytes`). Paths are absolute.

## Read-only commands

**`scan`**: `root` (tree: `path`, `kind` dir|file|symlink|other, `bytes`, `children`), `total_bytes`, `files`, `dirs`, `largest_files[] {path, bytes}`, `issues[]`.

**`stats`**: `categories[] {id, name, description, risk, hint, bytes, files, old_bytes?, old_after_days?, paths[] {path, bytes}}`, `safe_bytes`, `review_bytes`, `issues[]`.

**`apps`**: `apps[] {name, bundle_id, version, path, bytes, leftover_bytes, last_used_unix, last_active_unix}`, `total_bytes`, `issues[]`. `last_used_unix` comes from Spotlight (often null); `last_active_unix` is the later of that and the newest change to the app's data (an estimate).

`issues[] {path, message, permission_denied}`: paths that could not be read. `permission_denied: true` usually means missing Full Disk Access.

## Plan / apply commands

`clean`, `uninstall`, `orphans` (`uninstall --orphans`), `dupes`, `large`, `agents` share one shape:

| Field | Meaning |
|---|---|
| `mode` | `dry-run`, `trash`, `permanent`, `clone-dry-run` or `clone` (`dupes --clone`) |
| `items[] {id, category, risk, path, bytes}` | What the plan would remove or replace (or tried to change when applied) |
| `skipped[] {what, reason}` | Things left out of the plan, with the reason (refused categories, unreadable folders, system files) |
| `total_bytes` | Sum of `items[].bytes` |
| `results[] {id, path, bytes, status, message}` | Only after `--apply`: `status` is `done`, `skipped` (re-validation refused it; `message` says why) or `failed` (the OS refused) |
| `done_bytes` | Bytes moved to the Trash or deleted; for APFS clones this is an upper-bound estimate because the result shares blocks with the keeper |

Extra fields:

- `uninstall`: `app {name, bundle_id, version, path, bytes, leftover_bytes, last_used_unix, last_active_unix}` and `running` (true = quit the app before applying). The first item (category `app-bundle`) is the `.app` itself.
- `dupes`: `groups[] {bytes, wasted_bytes, keep, copies[]}`. `keep` is never an item; `copies` are.
- `agents`: `agents[] {path, label, program, scope (user|system), loaded, run_at_load, keep_alive, status (ok|broken|unknown), reason, owner}`. Only broken `user` agents appear in `items`.

## Categories and risk

`risk` is `safe` (regenerates by itself) or `review` (may hold something the user cares about). Category ids:

- clean: `user-caches`, `user-logs`, `xcode-derived-data`, `xcode-device-support`, `homebrew-cache`, `npm-cache`, `pnpm-store`, `bun-cache`, `cargo-cache`, `gradle-cache`, `editor-caches`, `simulator-caches`, `uv-cache`, `python-caches`, `swiftpm-cache`, `cocoapods-cache`, `playwright-cache`, `jetbrains-cache`, `diagnostic-reports`, `yarn-cache`, `nuget-cache`, `dart-cache`, `maven-repository`, `huggingface-models`, `local-ai-models`, `android-emulators`, `go-modules`, `conda-packages`, `dot-cache`, `trash`, `downloads`; projects: `project-node-modules`, `project-rust-target`, `project-next-build`, `project-gradle`, `project-python-venv`, `project-mypy-cache`. Never cleaned (listed in `skipped` with a hint): `xcode-archives`, `simulators`, `ios-backups`, `docker-data`.
- uninstall: `app-bundle`, `app-support`, `app-caches`, `app-preferences`, `app-preferences-byhost`, `app-containers`, `app-group-containers`, `app-logs`, `app-saved-state`, `app-http-storage`, `app-webkit`, `app-cookies`, `app-launch-agents`, `app-scripts`, `app-name-match` (review).
- `orphan`, `duplicate`, `large-file` (review); `broken-agent` (safe).

## Errors

Refusals exit with a non-zero status and a one-line message on stderr starting with `Error:` (unknown id, unknown category, app running, `--apply` without `--yes` outside a terminal, `--ids` required, refused folder). No JSON is printed in that case.

## Free space after `--apply`

`volumes[]`: `mount`, `free_bytes_before`, `free_bytes_after` for each volume the items were on. After a Trash run they barely differ: the space comes back only when the Trash is emptied.

## `history --json`

`runs[]` (newest first): `at_unix`, `command` (`clean`, `uninstall`, `orphans`, `installer`, `dupes`, `large`, `agents`, `prune`, `tools`, `scan`), `mode` (`trash` or `permanent`), `done_bytes`, `items[]` with `path`, `category`, `bytes`, `status` (`done` or `failed`) and `message`. `unreadable` counts log records that could not be parsed. Skipped items are not recorded. Supports `--command <CMD>` (repeatable) and `--since <WHEN>` (`7d`, `24h`, `2w`, `YYYY-MM-DD`).

## `history prune --json`

`command` (`"history-prune"`), `mode` (`"dry_run"` or `"applied"`), `total_runs`, `total_entries`, `keep_runs`, `keep_entries`, `remove_runs`, `remove_entries`, `unreadable_dropped`, and `changed`. Uses `--older-than-days` / `--keep` (falling back to `history_max_days` / `history_max_runs` in `config.toml`). `--apply --json` requires `--yes`.

## `undo --json`

`dry_run`, `total_bytes`, `items[]` with `id`, `path` (where it goes back), `trash_path`, `category`, `bytes`, `removed_by` (the command) and `removed_at_unix`; `skipped[]` with `what` and `reason`; and after `--apply`, `results[]` with `id`, `path`, `status` (`done`, `skipped`, `failed`) and `message`. Without `--ids` it covers the newest `--runs` cleanups (default 1) that still have something in the Trash.

## `tools --json`

| Field | Meaning |
|---|---|
| `tools[].name`, `via`, `version` | `via` is `brew`, `npm`, `uv`, `pipx`, `cargo` or `own` (its own installer); `version` may be null |
| `tools[].paths`, `bytes` | Where the program is installed and its size |
| `tools[].data_paths`, `data_bytes` | Known config, history and cache folders. They may hold sessions and credentials |
| `tools[].requested` | false if installed only as a dependency (listed with `--all`) |
| `tools[].needed_by` | Installed Homebrew formulae that depend on it |
| `tools[].prefix` | npm only: a copy outside the default folder (the same package may be listed twice) |
| `tools[].copies`, `runs` | npm only: how many copies of the package are installed; with more than one, `runs` says whether its command on the `PATH` is this copy (null when unknown). A copy under another Node version is used after switching to it |
| `skipped[]` | Package managers that could not be asked |

`tools <name> --json` uses the shape of the other removing commands (`mode`, `items[]`, `skipped[]`, `results[]`) with `command: "tools"`. Item categories are `tool-package` (removed by its manager, not recoverable), `tool-files` and `tool-data`. `uninstall_commands[]` lists the commands that manager will run, or ran.

## `prune --json`

The shape of the other removing commands with `command: "prune"`. Item ids are the task names (`docker-build-cache`, `docker-dangling-images`, `docker-unused-images`, `pnpm-store`, `go-modules`, `conda-packages`, `uv-cache`, `npm-cache`, `simulators`, `homebrew`, `brew-autoremove`, `time-machine-snapshots`); only tasks with something to do are listed. `commands[]` is what each item runs, in the order of `items`. `bytes` is the program's own estimate (0 when it cannot say) and estimates overlap, so do not add them up. `path` is where it removes from. Nothing goes to the Trash. Without `--ids`, `--apply` runs the `safe` tasks only.

## `status --json`

Read-only. Any field is null when it could not be read.

| Field | Meaning |
|---|---|
| `disk.total_bytes`, `free_bytes` | Total space and real free blocks reported by `df` for the volume holding the home folder |
| `disk.available_bytes`, `purgeable_bytes` | macOS capacity for important usage (may include purgeable space); `purgeable_bytes` estimates the amount above `df` free space |
| `volumes[]` | Additional user-visible mounted volumes (external SSDs, USB drives): `name`, `mount`, `total_bytes`, `free_bytes`, `available_bytes`, `purgeable_bytes` |
| `memory.total_bytes`, `free_percent`, `swap_used_bytes` | As reported by macOS |
| `cpu.load_averages`, `cores` | 1, 5 and 15 minute load |
| `processes[]` | The busiest by CPU: `name`, `cpu_percent`, `memory_bytes` |
| `uptime_seconds` | Since the last boot |
| `battery.percent`, `state` | null on a Mac without a battery |
| `safe_bytes` | Size of the `safe` categories; `clean` skips what is in use, so it may free less |
| `trash_bytes` | null without permission to read the Trash |

## `doctor --json`

Read-only. `ok` (bool), `full_disk_access` (`granted` | `denied` | `unknown`), `terminal` (string or null), `checks[] {id, group, label, status (ok|warn|fail), detail, hint}`. `group` is `permissions`, `config` or `tools`.

## `ignore --json`

- `ignore list --json`: `action: "list"`, `file`, `entries[] {line, raw, path}`.
- `ignore add <path> --json` / `ignore remove <path> --json`: `action: "add" | "remove"`, `file`, `path`, `entry`, `changed` (bool), `removed` (count).
- `ignore check <path> --json`: `action: "check"`, `file`, `path`, `protected` (bool), `matched_entry {line, raw, path}` or null, `match_kind` (`exact` | `inside_protected` | `contains_protected` or null).
