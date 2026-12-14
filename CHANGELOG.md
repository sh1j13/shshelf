# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-15

First public release.

### Added

- Three-pane TUI (list / preview / metadata) with `h` `l` focus switching.
- Scans the project `scripts/` tree, user-owned `$PATH` directories, and
  top-level `export` / `alias` definitions from shell rc files.
- Per-entry notes, tags, favorites, custom launch commands and environment
  variables, persisted under `.shshelf/store.json`.
- Auto-extracted default note from a script's leading `#` comment.
- Script health checks: missing execute bit, missing shebang interpreter,
  and missing commands declared with `# deps: …`.
- `X` fixes the execute bit in place (still bounded by `Guard`).
- tmux-window and foreground runs; `R` runs with arguments, with history.
- Run records: timestamp, duration and exit code, with honest "running" state
  for detached tmux runs.
- Fuzzy name search plus `@flag` and `#tag` filters.
- Switchable environment profiles (`dev` / `prod`, …) that regenerate
  `.shshelf/env.sh` and are injected into runs.
- `--export-env --profile <NAME>` exports one profile without changing the
  saved selection.
- Trash: `D` moves a project script into `.shshelf/trash/`, `T` restores or
  purges it; entries older than 30 days are swept at startup.
- `.shshelf/bin/` link farm: one extension-less relative symlink per executable
  script, so only a single directory is added to `PATH`.
- `Guard`-enforced write boundary: no file outside the project is ever written,
  including lexical normalization against `..` escapes in relative paths.

### Notes

- Shell rc files are parsed read-only. `shshelf` never edits `~/.zshrc`,
  `~/.bashrc`, or any file outside the project.
