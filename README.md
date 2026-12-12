<div align="center">
  <h1>cmac</h1>
  <p><b>See what is eating your Mac's disk, clean it safely, and uninstall apps with every file they leave behind. A fast, free, open-source CLI written in Rust.</b></p>
  <a href="https://github.com/elmerjacobo97/cmac/stargazers"><img src="https://img.shields.io/github/stars/elmerjacobo97/cmac?style=flat-square" alt="Stars"></a>
  <a href="https://github.com/elmerjacobo97/cmac/releases"><img src="https://img.shields.io/github/v/release/elmerjacobo97/cmac?label=version&style=flat-square" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square" alt="License"></a>
  <a href="https://github.com/elmerjacobo97/cmac/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/elmerjacobo97/cmac/ci.yml?branch=main&label=CI&style=flat-square" alt="CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS-lightgrey?style=flat-square&logo=apple" alt="macOS">
</div>

<br>

> 💡 Nothing is ever removed without `--apply`, and removed items go to the Trash. Every command also speaks `--json`, and cmac ships an **AI agent skill** so your agent can find what to clean and ask you before touching anything.

## Features

- **Disk analyzer**: what takes the most space in any folder, sized like `du` (real blocks on disk, hardlinks counted once)
- **Reclaimable space by category**: caches, logs, Xcode, Homebrew, npm, Cargo, Gradle, `node_modules`, `target/`… each with a risk level and advice
- **Safe cleaning**: plan first, then apply exactly what you approved; dry run and Trash by default
- **App uninstaller**: removes the `.app` plus its files in `~/Library` (caches, preferences, containers, group containers, saved state, cookies, launch agents…), and finds data left by apps you already deleted
- **Undo**: puts back what cmac moved to the Trash, without overwriting anything
- **Duplicate finder**: identical files by size and BLAKE3 hash; one copy is always kept and re-verified before the others go
- **Large and old files**: the biggest files in the folders you choose, optionally untouched for months
- **Background jobs**: every launch agent and daemon, who installed it, whether it is loaded, and which ones are broken
- **Agent-ready**: stable JSON output and a skill (`cmac skill install` or `npx skills add elmerjacobo97/cmac`) that teaches an AI agent the safe workflow

## Quick Start

**Install with Homebrew**

```bash
brew install elmerjacobo97/tap/cmac
```

**Or with the install script**

```bash
curl -fsSL https://raw.githubusercontent.com/elmerjacobo97/cmac/main/install.sh | bash
```

<details>
<summary><strong>Other install options</strong></summary>

```bash
# A specific version, a custom folder, and the agent skill in one go
curl -fsSL https://raw.githubusercontent.com/elmerjacobo97/cmac/main/install.sh | bash -s -- --version v0.1.1 --prefix "$HOME/.local/bin" --with-skill

# With Cargo (Rust 1.85+)
cargo install --git https://github.com/elmerjacobo97/cmac cmac-cli

# From source
git clone https://github.com/elmerjacobo97/cmac && cd cmac
cargo build --release   # binary at target/release/cmac
```

The script downloads a prebuilt binary for your Mac (Apple Silicon or Intel), checks its SHA-256 checksum, and installs it to `/usr/local/bin` if writable, otherwise `~/.local/bin`. It never runs `sudo` by itself.

</details>

**Tab completion** (zsh; Homebrew sets it up for you)

```bash
echo 'source <(cmac completion zsh)' >> ~/.zshrc   # needs compinit, as set up by Oh My Zsh and most configs
```

`cmac completion bash` and `cmac completion fish` work too.

**Run**

```bash
cmac                                # Open the tabbed TUI dashboard (`cmac ui`)
cmac stats                          # Reclaimable space by category and risk
cmac scan ~ --depth 1               # What takes up space in a folder
cmac scan ~ -i                      # Explore on screen and mark what to trash
cmac clean                          # Plan cleaning every safe category (changes nothing)
cmac clean --apply                  # ...and move it to the Trash, after confirming
cmac apps                           # Installed apps by size, with their data and last use
cmac uninstall slack                # The app plus every file it left in ~/Library
cmac uninstall -i                   # Pick apps and files on screen
cmac clean -i                       # Tick what to clean on screen
cmac uninstall --orphans            # Data of apps you already deleted
cmac dupes ~/Downloads ~/Documents  # Duplicate files (one copy always kept)
cmac large ~ --min-size 1GB         # The biggest files
cmac agents                         # Background launch agents, broken ones flagged
cmac tools                          # Command-line tools: who installed them and what they take
cmac status                         # Disk, available/purgeable space, memory, CPU and uptime
cmac prune                          # What package managers, Homebrew and macOS can clean up
cmac undo                           # What can be put back from the Trash (--apply does it)
cmac doctor                         # Check Full Disk Access, config files and macOS tools
cmac ignore list                    # Manage ~/.config/cmac/ignore safely
cmac skill install                  # Teach your AI agent to use cmac safely
```

Every command takes `--json`. Removing commands are dry runs until you add `--apply`; pick items with `--ids` from the dry run.

> **Full Disk Access.** Give your terminal Full Disk Access (System Settings › Privacy & Security › Full Disk Access) so cmac can read all of `~/Library`. Without it, sizes are underreported and cmac tells you so — run `cmac doctor` to check which protected folders are readable.

## Safety

- **Dry run by default.** `clean`, `uninstall`, `tools`, `prune`, `installer`, `dupes`, `large` and `agents` only show a plan unless you pass `--apply`. `scan` (without `-i`), `stats` and `apps` never change anything.
- **Trash by default.** Items are moved to the Trash (recoverable). `--permanent` deletes for good and asks you to type `delete`. Two exceptions, which do not use the Trash: `cmac tools` removes package-manager installs with their manager, and `cmac prune` runs other programs' own cleanups.
- **Plan, then apply.** Item ids are stable. `--apply` re-plans against the live disk, only touches items that still match, and re-validates each one right before acting.
- **Protected paths.** `/System`, `/usr`, `/Library`, `/Applications`, your home folder, `~/Library`, `~/Documents`, `~/.ssh` and friends are never removed. Items must sit strictly inside the allowed folders; `..` tricks and look-alike paths are rejected.
- **Nothing in use is touched.** `clean` skips any item a running process has a file open in (checked with `lsof`), and any `~/Library/Caches` folder whose app is running. If cmac cannot tell, it skips. The check runs again right before removal. The plan sums these up in one line; `-v` lists each one.
- **Symlinks are never followed.** A link is removed as a link; its target is never touched (tested).
- **Things cmac will not do**: Docker data (`docker system prune`), iOS simulators (`xcrun simctl delete unavailable`), iOS backups, Xcode archives, system files, Apple apps. It points you to the right tool instead.
- **Your files need your pick.** Installer files, large files and orphaned app data require `--ids`. `review` categories (Downloads, `~/.cache`…) are only included when you name them.
- **Non-interactive use is explicit.** Outside a terminal, and with `--json`, `--apply` also needs `--yes`.
- **Your ignore list.** Paths in `~/.config/cmac/ignore` are never removed (see below).
- **Everything removed is recorded.** `cmac history` shows what, when and how, and `cmac undo` puts back what went to the Trash.
- Removal goes through two small adapters (the Trash, and the package managers' own uninstall); the rest of the code cannot delete anything.

### Pick on screen

Add `-i` to `clean`, `uninstall`, `tools`, `installer`, `dupes`, `large` or `agents` to choose from a full-screen list instead of copying ids:

```text
 Select what to clean  1/3 selected · 2.0 MB
 ➤ ● ~/Library/Caches/com.example.a     2.0 MB   safe    App caches
   ○ ~/.cache/m                       700.4 KB   review  ~/.cache
   ○ ~/Library/Logs/x                 503.8 KB   safe    Logs
```

Space ticks, `a` ticks every visible `safe` item, `/` searches, `s` sorts, `o` reverses, `f` reveals in Finder, `i` adds to `~/.config/cmac/ignore`, Enter continues and `q` leaves without changing anything. Nothing starts ticked (except the `safe` files of an app you chose to uninstall). What you tick is listed again and confirmed before it goes to the Trash. `clean -i` also offers the `review` categories.

Running `cmac` in a terminal with no subcommand (or `cmac ui`) opens the unified tabbed dashboard covering **Status**, **Clean**, **Scan**, **Apps**, **Tools** and **Undo** (`Tab` / `1`–`6` to switch tabs, `r` to refresh, `q` to quit). When piped outside a terminal, `cmac` prints help instead.

### Configuration (`~/.config/cmac/config.toml`)

Optional defaults so you do not have to repeat flags on every run (`stats`, `clean`, `status`, `ui`). CLI flags always take precedence over `config.toml`, and any syntax error or unknown category fails closed:

```toml
projects = ["~/Projects", "/Volumes/T7SHIELD/Projects"]
min_size = "100MB"
older_than_days = 30
exclude_categories = ["jetbrains-cache"]
history_max_days = 90
history_max_runs = 200
```

- `projects`: default project folders for `stats`, `clean` and `ui` (currently unmounted or missing folders are skipped with a note rather than failing).
- `min_size`: hides smaller categories in the `stats` table (`--json` remains complete).
- `older_than_days`: default age threshold for `clean` (Downloads still defaults to 30 when unset).
- `exclude_categories`: category ids omitted from `stats`, `status` `safe_bytes`, and implicit `clean` (passing `-c <id>` explicitly overrides it).
- `history_max_days` / `history_max_runs`: optional retention policy (`>= 1`) applied automatically after each `--apply` and used as defaults by `cmac history prune`.

### Ignore list

Put what cmac must never remove in `~/.config/cmac/ignore` (or manage it with `cmac ignore list | add <PATH> | remove <PATH> | check <PATH>`):

```text
# simulators I still need
~/Library/Developer/Xcode/DerivedData/MyApp-abc123
~/Downloads/installers
```

Paths are absolute or start with `~/`; wildcards are not supported. A listed path also protects everything inside it, and any folder that contains it. If the file cannot be read or has a line cmac does not understand, removing commands stop instead of running without it. It applies to `clean`, `uninstall`, `tools`, `installer`, `dupes`, `large` and `agents`; `stats` and `scan` still show the sizes.

## Features in Detail

The examples below are shortened. Sizes and items depend on your Mac.

### Explore on screen

`cmac scan <folder> -i` reads the folder once and lets you walk through it, biggest first.

| Key | Does |
|---|---|
| `↑` `↓` | move |
| `→` / `enter` | open the folder |
| `←` | go back |
| `/` | search inside the current folder (`enter` keeps filter, `esc` clears) |
| `s` / `o` | cycle sort (size, name, oldest) / reverse |
| `f` / `i` | reveal in Finder / add to `~/.config/cmac/ignore` |
| `space` | mark or unmark |
| `d` | review what is marked and confirm |
| `q` | leave without changing anything |

- You can mark your files and whole folders, including `node_modules` and `target/`.
- Rows with `⊘` cannot be marked, and say why: `~/Library`, anything hidden, the inside of apps, libraries and `node_modules`, system and main folders (`~/Documents` itself), anything outside your home and external disks, and your ignore list. You can still open them.
- What you mark goes to the Trash, never deleted for good, so `cmac undo` brings it back. Items in use are skipped.

### Stats

`cmac stats` measures every known category and tells you how safe it is to remove. Add `--projects ~/Code` to include build output and dependencies inside projects: `node_modules`, Rust `target/`, Swift `.build/`, Gradle and Flutter `build/`, `.next`, `.nuxt`, `.svelte-kit`, `.turbo`, `.angular` and Python virtualenvs, plus `dist/` and CocoaPods `Pods/` as `review`. Each one needs its project marker next to it (`Cargo.toml`, `pubspec.yaml`, …); `vendor/` folders and app bundles are never searched. With `clean --older-than-days N`, projects changed in the last N days are left alone.

```text
$ cmac stats
╭──────────┬────────────────┬──────────┬────────────────────┬────────────────╮
│     SIZE ┆ USAGE          ┆ RISK     ┆ CATEGORY           ┆ ID             │
╞══════════╪════════════════╪══════════╪════════════════════╪════════════════╡
│  12.4 GB ┆ ██████████████ ┆ ● review ┆ ~/.cache           ┆ dot-cache      │
│   6.4 GB ┆ ███████░░░░░░░ ┆ ● safe   ┆ Gradle cache       ┆ gradle-cache   │
│   3.5 GB ┆ ████░░░░░░░░░░ ┆ ● safe   ┆ App caches         ┆ user-caches    │
│ 412.6 MB ┆ █░░░░░░░░░░░░░ ┆ ● safe   ┆ Cargo cache        ┆ cargo-cache    │
│  42.3 MB ┆ █░░░░░░░░░░░░░ ┆ ● safe   ┆ Homebrew downloads ┆ homebrew-cache │
╰──────────┴────────────────┴──────────┴────────────────────┴────────────────╯
╭───────────────────┬─────────╮
│ ● Safe to clean   ┆ 10.4 GB │
│ ● Needs review    ┆ 18.5 GB │
│ Total reclaimable ┆ 28.8 GB │
╰───────────────────┴─────────╯
```

Categories cover app caches and logs, Xcode device support and simulators, editor caches (VS Code, Cursor, JetBrains), package managers (Homebrew, npm, pnpm, Bun, Yarn, Cargo, Gradle, Maven, NuGet, uv, pip, Poetry, mypy, Dart/Flutter, Conda, Go, SwiftPM, CocoaPods, Playwright), AI model downloads, Android emulators, Docker, iOS backups, diagnostic reports, Downloads and the Trash. Some are report-only: `cmac` shows their size and the right tool to clean them.

`safe` regenerates on its own (caches, logs, build output). `review` may hold files you care about (Downloads, model downloads in `~/.cache`, the pnpm store).

### Clean

`cmac clean` plans removing every `safe` category; name `review` categories with `-c`. Each item is a child of a category folder (one app's cache, one project's `node_modules`), never the folder itself.

```text
$ cmac clean
╭──────────┬───────┬────────┬──────────────╮
│     SIZE ┆ ITEMS ┆ RISK   ┆ CATEGORY     │
╞══════════╪═══════╪════════╪══════════════╡
│   6.4 GB ┆     6 ┆ ● safe ┆ Gradle cache │
│   3.5 GB ┆   104 ┆ ● safe ┆ App caches   │
│ 412.6 MB ┆     4 ┆ ● safe ┆ Cargo cache  │
╰──────────┴───────┴────────┴──────────────╯
╭──────────┬──────────────┬──────────────────────────────────╮
│     SIZE ┆ ID           ┆ ITEM                             │
╞══════════╪══════════════╪══════════════════════════════════╡
│   4.2 GB ┆ c-b851ce68ff ┆ ~/.gradle/caches/modules-2       │
│ 910.3 MB ┆ c-74c3ae4e56 ┆ ~/Library/Caches/com.spotify.cli │
╰──────────┴──────────────┴──────────────────────────────────╯
 Total: 10.3 GB in 114 items
 Dry run: nothing was changed. Re-run with --apply to move these items to the Trash.

$ cmac clean --ids c-b851ce68ff,c-74c3ae4e56 --apply
 ✔ Moved 2 items (5.1 GB) to the Trash. Empty the Trash to reclaim the space.
 Free space on this Mac: 12.6 GB (unchanged until you empty the Trash)
```

Options: `-c/--category ID`, `--projects DIR`, `--older-than-days N` (applies to every category and project folder; Downloads defaults to 30), `--ids`, `--apply`, `--permanent`, `-y/--yes`, `-v`, `--json`.

### Apps and Uninstall

`cmac apps` lists apps in `/Applications` and `~/Applications` with the size of the app, the data it keeps in `~/Library`, and when it was last active (Spotlight's last-opened date or the last change to its data). Use `--sort size|name|last-used` and `--unused-days 90`.

`cmac uninstall <name | bundle id | path>` finds the app's files by bundle id (including team-prefixed group containers, `.plist`, `.savedState`, `.binarycookies` and ByHost preferences) and, in Application Support, Caches and Logs, by app name.

```text
$ cmac uninstall raycast
 Raycast · version 2.15.1 · com.raycast.macos · /Applications/Raycast.app
╭──────────┬──────────────┬────────────────────────────────────────────────────────────────╮
│     SIZE ┆ ID           ┆ ITEM                                                           │
╞══════════╪══════════════╪════════════════════════════════════════════════════════════════╡
│ 278.8 MB ┆ c-70eee212d4 ┆ /Applications/Raycast.app                                      │
│ 540.2 MB ┆ c-d88f718ca4 ┆ ~/Library/Application Support/com.raycast.macos                │
│  12.3 MB ┆ c-2be6aa8cec ┆ ~/Library/Caches/com.raycast.macos                             │
│  69.6 KB ┆ c-92695879ed ┆ ~/Library/Preferences/com.raycast.macos.plist                  │
│  12.3 KB ┆ c-fcf83ba511 ┆ ~/Library/Group Containers/SY64MV22J9.com.raycast.macos.shared │
╰──────────┴──────────────┴────────────────────────────────────────────────────────────────╯
 Total: 837.0 MB in 12 items
```

- The app must be closed; Apple apps are refused.
- The `.app` goes first. If it cannot be moved (for example it belongs to another user), its data is kept so the app keeps working.
- System-wide files (`/Library/LaunchDaemons`, privileged helpers) are listed but never removed: they need admin rights.
- `cmac uninstall -i` opens a full-screen list: tick apps with space, then review the exact files of the ones you picked (`safe` ones come ticked, `review` ones do not), and confirm once. Apps that are running, from Apple or on your ignore list are shown but cannot be ticked. `/` searches, `s` sorts, `o` reverses, `q` leaves without changing anything. `cmac uninstall <app> -i` goes straight to that app's files.
- `cmac uninstall --orphans` lists data named after apps that are no longer installed. Command-line tools and apps installed elsewhere can look orphaned, so these are `review` items and `--apply` needs `--ids`.

### Prune

Some space is best freed by the program that owns it. `cmac prune` shows what there is to do and the exact command for each; with `--apply` it runs them after you type `prune`. **None of it goes to the Trash.**

```bash
cmac prune                                   # what there is to do (changes nothing)
cmac prune --apply                           # the `safe` tasks
cmac prune --ids docker-unused-images --apply
cmac prune -i                                # pick on screen
```

| Task | Runs |
|---|---|
| `docker-build-cache` | `docker builder prune -f` |
| `docker-dangling-images` | `docker image prune -f` |
| `docker-unused-images` (only by id) | `docker image prune -a -f` (images you built must be built again) |
| `pnpm-store` | `pnpm store prune` (the store used from the current folder) |
| `go-modules` (only by id) | `go clean -modcache` |
| `conda-packages` (only by id) | `conda clean --all --yes` |
| `uv-cache` | `uv cache prune` |
| `npm-cache` | `npm cache clean --force` |
| `simulators` | `xcrun simctl delete unavailable` |
| `homebrew` | `brew cleanup` |
| `brew-autoremove` | `brew autoremove` |
| `time-machine-snapshots` (only by id) | `tmutil thinlocalsnapshots / 100000000000 1` |

Docker containers and volumes are never touched, and a Docker host or builder on another machine is left alone. Local Time Machine snapshots are a `review` task because thinning removes local restore points.

### Command-line tools

`cmac tools` lists what Homebrew, `npm -g`, `uv tool`, `pipx` and `cargo install` installed, plus tools with their own installer (claude, codex, cursor-agent, opencode, bun), with their size and the config and history folders they keep in your home. Without a name it only reads. When an npm package is installed more than once, the note marks the copy that `runs` on your `PATH` and the Node version of the others.

```bash
cmac tools                 # biggest first
cmac tools --all           # also what was installed only as a dependency
cmac tools qwen-code       # what removing it would take (changes nothing)
cmac tools qwen-code --apply    # remove the program, keep its data
cmac tools -i              # pick tools, then what to remove of each
```

- A tool from a package manager is removed **by that manager** (`brew uninstall`, `npm uninstall -g`, …), and the plan shows the exact command. **It does not go to the Trash**: install it again to get it back. cmac asks you to type `uninstall`.
- A tool with its own installer has its files moved to the Trash.
- Data folders (settings, history, sessions, credentials) are kept unless you pass their id with `--ids` or tick them in `-i`; then they go to the Trash.
- Refused: tools something else needs, running tools, `node`, `git`, `python`, `npm`, `uv`, `pipx`, `fnm`, `rust` and cmac itself. A tool run as a script (many `npm` ones) may not be detected as running.

`npm -g` is checked for the `npm` on your PATH and for `~/.local`, `~/.npm-global`, Homebrew, `/usr/local` and your fnm or nvm versions; a package in two of them is listed twice (give its path to choose). Homebrew casks are left to `cmac apps`.

### Installers

`cmac installer` lists `.dmg`, `.pkg`, `.mpkg`, `.iso` and `.xip` files in `~/Downloads` and `~/Desktop` (or the folders you pass). Mounted or open ones are skipped. Removing needs `--ids`.

```bash
cmac installer                              # list them, with ids
cmac installer --ids c-1a2b3c4d5e --apply   # move the chosen ones to the Trash
```

### Duplicates

`cmac dupes <DIR>...` compares files by size, then a BLAKE3 hash of both ends, then a full hash. Hardlinks are not duplicates. By default the kept copy is outside Downloads/Trash, then the oldest, then the shortest path. `--keep oldest|newest|shortest` selects a different keeper rule; `--prefer DIR` prioritizes a folder within the searched roots.

```text
$ cmac dupes ~/Downloads ~/Documents
╭──────────┬──────────────┬───────────────────────────────────────╮
│   WASTED ┆ ID           ┆ FILES                                 │
╞══════════╪══════════════╪═══════════════════════════════════════╡
│ 450.0 MB ┆ 2 × 450.0 MB ┆ ✔ keep  ~/Documents/Installer.dmg     │
│          ┆ c-d0c55e6368 ┆ ✗ copy  ~/Documents/Installer (1).dmg │
╰──────────┴──────────────┴───────────────────────────────────────╯
 Total: 450.0 MB in 1 extra copies (1 groups). One copy of each file is always kept.
```

Right before removing a copy, cmac hashes it and the kept copy again; if the kept copy changed or disappeared, nothing is removed. APFS copies made with Finder may share disk blocks, so the real gain can be smaller.

To keep both paths while sharing APFS blocks, use `cmac dupes <DIR>... --clone --apply` (and `--yes` for non-interactive use). This only works when both files are on the same APFS volume. It replaces each duplicate with a copy-on-write clone of the kept file; the duplicate's metadata becomes the keeper's metadata, and `cmac undo` cannot reverse it. The dry run is `cmac dupes <DIR>... --clone`.

### Large files

`cmac large <DIR>... [--min-size 500MB] [--older-than-days N] [--top 50]` lists the biggest files. They are your files, so `--apply` requires `--ids`.

`dupes` and `large` never look inside hidden folders, `node_modules`, `~/Library`, the Trash or macOS packages (`.app`, `.photoslibrary`, `.framework`, `.logicx`, `.pages`…), because removing a file inside one breaks it. Docker disk images are never listed.

### History

Every `--apply` is recorded in `~/Library/Application Support/cmac/history.jsonl`, so you can check what was removed and when.

```text
$ cmac history
 5 min ago · clean · 2 moved to the Trash (1.4 GB)
   1.2 GB  ~/Library/Caches/Homebrew/downloads
   200 MB  ~/.npm/_cacache
```

- `-n` sets how many runs to show, `--verbose` lists every item, `--json` is available.
- Filter by command (`--command clean`, repeatable) or time (`--since 7d`, `24h`, `2w`, or `YYYY-MM-DD`).
- Keep the log tidy with `cmac history prune --older-than-days 90` or `cmac history prune --keep 50` (dry run by default; add `--apply` to rewrite atomically and drop any unreadable lines). Or set `history_max_days` / `history_max_runs` in `~/.config/cmac/config.toml` for automatic rotation.

### Undo

```bash
cmac undo                  # what the last cleanup left in the Trash
cmac undo --apply          # put it back, after confirming
cmac undo --runs 3         # the last three cleanups
cmac undo --ids c-… --apply   # only some items
```

- Only for items moved to the Trash by cmac 0.6.0 or later. Not for `--permanent`, `prune`, tools removed by a package manager, or after the Trash is emptied.
- Nothing is overwritten: if something is already at the original path (an app that rebuilt its cache), that item is skipped.
- cmac remembers which file went to the Trash, so a different file with the same name is never brought back.

### Launch agents

`cmac agents` lists `~/Library/LaunchAgents`, `/Library/LaunchAgents` and `/Library/LaunchDaemons`: what runs, whether it starts at login or is kept alive, whether it is loaded, which app installed it, and whether it can still run.

```text
$ cmac agents
╭──────────┬────────┬────────┬───────────────────────────┬─────────────────────────────┬────────────────────────────╮
│ STATUS   ┆ LOADED ┆ SCOPE  ┆ JOB                       ┆ OWNER                       ┆ PROGRAM                    │
╞══════════╪════════╪════════╪═══════════════════════════╪═════════════════════════════╪════════════════════════════╡
│ ● ok     ┆ yes    ┆ user   ┆ homebrew.mxcl.redis       ┆ Homebrew                    ┆ /opt/homebrew/bin/redis    │
│ ● broken ┆        ┆ user   ┆ com.google.keystone.agent ┆ Google Chrome (same vendor) ┆ empty plist                │
│ ● ok     ┆ yes    ┆ system ┆ us.zoom.updater           ┆ zoom.us (same vendor)       ┆ /Applications/zoom.us.app… │
╰──────────┴────────┴────────┴───────────────────────────┴─────────────────────────────┴────────────────────────────╯
```

`cmac agents --apply` moves **broken** jobs in `~/Library/LaunchAgents` to the Trash (the program is gone or the plist is empty). System jobs are never touched. A program on an unplugged drive is `unknown`, not broken.

## AI Agent Skill

cmac ships a skill that teaches an AI agent (Claude Code and other agents that read `SKILL.md`) how to use it: look with `--json`, summarize by risk, **ask you which items to remove**, apply only the approved ids, and report what was freed. It never deletes files directly and never uses `--permanent` unless you ask.

```bash
cmac skill install                       # ~/.claude/skills/cmac
cmac skill install --dir ~/.codex/skills # another agent's skills folder
cmac skill print                         # print SKILL.md (paste it into any agent)
```

Already using the [skills CLI](https://github.com/vercel-labs/skills)? It installs the same skill for several agents at once (Claude Code, Cursor, Codex and more):

```bash
npx skills add elmerjacobo97/cmac
```

In Claude Code you can also install it as a plugin, by typing:

```text
/plugin install cmac --marketplace elmerjacobo97/cmac
```

Use one way or the other, not both, or the skill is listed twice.

The skill only drives the `cmac` binary, so install cmac itself first (Homebrew or the script above). `cmac skill install` needs no Node and always matches your installed version.

Then ask your agent something like *"free up space on my Mac"* or *"uninstall Zoom completely"*. The skill source lives in [skills/cmac](skills/cmac).

<details>
<summary><strong>JSON output</strong></summary>

Every command prints one JSON object with `schema_version` (currently `1`) and `command`. Fields are only added within a version.

```bash
cmac stats --json | jq '.categories[] | {id, risk, bytes}'
cmac apps --json | jq '.apps[] | {name, bytes, leftover_bytes}'
cmac clean --json | jq '.items[] | {id, category, risk, path, bytes}'
```

Removing commands share one shape: `mode` (`dry-run`, `trash`, `permanent`, `clone-dry-run` or `clone`), `items[]`, `skipped[]`, `total_bytes`, and after `--apply`, `results[]` (`done`, `skipped` or `failed`, with a message) and `done_bytes`. `uninstall` adds `app` and `running`, `dupes` adds `groups`, `agents` adds `agents`. Full reference: [skills/cmac/references/json.md](skills/cmac/references/json.md).

</details>

## Architecture

A Cargo workspace with a hexagonal (ports and adapters) layout, so future frontends (an MCP server, a GUI) reuse the same logic:

```text
crates/
  cmac-core         domain, ports (traits), use cases, rules, safety. No I/O of its own.
  cmac-infra-macos  adapters: file system, Trash, Info.plist, ps, Spotlight, BLAKE3, launchctl
  cmac-api          the versioned JSON contract
  cmac-cli          the cmac binary
```

Use cases are tested against in-memory fakes (no real disk). See [docs/architecture.md](docs/architecture.md) and [docs/releasing.md](docs/releasing.md).

```bash
cargo test --workspace
cargo run -p cmac-cli -- stats
```

## Known Limitations

- Moving to the Trash does not free space until you empty it. cmac uses `NSFileManager`, which needs no extra permissions; Finder's "Put Back" may not be offered, but `cmac undo` or dragging them out of the Trash works.
- `scan /` skips `/System/Volumes` so the Data volume is not counted twice; totals can differ a few percent from `df` (snapshots, unreadable paths).
- `uninstall` does not remove system-wide files or apps outside `/Applications` and `~/Applications`. Apps whose `.app` is a symlink (Safari) are not listed.
- Login items registered in System Settings › General › Login Items are not listed by `agents` (reading them needs admin rights).
- "Last active" is an estimate; Spotlight often has no last-opened date.

## Support

- If cmac saved you some space, a ⭐ helps others find it.
- Found a bug, or a folder cmac should know about? [Open an issue](https://github.com/elmerjacobo97/cmac/issues).

## License

MIT. See [LICENSE](LICENSE). Security problems: see [SECURITY.md](SECURITY.md).
