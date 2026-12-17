<div align="center">

# Security Policy / 安全策略与边界说明

[**English**](#english) · [**简体中文**](#简体中文) · [**README**](README.md) · [**User Guide**](GUIDE.md)

</div>

---

<a id="english"></a>

## English

### Supported Versions

| Version | Supported |
|---|---|
| `1.5.x` | ✅ Active security fixes |
| `1.4.x` | ⚠️ Upgrade to `1.5.x` |
| `< 1.4.0` | ❌ Unsupported |

---

### Security Architecture & Boundaries

`shshelf` is designed to manage personal developer assets locally while minimizing accidental exposure or unintended filesystem writes.

#### 1. Filesystem Write Boundary (`safety::Guard`)

- **Never edits shell rc files**: `~/.bashrc`, `~/.zshrc`, `~/.bash_profile`, `~/.profile`, and `~/.config/fish/config.fish` are strictly read-only.
- **Multi-root dirfd-anchored writes (Unix)**: On Linux and macOS, `Guard` opens the authorized root directory as a real file descriptor and walks intermediate directories with `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`. File writes, atomic replacements, permission updates (`fchmod`), deletions (`unlinkat`), renames (`renameat`), copies, and recursive directory removals operate on verified directory file descriptors rather than re-opening raw string paths, mitigating check-then-use (TOCTOU) symlink swap races.
- **Minimal execute permissions**: `Guard::set_executable` only adds the owner execute bit (`0o100`, `u+x`) and never widens group or other read/write/execute bits.
- **Non-Unix limitation**: Non-Unix platforms fall back to pre-operation path validation and do not have POSIX `openat(O_NOFOLLOW)` dirfd guarantees.

#### 2. Secrets, Keyring & File Permissions

- **No plaintext secrets on CLI argv**: Both `shshelf secret set <key>` and `shshelf env add|set <key> --secret` (including updates to existing secret env vars) reject positional plaintext arguments so secrets do not enter shell history or `ps` argv. Secrets are read exclusively via an echo-disabled interactive terminal (`--prompt` / interactive default) or `--stdin` pipe.
- **Fail-closed echo suppression**: When reading a secret interactively on Unix, `shshelf` saves terminal state (`stty -g`), disables echo (`stty -echo`), and restores the saved state on drop. If echo cannot be disabled, input aborts immediately instead of falling back to plaintext terminal echo.
- **OS Keyring backends**: Linux uses `secret-tool store` (stdin) and macOS uses `security -i` (stdin batch mode); plaintext never enters subprocess argv.
- **`secret://` Profile references**: Environment entries may reference `secret://<key>` or `secret://<profile>:<key>`. `env.sh` / `env.fish` emit runtime `shshelf secret get` lookups rather than persisting plaintext to disk. Missing secrets fail explicitly and never substitute an empty string.
- **`0600` atomic private writes**: `store/assets.json`, `store/index.json`, `env.sh`, `env.fish`, `aliases.sh`, `aliases.fish`, `init.sh`, `init.fish`, imported Compose `.env` files, and all backups are written atomically with `0600` permissions on Unix. `shshelf doctor` warns if sensitive files have wider permissions.
- **Known boundaries**:
  - UI masking (`••••••••`) and `0600` file permissions reduce local exposure but are **not** encryption at rest. Use `shshelf secret` for OS-backed credential storage.
  - Once a secret is injected into a child process's environment, processes running as the same user (or root) with sufficient privileges may inspect `/proc/<pid>/environ` or equivalent OS facilities.

#### 3. Plugins

- Executable plugins (`shshelf-*` in `<workspace>/plugins/` or `$PATH`) execute with the **current user's full privileges** in normal mode.
- First-time execution — or any change to a plugin's canonical path or SHA-256 content digest — requires explicit user confirmation (or `--trust` in non-interactive mode).
- Before spawning, `shshelf` opens the canonical file, verifies it is a regular non-world-writable file (`o-w`), hashes directly from the open file descriptor, and re-checks `(st_dev, st_ino)` identity on Unix. Note: on POSIX systems without kernel-enforced `fexecve` for scripts, a narrow TOCTOU window remains if an attacker already holds write privileges to the same user's directories.
- **Optional `--restricted` mode (Linux prototype)**: `shshelf plugin run <name> --restricted` runs the plugin inside Linux Bubblewrap (`bwrap --ro-bind / / --unshare-net --die-with-parent`). If `bwrap` is unavailable or on non-Linux platforms (including macOS), `--restricted` **fails closed** and never silently downgrades to normal privileges.
- **Trust vs. Signatures**: Companion `<plugin>.manifest.json` metadata is informational only; `shshelf plugin verify` explicitly marks plugins as unsigned (SHA-256 content verification only).

#### 4. Docker Compose Static Risk Warnings

- `shshelf compose check` and `shshelf compose up` parse Compose files using `yaml-rust2` (including YAML anchors/aliases and `<<:` merge keys, strictly read-only) and classify static risks into `CRITICAL`, `HIGH`, `WARN`, and `INFO` (`privileged: true`, Docker socket mounts, sensitive host bind mounts, `network_mode: host`, dangerous `cap_add`, unconfined `security_opt`, plaintext likely-secret environment variables, `user: root/0`, unpinned `:latest` images, and YAML syntax errors).
- `HIGH` and `CRITICAL` findings require explicit confirmation (or `--yes`) before running `docker compose up`.
- **Limitation**: This is a lightweight static advisory check, not a full container security audit.

---

### Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via GitHub Security Advisories on [sh1j13/shshelf](https://github.com/sh1j13/shshelf/security/advisories/new) with:

- Affected `shshelf --version`, OS, and shell
- Minimal reproduction steps (redact any real secrets or private rc contents)
- Potential impact

We aim to acknowledge reports within 72 hours and release a fix promptly once confirmed.

---
---

<a id="简体中文"></a>

## 简体中文

[↑ 返回英文安全策略](#english)

### 支持的版本

| 版本 | 支持状态 |
|---|---|
| `1.5.x` | ✅ 持续提供安全修复 |
| `1.4.x` | ⚠️ 建议升级至 `1.5.x` |
| `< 1.4.0` | ❌ 不再维护 |

---

### 安全架构与边界说明

`shshelf` 专注于本地管理个人开发环境资产，在设计上严格约束文件系统写入范围并尽量降低敏感信息暴露风险。

#### 1. 文件系统写入边界（`safety::Guard`）

- **绝不修改系统 Shell 配置**：`~/.bashrc`、`~/.zshrc`、`~/.bash_profile`、`~/.profile` 与 `~/.config/fish/config.fish` 严格只读。
- **Unix 多根 dirfd 锚定写入**：在 Linux 与 macOS 上，`Guard` 打开授权根目录的文件描述符，并通过 `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)` 逐级解析中间目录；所有写入、原子替换、`fchmod`、`unlinkat`、`renameat`、复制与删树均基于已验证的目录 fd 执行，缓解 TOCTOU 符号链接替换竞争。
- **最小化执行权限**：`Guard::set_executable` 仅添加属主执行位（`0o100`，`u+x`），绝不扩大 group/other 权限。
- **非 Unix 平台边界**：非 Unix 平台回退为操作前路径校验，不具备 POSIX `openat(O_NOFOLLOW)` 的 dirfd 保障。

#### 2. Secret、系统密钥环与文件权限

- **禁止 CLI 位置参数明文传密**：`shshelf secret set <key>` 以及 `shshelf env add|set <key> --secret`（含更新已有敏感变量）一律拒绝位置参数明文，防止进入 shell history 与 `ps` 进程参数；仅允许无回显交互输入或 `--stdin` 管道传入。
- **终端回显失败关闭（Fail-Closed）**：Unix 交互输入敏感值前会先通过 `stty -g` 保存终端模式再执行 `stty -echo`，退出时自动恢复；若关闭回显失败则直接中止，绝不退化为明文回显。
- **系统密钥环后端**：Linux 使用 `secret-tool store`（stdin），macOS 使用 `security -i`（stdin 批处理），明文不进入子进程 argv。
- **`secret://` 引用**：支持 `secret://<key>` 或 `secret://<profile>:<key>`，`env.sh`/`env.fish` 在加载时实时调用 `shshelf secret get` 获取凭据，明文不落盘；凭据缺失时明确报错，绝不静默替换为空字符串。
- **`0600` 原子私有写入**：`assets.json`、`index.json`、`env.sh`/`env.fish`、`aliases.sh`/`aliases.fish`、`init.sh`/`init.fish`、导入的 Compose `.env` 及所有备份文件均以 `0600` 权限原子落盘；`shshelf doctor` 会检测并告警过宽权限。
- **已知边界**：
  - 界面脱敏（`••••••••`）与 `0600` 权限仅降低本地误曝光风险，**不等同于静态加密**；高敏感凭据请使用 `shshelf secret` 存入系统密钥环。
  - 凭据注入子进程环境后，同用户或 root 权限进程仍可能通过 `/proc/<pid>/environ` 等系统机制读取。

#### 3. 插件安全模型

- 普通模式下，可执行插件（`<workspace>/plugins/shshelf-*` 或 `$PATH`）以**当前用户的完整权限**运行。
- 首次执行或插件规范路径 / SHA-256 摘要发生任何变化时，均需用户显式确认（非交互模式需 `--trust`）。
- 执行前 `shshelf` 打开规范路径文件，拒绝全局可写（`o+w`）文件，直接基于打开的文件描述符计算 SHA-256，并在 Unix 下复核 `(st_dev, st_ino)` 文件身份。注：在未对脚本启用内核级 `fexecve` 的 POSIX 环境下，若攻击者已拥有同用户目录写权限，仍存在极窄竞争窗口。
- **可选 `--restricted` 受限模式（Linux 原型）**：通过 Bubblewrap（`bwrap --ro-bind / / --unshare-net --die-with-parent`）提供只读根挂载与断网执行；若缺少 `bwrap` 或处于非 Linux 平台（含 macOS），一律**失败关闭**，绝不静默降级为普通权限。
- **信任与签名区分**：伴随文件 `<plugin>.manifest.json` 仅作信息展示，`shshelf plugin verify` 明确标注“未签名（仅 SHA-256 内容校验）”。

#### 4. Docker Compose 静态风险提示

- `shshelf compose check` 与 `compose up` 使用 `yaml-rust2` 只读解析（含 YAML 锚点/别名与 `<<:` 合并键），将静态风险分为 `CRITICAL`、`HIGH`、`WARN`、`INFO` 四级（覆盖 `privileged`、`docker.sock`、敏感宿主机挂载、`network_mode: host`、高危 `cap_add`、`security_opt: unconfined`、明文敏感 env、`user: root`、`:latest` 镜像与 YAML 语法错误）。
- 检测到 `HIGH` / `CRITICAL` 风险时，执行 `compose up` 前必须人工确认或显式传入 `--yes`。
- **边界声明**：该检查为轻量静态风险提示，不能替代完整的容器安全审计。

---

### 漏洞反馈

请**不要**在公开 GitHub Issue 中披露安全漏洞。

请通过 [GitHub Security Advisories](https://github.com/sh1j13/shshelf/security/advisories/new) 私密提交，并附上：
- 受影响的 `shshelf --version`、操作系统与 Shell 类型
- 最小复现步骤（请务必脱敏真实密钥与私人 rc 内容）
- 潜在安全影响评估

我们会在 72 小时内响应，并在确认后尽快发布修复版本。
