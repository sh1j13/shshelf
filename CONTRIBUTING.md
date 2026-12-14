# Contributing to shshelf

Thanks for taking the time to contribute. This is a small project, so the
process is lightweight.

## Getting started

The project builds with Rust 1.85+ (edition 2024).

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build
cargo test
```

If you are in a network where crates.io is slow, create your own
`.cargo/config.toml` pointing at a mirror — that file is gitignored on purpose.

## Before you open a pull request

Run all three:

```bash
cargo fmt --all
cargo clippy --all-targets
cargo test
```

## What this project cares about

### The safety boundary is not negotiable

`shshelf` promises to never write outside the project directory. Every write
goes through `safety::Guard`. If your change touches file writing, symlink
creation, deletion or permissions:

- use a `Guard` method, never `std::fs` directly;
- add a test proving an out-of-project path is rejected;
- make sure `..` in a relative path cannot escape (see `lexical_normalize`).

### Tests should not depend on the host

Health checks take an injected `Exists` closure, path scanning uses temp
directories. Please keep that pattern so tests pass on any machine.

### Server-side effects need to be honest

A detached tmux run has no observable exit code, so it is recorded as
"running", never as success. Don't paper over states you can't actually
observe.

## Commit messages

Short imperative subject line, then a body explaining *why* when the change
isn't obvious. No strict format beyond that.

## Reporting bugs

Include:

- what you did, what you expected, what happened;
- `shshelf --version`, OS and terminal;
- whether `~/.zshrc` / `~/.bashrc` were involved.

Please do **not** paste tokens, private paths or the contents of your real
`~/.zshrc` into a public issue.

## Style

- Comments explain why, not what.
- Chinese UI strings are fine; keep code comments in English for consistency.
- Prefer `saturating_sub` and other checked arithmetic in rendering code —
  narrow terminals have caused panics before.
