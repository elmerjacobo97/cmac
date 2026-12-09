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
- TODO: do not cross volumes / firmlinks when scanning `/` (Phase 2).
