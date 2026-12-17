# Security Policy

## Supported Versions

| Version | Supported |
|---|---|
| `1.4.x` | ✅ Active security fixes |
| `< 1.4.0` | ⚠️ Upgrade to `1.4.x` |

---

## Security Architecture & Boundaries

`shshelf` is designed to manage personal developer assets locally while minimizing accidental exposure or unintended filesystem writes.

### 1. Filesystem Write Boundary (`safety::Guard`)

- **Never edits shell rc files**: `~/.bashrc`, `~/.zshrc`, `~/.bash_profile`, `~/.profile`, and `~/.config/fish/config.fish` are strictly read-only.
- **Multi-root dirfd-anchored writes (Unix)**: On Linux and macOS, `Guard` opens the authorized root directory as a real file descriptor and walks intermediate directories with `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`. File writes, atomic replacements, permission updates (`fchmod`), deletions (`unlinkat`), renames (`renameat`), copies, and recursive directory removals operate on verified directory file descriptors rather than re-opening raw string paths, mitigating check-then-use (TOCTOU) symlink swap races.
- **Minimal execute permissions**: `Guard::set_executable` only adds the owner execute bit (`0o100`, `u+x`) and never widens group or other read/write/execute bits.
- **Non-Unix limitation**: Non-Unix platforms fall back to pre-operation path validation and do not have POSIX `openat(O_NOFOLLOW)` dirfd guarantees.

### 2. Secrets, Keyring & File Permissions

- **No plaintext secrets on CLI argv**: Both `shshelf secret set <key>` and `shshelf env add|set <key> --secret` (including updates to existing secret env vars) reject positional plaintext arguments so secrets do not enter shell history or `ps` argv. Secrets are read exclusively via an echo-disabled interactive terminal (`--prompt` / interactive default) or `--stdin` pipe.
- **Fail-closed echo suppression**: When reading a secret interactively on Unix, `shshelf` saves terminal state (`stty -g`), disables echo (`stty -echo`), and restores the saved state on drop. If echo cannot be disabled, input aborts immediately instead of falling back to plaintext terminal echo.
- **OS Keyring backends**: Linux uses `secret-tool store` (stdin) and macOS uses `security -i` (stdin batch mode); plaintext never enters subprocess argv.
- **`secret://` Profile references**: Environment entries may reference `secret://<key>` or `secret://<profile>:<key>`. `env.sh` / `env.fish` emit runtime `shshelf secret get` lookups rather than persisting plaintext to disk. Missing secrets fail explicitly and never substitute an empty string.
- **`0600` atomic private writes**: `store/assets.json`, `store/index.json`, `env.sh`, `env.fish`, `aliases.sh`, `aliases.fish`, `init.sh`, `init.fish`, imported Compose `.env` files, and all backups are written atomically with `0600` permissions on Unix. `shshelf doctor` warns if sensitive files have wider permissions.
- **Known boundaries**:
  - UI masking (`••••••••`) and `0600` file permissions reduce local exposure but are **not** encryption at rest. Use `shshelf secret` for OS-backed credential storage.
  - Once a secret is injected into a child process's environment, processes running as the same user (or root) with sufficient privileges may inspect `/proc/<pid>/environ` or equivalent OS facilities.

### 3. Plugins

- Executable plugins (`shshelf-*` in `<workspace>/plugins/` or `$PATH`) execute with the **current user's full privileges** (no OS sandbox).
- First-time execution — or any change to a plugin's canonical path or SHA-256 content digest — requires explicit user confirmation (or `--trust` in non-interactive mode).
- `shshelf` re-verifies the plugin's canonical path and SHA-256 right before spawning, provides explicit `plugin trust` / `plugin untrust` / `plugin verify` management commands, and records execution history (`shshelf plugin history`).

### 4. Docker Compose Static Risk Warnings

- `shshelf compose check` and `shshelf compose up` statically scan Compose files for `privileged: true`, Docker socket mounts, sensitive host bind mounts, `network_mode: host`, plaintext likely-secret environment variables, and unexpanded YAML anchor/alias/merge syntax (`&`, `*`, `<<:`), attaching service context to findings.
- High-risk findings require explicit confirmation (or `--yes`) before running `docker compose up`.
- **Limitation**: This is a lightweight static advisory check, not a full container security audit.

---

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via GitHub Security Advisories on [sh1j13/shshelf](https://github.com/sh1j13/shshelf/security/advisories/new) with:

- Affected `shshelf --version`, OS, and shell
- Minimal reproduction steps (redact any real secrets or private rc contents)
- Potential impact

We aim to acknowledge reports within 72 hours and release a fix promptly once confirmed.
