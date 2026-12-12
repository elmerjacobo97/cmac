---
name: cmac
description: Find what is using disk space on a Mac and free it safely with the `cmac` CLI, always with the user's approval. Use when the user wants to free up space, clean their Mac, see what takes up the disk, clear caches or developer junk (Xcode, node_modules, Homebrew, npm, Cargo), uninstall an app with its leftovers, find duplicate or large files, or review background launch agents.
---

# cmac: disk cleanup on macOS, with the user in control

`cmac` analyzes disk usage and removes things **only through a plan the user approved**. Every command that removes something is a dry run unless given `--apply`, and items go to the Trash unless `--permanent` is passed. Your job: look, explain, propose, wait for approval, apply exactly what was approved, report.

Check it is installed with `cmac --version`. If not: `brew install elmerjacobo97/tap/cmac` or `curl -fsSL https://raw.githubusercontent.com/elmerjacobo97/cmac/main/install.sh | bash`.

## Hard rules

1. **Never remove anything without explicit approval** of the specific items (or of a clearly described batch of `safe` items). "Clean my Mac" is a request to look and propose, not approval to delete.
2. **Only remove through cmac** (`--apply`). Never `rm`, `mv`, `find -delete` or similar on the user's files.
3. **Never use `--permanent`** unless the user explicitly asks for permanent deletion. Never empty the Trash for them unless asked (`cmac clean -c trash --apply --permanent`).
4. **Always pass `--json`** and read the output; never parse the human tables. Never run `cmac` without a subcommand, `cmac ui`, or `-i`: those are interactive TUI screens for people (you may suggest `cmac`, `cmac clean -i`, `cmac uninstall -i` or `cmac scan ~ -i` to a user who wants to choose by hand).
5. **`review` items need item-by-item approval**: Downloads, `~/.cache`, name-matched app leftovers, orphans, duplicates, large files. `safe` items (caches, logs, build output) may be proposed as one batch.
6. **Removing a tool is not recoverable** when a package manager does it (`uninstall_commands` in the plan): approval is needed tool by tool, and say it does not go to the Trash. Its data folders (`tool-data`) hold history and credentials: ask about each one separately.
7. **`prune` is not recoverable.** It runs other programs' cleanups (`commands` in the plan). Say so, and get approval task by task; `docker-unused-images` can delete images the user built. Never run `docker system prune`, `docker volume prune` or similar yourself.
8. If an uninstall plan says `"running": true`, ask the user to quit the app first; cmac refuses anyway.
9. Do not work around a refusal (unknown id, protected path, app running, item in use). `clean` lists items that are in use under `skipped` (for example `"in use: Raycast has async.log open"`); tell the user which app to quit if they want that space back. Explain it to the user.
10. Never edit or delete `~/.config/cmac/ignore` (or call `cmac ignore add`/`remove`) unless the user explicitly asks to update their ignore list. Items skipped as `protected by your ignore list` stay. Read-only `cmac ignore list --json` and `cmac ignore check <path> --json` are fine.

## Workflow

### 1. Look (read-only)

| Question | Command |
|---|---|
| What is reclaimable, by category and risk? | `cmac stats --json` (add `--projects ~/Code` for node_modules, target/, …) |
| What takes up space in a folder? | `cmac scan <dir> --depth 2 --json` |
| Which apps are big or unused? | `cmac apps --json` (`--unused-days 90`) |
| What would uninstalling X remove? | `cmac uninstall <name or bundle id> --json` |
| Data of apps no longer installed? | `cmac uninstall --orphans --json` |
| Duplicate files? | `cmac dupes ~/Downloads ~/Documents ~/Desktop --json` |
| Big / old files? | `cmac large ~ --min-size 1GB --json` (`--older-than-days 365`) |
| Background jobs, broken ones? | `cmac agents --json` |
| How is the Mac doing (disk, memory, CPU, busiest processes)? | `cmac status --json` |
| Which command-line tools are installed, and how big? | `cmac tools --json` (`--all` adds dependencies; `copies` > 1 and `runs: false` marks a copy that does not answer on the `PATH`, which depends on this shell) |
| What can package managers, Homebrew or macOS clean up? | `cmac prune --json` (sizes are estimates, 0 = unknown, and overlap) |
| What would removing a tool take? | `cmac tools <name> --json` (if installed twice, add `--via`, or give `paths[0]` instead of the name) |
| Old installers (.dmg, .pkg)? | `cmac installer --json` |
| What did cmac remove before? | `cmac history --json` (`--command clean`, `--since 7d` or `YYYY-MM-DD`; `cmac history prune --older-than-days 90 --json` to preview log pruning) |
| What can be put back from the Trash? | `cmac undo --json` (`--runs 3` for older cleanups) |
| Are Full Disk Access, config and tools healthy? | `cmac doctor --json` |
| Which paths are protected in `~/.config/cmac/ignore`? | `cmac ignore list --json`, `cmac ignore check <path> --json` |

Start with `cmac stats --json` for a general "free up space" request. `scan`/`dupes`/`large` can take a while on big folders.

### 2. Plan (dry run)

Removing commands print a plan when run without `--apply`:

```sh
cmac clean --json                         # every `safe` category
cmac clean --older-than-days 30 --json    # only items older than 30 days (works on any category)
cmac clean -c downloads -c dot-cache --json   # `review` categories must be named
cmac clean --projects ~/Code --json       # include project build artifacts
cmac uninstall notion --json
cmac dupes ~/Downloads --json
cmac dupes ~/Downloads --keep newest --prefer ~/Downloads --json
```

Each plan item has an `id` (stable between runs), `category`, `risk`, `path` and `bytes`. Present a short summary to the user:

- Group by risk (`safe` first), biggest first, sizes human-readable (base 1000: 1 GB = 1,000,000,000 bytes).
- Show paths with `~` instead of the home folder; collapse long lists ("and 140 more cache folders, 2.1 GB").
- Quote the category `hint` from `cmac stats --json` when it matters (e.g. "pnpm store: prefer `pnpm store prune`").
- For duplicates show which copy is **kept** (`groups[].keep`) and which are removed.
- Mention that moving to the Trash does not free space until the Trash is emptied.

Then ask which items to remove.

### 3. Apply exactly what was approved

Re-run the **same command with the same scope flags**, plus `--ids`, `--apply`, `--yes`, `--json`:

```sh
cmac clean --ids c-1a2b3c4d5e,c-6f7a8b9c0d --apply --yes --json
cmac clean --projects ~/Code --ids c-… --apply --yes --json      # same --projects as the dry run
cmac uninstall notion --apply --yes --json                       # whole app + leftovers (if approved)
cmac uninstall notion --ids c-…,c-… --apply --yes --json         # only some items
cmac uninstall --orphans --ids c-… --apply --yes --json          # orphans always need --ids
cmac dupes ~/Downloads --ids c-… --apply --yes --json            # same folders as the dry run
cmac dupes ~/Downloads --ids c-… --clone --apply --yes --json    # APFS only; keeps paths, cannot be undone
cmac large ~ --ids c-… --apply --yes --json                      # large always needs --ids
cmac agents --apply --yes --json                                 # broken user agents only
cmac prune --ids docker-build-cache --apply --yes --json         # only the approved tasks
cmac tools qwen-code --apply --yes --json                        # program only; data is kept
cmac tools qwen-code --ids c-…,c-… --apply --yes --json          # only these (program, data)
```

`--apply` re-plans against the live disk and only acts on ids that still match, then re-validates every item (protected paths, still the same file, kept copy still identical, app not running…). Ids from a dry run made a while ago are fine; an id that no longer exists is an error, so run the dry run again.

### 4. Report

From the apply output: `done_bytes` and the count of `results` with `status: "done"`; list `skipped`/`failed` results with their `message`. Remind the user to empty the Trash to actually reclaim the space, and that removed launch agents stay loaded until logout.

### Undoing

If the user wants something back: `cmac undo --json` shows what the last cleanup left in the Trash. After they approve, `cmac undo --ids c-… --apply --yes --json`. Items that are `skipped` (already something there, Trash emptied) stay as they are; do not move files yourself. It does not undo `--permanent`, `prune` or a package manager's uninstall.

## Judgment guide

- **Safe to propose as a batch**: `user-caches`, `user-logs`, `xcode-derived-data`, `xcode-device-support`, `homebrew-cache`, `npm-cache`, `bun-cache`, `cargo-cache`, `gradle-cache`, `yarn-cache`, `nuget-cache`, `uv-cache`, `python-caches`, `swiftpm-cache`, `cocoapods-cache`, `playwright-cache`, `jetbrains-cache`, `editor-caches`, `simulator-caches`, project `node_modules` / `target/` / `.next` / `.gradle` / `project-mypy-cache` / Gradle, Flutter and Swift build output (offer `--older-than-days 30` to spare projects in active use). Mention to quit the apps whose caches are removed.
- **Ask item by item**: `downloads` (show the oldest/largest), `dot-cache` (may hold big model downloads), `pnpm-store`, `huggingface-models`, `maven-repository`, `dart-cache`, `xcode-test-devices`, `diagnostic-reports`, `project-python-venv`, `project-js-dist`, `project-cocoapods`, app leftovers matched by name, `orphan` (may belong to a CLI tool or an app installed elsewhere), `duplicate`, `large-file`, `installer`.
- **Never through cmac** (it refuses; give the hint instead): Docker data (`docker system prune`), iOS simulators (`xcrun simctl delete unavailable`), iOS backups, Xcode archives, LM Studio/Ollama models, Android emulators, Go modules (`go clean -modcache`), Conda packages (`conda clean --all`), system files, Apple apps.
- Big `DATA` in `cmac apps` for an app the user keeps usually means its cache: `cmac clean` handles caches without uninstalling.
- Permission errors in `issues` with `permission_denied: true` mean the terminal lacks Full Disk Access; sizes are underreported. Tell the user how to grant it (System Settings > Privacy & Security > Full Disk Access) instead of retrying.

See [references/json.md](references/json.md) for every JSON field.
