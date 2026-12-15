# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

The Rust toolchain normally lives in the project-local `.toolchain/` (not on the system
`PATH`); `run.sh` injects it. Use `run.sh` for everyday work:

```bash
./run.sh              # build (if needed) and launch the TUI from target/release
./run.sh dev          # cargo run (debug) — use this while iterating
./run.sh test         # cargo test
./run.sh build        # cargo build --release
./run.sh clean        # cargo clean
./run.sh list         # non-TUI: scan and print entries + PATH status
./run.sh rc           # print parsed export/alias definitions
./run.sh export-env   # regenerate .shshelf/env.sh
```

`./run.sh test` passes no extra arguments through, so to run a single test (or
fmt/clippy, which `run.sh` does not wrap) activate the toolchain yourself:

```bash
export RUSTUP_HOME=$PWD/.toolchain/rustup CARGO_HOME=$PWD/.toolchain/cargo
export PATH=$PWD/.toolchain/cargo/bin:$PATH
cargo test fuzzy_score          # single test by name
cargo test model::tests         # one test module
cargo fmt --all
cargo clippy --all-targets -- -D warnings
```

CI (`.github/workflows/ci.yml`) requires all four to pass: `cargo fmt --all -- --check`,
clippy with `-D warnings`, `cargo test --all-targets`, `cargo build --release`.
Releases are cut by pushing a `v*` tag; `release.yml` cross-compiles musl (Linux) and
Apple targets and publishes archives plus `.sha256` files.

`.cargo/config.toml` points at the rsproxy mirror and is gitignored — never commit it.

## Architecture

A single binary crate (no `lib.rs`), `edition = "2024"`, Rust 1.85+. Dependencies are
deliberately few: `ratatui` 0.29 + `crossterm` 0.28 for the TUI, `serde`/`serde_json`
for state, `anyhow` for errors, `chrono`, and `unicode-width` pinned to exactly `0.2.0`
(ratatui's requirement — do not bump it).

The state flows in one direction:

```
scan → App.entries → App.filtered (indices) → App.selected (index into filtered)
                                    ↓
              ui::draw (pure read of App)      event.rs (mutation + key handling)
                                    ↓
                    store::Store → .shshelf/store.json via safety::Guard
```

- `src/main.rs` — hand-rolled CLI parsing (no clap), the non-TUI subcommands
  (`--list`, `--list-rc`, `--export-env`, `--profile`), and the startup trash sweep.
  A panic hook swallows "Broken pipe" so `--list | head` works.
- `src/app.rs` — `App` state, the `Tab` / `Focus` / `Mode` / `InputKind` state machine,
  filtering (`@flag`, `#tag`, fuzzy text), and all store-mutating actions.
- `src/ui.rs` — all rendering. Reads `App`, never mutates it or touches the filesystem
  (except `read_head` for the preview). Uses `unicode_width` and `saturating_sub`;
  narrow terminals have caused panics before, so keep width math checked.
- `src/event.rs` — the event loop and every key binding, dispatched by `App.mode`.
  Also suspends/restores the terminal around foreground runs and `$EDITOR`.
- `src/model.rs` — `Entry`/`Kind`/`Source`/`Meta`/`Profile`/`TrashItem`, scanning
  (`scan_path`, `scan_script_dir`), shebang and `# deps:` parsing, health checks,
  fuzzy scoring, `Query` parsing, and `create_script`.
- `src/rcfile.rs` — read-only parser for `~/.zshrc` & friends; turns top-level
  `export`/`alias` lines into `Entry`s.
- `src/launch.rs` — builds the shell command (`build_command_with_args`), runs it via
  tmux or in the foreground, and opens `$EDITOR`.
- `src/store.rs` — the JSON store, profile/trash operations, and `env.sh` generation
  including the `.shshelf/bin/` symlink farm.
- `src/safety.rs` — `Guard`, the write boundary.

## Invariants to preserve

**All writes go through `safety::Guard`.** Never call `std::fs::write`,
`create_dir`, `remove_file`, `symlink` or `set_permissions` directly for anything
shshelf creates. `Guard::write/set_executable/create_dir/remove/symlink` resolve
symlinks, canonicalize the deepest existing ancestor, and lexically normalize `..`
before a `starts_with(root)` check. Any change touching writes needs a test proving an
out-of-project path is rejected (see the `safety::tests` module).

**State lives in a workspace**, defaulting to `<parent of project>/shshelf-workspace`
and overridable with `SHSHELF_WORKSPACE` (`storage::Workspace::resolve`). It holds
`store/assets.json` (schema v2), `env.sh`, `bin/`, `assets/{scripts,compose}/`,
`trash/`, `backups/`, `logs/`. The pre-workspace `<project>/.shshelf/store.json` is
read once for migration and then left untouched. Shell rc files are parsed read-only
and never written.

**`Guard` is multi-root**: `Workspace::guard()` permits the workspace and the project
root. `Guard::new(root)` is the single-root form used by tests. Writes go through
`write`/`write_atomic`/`create_dir`/`remove`/`symlink`/`set_executable`/`rename`/
`copy`/`remove_tree`; `assets.json` and `store.json` use `write_atomic`.

**IDs are the persistence keys** for notes, tags, favorites, run history and per-entry
env. Two schemes coexist during the migration:

- legacy `Entry.id`: `script:<abs>`, `path:<abs>`, `rc:<file>:<kind>:<name>[#n]`
  (rc IDs exclude the line number so editing an rc file does not orphan metadata);
- new `AssetId`: `script:|command:|env:<profile>:<key>|alias:<shell>:<name>|compose:<path>`.

v1 metadata is carried in `assets.json`'s `legacy_meta` and each `Asset` lists its old
key in `legacy_ids`; lookups go through both. Changing an ID format silently loses
user metadata — migrate, never re-key.

**Only report what was observed.** A detached tmux run has no observable exit code
and is recorded with `exit_code: None` ("running"), not as success. Foreground runs
record the real code and duration.

**Health checks take an injected `Exists`** (`&dyn Exists`, implemented for closures)
so tests never depend on the host's `PATH`. Scanning uses `CachedExists` because a
script tree has few unique interpreters and many dependency checks.

**Tests must not depend on the host and must clean up after themselves.** Store and
safety tests use a local `TempRoot` with a `Drop` impl that removes the directory;
follow that pattern (the most recent commit was exactly this cleanup).

Code style: English comments explaining *why*, Chinese UI strings. No `unwrap()` on
user-controlled filesystem paths — surface a toast via `App::notify` instead.

## Domain details worth knowing

- **Scanning** covers user-owned `$PATH` directories (system dirs only with
  `SHSHELF_SYSTEM=1`), common user bin dirs (`~/.local/bin`, `~/go/bin`, …), the
  recursive project `scripts/` tree, and rc-file definitions. File-backed entries are
  deduplicated by canonicalized path; rc variables/aliases never are.
- **`env.sh` export** adds exactly one PATH entry (`.shshelf/bin/`) and fills it with
  extension-less, *relative* symlinks (`db-dump` → `../../scripts/backup/db-dump.sh`),
  so the farm survives moving the directory. Colliding stems get a parent-dir prefix
  (`dev-run`, `net-run`). Stale links are removed on the next export.
- **Profiles** are named variable sets; exactly one is active. Precedence when
  building a run command: profile vars first, then per-entry vars (so the entry wins).
  `--export-env --profile X` exports without changing the saved active profile.
- **Trash** is a `rename` into `.shshelf/trash/<id>/`; restore refuses to overwrite an
  existing file; entries older than 30 days are swept at startup. Only files inside the
  project can be trashed.
- **Script convention** for this repo's `scripts/`: shebang, then a `# comment` line
  (becomes the auto-note), optionally `# deps: jq, ffmpeg` (also accepts `# 依赖: …`).

## Roadmap docs vs. current code

`shshelf开发设计文档.md` and `shshelf产品迭代与项目管理计划.md` (Chinese, at the repo root)
describe the intended V1.0: a unified `Asset`/`AssetType`/`AssetData` model, XDG-style
storage under `~/.local/share/shshelf/`, and Docker Compose as a fifth asset type.
**None of that exists in the code yet** — the current `Entry` model, project-local
`.shshelf/` state, and six-value `Kind` enum are the implemented reality.

The project is being delivered as 16 one-week sprints. `docs/` holds the working
baseline, and **`docs/SPRINTS.md` is the source of truth for task status** (the
checkboxes in the Chinese plan are stale). Read before starting any work:

| File | Purpose |
|---|---|
| `docs/AUDIT.md` | Sprint 01 audit: implemented / missing / to-refactor / reusable / migration |
| `docs/ARCHITECTURE.md` | current + target layering, data flow, boundary checklist |
| `docs/DATA_MODEL.md` | current `Entry`/`Meta` and the target `Asset` model |
| `docs/STORAGE.md` | workspace layout, multi-root Guard, atomic writes, v1→v2 migration |
| `docs/TESTING.md` | test inventory, gaps, integration/manual conventions |
| `docs/ROADMAP.md` | M0–M4 milestones, AC-01…AC-15 status |
| `docs/SPRINTS.md` | per-sprint tasks and live status |
| `docs/DEVELOPMENT.md` | commands, constraints, style |
| `docs/KNOWN_ISSUES.md` | P0–P3 issue list |

Sprint discipline (from the plan, §5): do not refactor beyond the current sprint,
do not change public data structures without a migration + migration test, do not
expand scope, never skip the four CI gates, and never describe unfinished work as
done. Each sprint ends with a report: what was done, files changed, new features,
data-structure changes, test results, open problems, impact, next step.

**Decided:** `Guard` is multi-root (option A), and the workspace is *not* XDG — it is
`../shshelf-workspace` next to the project. Both are implemented (Sprints 02–03).

Sprints 01–03 are done (`docs/SPRINTS.md`). Two storage paths currently coexist:
`storage::repository` (new, `assets.json`) and `store::Store` (old, `store.json`) —
`App` still drives the old one, and Sprint 04–07 converts it. Until then, a
persistence change must be checked against both.

