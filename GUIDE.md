<div align="center">

# shshelf User Guide / 使用手册

[**English**](#english) · [**简体中文**](#简体中文) · [**README**](README.md) · [**Security**](SECURITY.md)

</div>

---

<a id="english"></a>

## English

> Complete handbook for **shshelf** — covering Quick Start, Managed vs. Indexed boundaries, all five asset types, Profiles & multi-shell integration, OS Keyring & secrets, Plugins & restricted execution, Backup/Restore, and Diagnostics. See [SECURITY.md](SECURITY.md) for the full threat model.

### 1. Quick Start

#### Initialize the Global Workspace

```bash
shshelf workspace init
```

By default, the workspace lives at `../shshelf-workspace` (override with `$SHSHELF_WORKSPACE`). `shshelf` **never** modifies `~/.bashrc`, `~/.zshrc`, or `~/.config/fish/config.fish`.

#### First Launch in the TUI

```bash
shshelf
```

On first launch, an onboarding modal introduces the workspace layout, Managed vs. Indexed boundaries, and shell integration:
- Press `M` to live-preview all 6 built-in themes (`tokyo-night`, `catppuccin-mocha`, `gruvbox-dark`, `nord`, `dracula`, `solarized-light`).
- Press `L` to toggle between **English** and **简体中文**.
- Press `Enter` or `Esc` to dismiss (persisted so it will not reappear).

#### Connect Your Shell (Bash / Zsh / Fish)

Generate unified loaders (including `shshelf-reload`):

```bash
shshelf profile init
```

- **Bash / Zsh** (add manually to `~/.bashrc` or `~/.zshrc`):
  ```bash
  source /path/to/shshelf-workspace/init.sh
  ```
- **Fish** (add manually to `~/.config/fish/config.fish`):
  ```fish
  source /path/to/shshelf-workspace/init.fish
  ```

---

### 2. Managed vs. Indexed Boundaries

`shshelf` strictly separates managed assets from indexed references so external/system files are never accidentally deleted:

| Mode | Source | Physical Location | On Delete |
|---|---|---|---|
| **Managed** | Created via `script import`, `compose import`, TUI new script, or inside the workspace | `<workspace>/assets/...` | Can be moved to Trash (30-day retention) or deleted with `--delete-file` |
| **Indexed** | Discovered from `$PATH`, shell rc files, or external directories | Original path outside workspace | Removes index metadata only — **never deletes or modifies the original file** |

---

### 3. Five Asset Types

#### 3.1 Scripts

```bash
shshelf script import ./deploy.sh --category ops --tags deploy,ci
shshelf script list
shshelf script run <id> [-- arg1 arg2]
shshelf script rm <id> [--delete-file]
```

#### 3.2 Commands (Indexed Only)

```bash
shshelf command sync [--probe-version]
shshelf command check <id>
```

#### 3.3 Environment Variables & Secrets

Regular variables:

```bash
shshelf env add APP_ENV staging --profile dev --desc "Development environment"
shshelf env set APP_ENV production --profile prod
shshelf env list --profile prod
```

**Secret variables (`--secret`)**: positional plaintext CLI arguments are **forbidden** so secrets never enter shell history or `ps` argv. Use echo-disabled interactive input or `--stdin`:

```bash
# Interactive echo-disabled prompt (fails closed if terminal echo cannot be disabled)
shshelf env add DB_PASSWORD --profile prod --secret

# Safe pipe via --stdin
printf '%s\n' "$SECRET" | shshelf env add API_TOKEN --profile prod --secret --stdin

# Update an existing secret variable
printf '%s\n' "$NEW_SECRET" | shshelf env set API_TOKEN --profile prod --stdin
shshelf env set API_TOKEN --profile prod --prompt
```

#### 3.4 Aliases

```bash
shshelf alias add gs "git status" --shell sh
shshelf alias add ll "ls -la" --shell fish
shshelf alias list
shshelf alias export
```

#### 3.5 Docker Compose Projects

```bash
shshelf compose import ./my-stack --category infra
shshelf compose services my-stack
shshelf compose check my-stack      # Structured yaml-rust2 4-level risk scan (CRITICAL/HIGH/WARN/INFO)
shshelf compose up my-stack         # HIGH/CRITICAL findings require confirmation or --yes
shshelf compose logs my-stack --tail 50
```

---

### 4. Profiles & OS Keyring

#### Profile Validation & Diff

```bash
shshelf profile status
shshelf profile check [prod]             # Validates existence, key syntax, duplicates, secret:// refs & sync
shshelf profile diff dev prod            # Secrets masked as •••••••• by default
shshelf profile diff dev prod --reveal   # Explicitly reveal plaintext diff
```

After switching profiles, run `shshelf-reload` in your terminal to apply the active profile's environment variables and aliases.

#### OS Keyring & `secret://` References

```bash
shshelf secret status
shshelf secret set API_KEY --profile prod           # Echo-disabled interactive prompt
printf '%s\n' "$KEY" | shshelf secret set API_KEY --profile prod --stdin
shshelf secret get API_KEY --profile prod
shshelf secret rm API_KEY --profile prod
```

When an environment variable value is `secret://API_KEY` or `secret://prod:API_KEY`, exported `env.sh` / `env.fish` fetch the credential at shell `source` time via `shshelf secret get` — plaintext is never persisted to disk.

---

### 5. Plugins & Trust Management

Place any executable named `shshelf-<name>` in `<workspace>/plugins/` (highest priority) or on `$PATH`. `shshelf` injects `SHSHELF_WORKSPACE` and `SHSHELF_VERSION` at runtime.

```bash
shshelf plugin list                                       # Source, trust status, SHA-256 prefix, last run & path
shshelf plugin verify <name>                              # Verifies canonical path & SHA-256 (exits non-zero on tamper)
shshelf plugin trust <name> [--yes]                       # Pre-trust a plugin
shshelf plugin untrust <name>                             # Revoke trust
shshelf plugin run <name> [--restricted] [--trust] -- [args...]
shshelf plugin history                                    # Recent execution records
```

- **Trust vs. Isolation**: Trust confirms you approved a plugin's path and SHA-256 digest; `--restricted` (Linux Bubblewrap prototype) runs it in a read-only root + network-isolated sandbox and **fails closed** if `bwrap` is unavailable.
- Optional companion `<plugin>.manifest.json` metadata is displayed in `plugin verify` and explicitly marked as unsigned (SHA-256 content verification only).

---

### 6. Backup & Restore

```bash
shshelf backup create --label before-upgrade
shshelf backup list
shshelf backup preview <backup-id>
shshelf backup restore <backup-id> --yes
```

- Every backup is written atomically with `0600` permissions under `<workspace>/backups/<id>/`.
- Restore validates JSON & schema version, takes an automatic `pre-restore` snapshot, and re-verifies data + index consistency afterwards.

---

### 7. Diagnostics & Troubleshooting

```bash
shshelf doctor
shshelf doctor --update
```

`shshelf doctor` is **strictly read-only by default** and reports `PASS / WARN / FAIL / SKIP` across 6 domains (**Workspace**, **Profile**, **Shell Loader**, **Secret References**, **Plugins**, **Compose**) plus per-asset checks with remediation suggestions.

#### FAQ

- **Why does `env add KEY val --secret` fail?**
  Positional CLI arguments leak into shell history and `ps`. Omit the value for an echo-disabled prompt or pipe via `--stdin`.
- **Why did it say "cannot disable terminal echo"?**
  If `stty -echo` fails in a non-standard terminal, `shshelf` fails closed rather than echoing your secret in plaintext. Use `--stdin` instead.
- **Why doesn't switching a profile change my current shell immediately?**
  A child process cannot mutate its parent shell's environment. Run `shshelf profile init`, source `init.sh` / `init.fish` once in your rc file, then run `shshelf-reload`.

---
---

<a id="简体中文"></a>

## 简体中文

> 本手册覆盖 `shshelf` 的核心概念、五类资产管理、Profile 与多 Shell 集成、敏感凭据安全、插件信任与受限执行、备份恢复以及故障排查。完整安全边界与威胁模型详见 [SECURITY.md](SECURITY.md)。

[↑ 返回英文手册](#english)

### 1. 快速入门（Quick Start）

#### 初始化全局工作空间

```bash
shshelf workspace init
```

默认工作空间位于 `../shshelf-workspace`（可通过 `$SHSHELF_WORKSPACE` 覆盖）。`shshelf` **永远不会**自动修改你的 `~/.bashrc`、`~/.zshrc` 或 `~/.config/fish/config.fish`。

#### 首次打开 TUI

```bash
shshelf
```

首次进入 TUI 会弹出引导窗口：
- 按 `M` 实时预览 6 套内置主题（`tokyo-night` / `catppuccin-mocha` / `gruvbox-dark` / `nord` / `dracula` / `solarized-light`）
- 按 `L` 切换语言（简体中文 / English）
- 按 `Enter` 或 `Esc` 关闭引导（持久化记录，后续不再弹出）

#### 接入你的 Shell（Bash / Zsh / Fish）

生成统一加载器（含 `shshelf-reload`）：

```bash
shshelf profile init
```

- **Bash / Zsh**（手动添加到 `~/.bashrc` 或 `~/.zshrc`）：
  ```bash
  source /path/to/shshelf-workspace/init.sh
  ```
- **Fish**（手动添加到 `~/.config/fish/config.fish`）：
  ```fish
  source /path/to/shshelf-workspace/init.fish
  ```

---

### 2. Managed（托管）与 Indexed（索引）边界

`shshelf` 严格区分两类资产来源，避免误删系统或外部项目文件：

| 模式 | 来源 | 物理位置 | 删除行为 |
|---|---|---|---|
| **Managed（托管）** | 通过 `script import`、`compose import`、TUI 新建或在工作空间内创建的资产 | `<workspace>/assets/...` | 支持移入回收站（30 天保留）或使用 `--delete-file` 一并删除 |
| **Indexed（索引）** | 从 `$PATH`、系统 rc 文件或外部目录扫描登记的资产 | 原始路径（工作空间之外） | 仅移除索引记录，**绝不删除或修改原始文件** |

---

### 3. 五类资产管理

#### 3.1 脚本（Scripts）

```bash
shshelf script import ./deploy.sh --category ops --tags deploy,ci
shshelf script list
shshelf script run <id> [-- arg1 arg2]
shshelf script rm <id> [--delete-file]
```

#### 3.2 命令（Commands，仅索引）

```bash
shshelf command sync [--probe-version]
shshelf command check <id>
```

#### 3.3 环境变量与敏感凭据（Environment & Secrets）

普通环境变量：

```bash
shshelf env add APP_ENV staging --profile dev --desc "开发环境"
shshelf env set APP_ENV production --profile prod
shshelf env list --profile prod
```

**敏感环境变量（`--secret`）**：禁止通过命令行位置参数传入明文值，请使用无回显交互输入或 `--stdin` 管道：

```bash
# 交互式无回显输入（若无法关闭终端回显则自动失败关闭）
shshelf env add DB_PASSWORD --profile prod --secret

# 管道安全传入
printf '%s\n' "$SECRET" | shshelf env add API_TOKEN --profile prod --secret --stdin

# 更新已有敏感变量的值
printf '%s\n' "$NEW_SECRET" | shshelf env set API_TOKEN --profile prod --stdin
shshelf env set API_TOKEN --profile prod --prompt
```

#### 3.4 别名（Aliases）

```bash
shshelf alias add gs "git status" --shell sh
shshelf alias add ll "ls -la" --shell fish
shshelf alias list
shshelf alias export
```

#### 3.5 Docker Compose 项目

```bash
shshelf compose import ./my-stack --category infra
shshelf compose services my-stack
shshelf compose check my-stack      # 基于 yaml-rust2 的四级静态风险扫描（CRITICAL/HIGH/WARN/INFO）
shshelf compose up my-stack         # HIGH/CRITICAL 风险项需确认或显式 --yes
shshelf compose logs my-stack --tail 50
```

---

### 4. Profile 与系统密钥环

#### Profile 校验与对比

```bash
shshelf profile status
shshelf profile check [prod]             # 校验 Profile 存在性、变量名、重复项、secret:// 引用与同步状态
shshelf profile diff dev prod            # 敏感值默认脱敏为 ••••••••
shshelf profile diff dev prod --reveal   # 显式查看差异明文
```

切换 Profile 后，在终端执行 `shshelf-reload` 即可立即同步当前终端环境。

#### 系统密钥环与 `secret://` 引用

```bash
shshelf secret status
shshelf secret set API_KEY --profile prod           # 交互式无回显输入
printf '%s\n' "$KEY" | shshelf secret set API_KEY --profile prod --stdin
shshelf secret get API_KEY --profile prod
shshelf secret rm API_KEY --profile prod
```

在环境变量中写入 `secret://API_KEY` 或 `secret://prod:API_KEY` 后，导出的 `env.sh` / `env.fish` 会在 `source` 时实时调用 `shshelf secret get` 拉取凭据，明文不落盘。

---

### 5. 插件开发、信任管理与受限执行

将任意可执行文件命名为 `shshelf-<name>` 并放入 `<workspace>/plugins/`（最高优先级）或 `$PATH` 即可被自动发现。运行时会注入 `SHSHELF_WORKSPACE` 与 `SHSHELF_VERSION`。

```bash
shshelf plugin list                                       # 来源、信任状态、SHA-256 前缀、最近执行与路径
shshelf plugin verify <name>                              # 核对规范路径与完整 SHA-256（篡改时返回非零退出码）
shshelf plugin trust <name> [--yes]                       # 预先信任插件
shshelf plugin untrust <name>                             # 撤销信任
shshelf plugin run <name> [--restricted] [--trust] -- [args...]
shshelf plugin history                                    # 查看最近执行记录
```

- **信任与隔离分离**：信任表示你认可该插件的路径与内容哈希；`--restricted`（Linux Bubblewrap 原型）在只读根挂载 + 断网沙箱中运行，若未安装 `bwrap` 或在非 Linux 平台一律失败关闭。
- 可选伴随元数据 `<plugin>.manifest.json` 会在 `plugin verify` 中展示，并明确标注“未签名（仅 SHA-256 内容校验）”。

---

### 6. 备份与恢复（Backup & Restore）

```bash
shshelf backup create --label before-upgrade
shshelf backup list
shshelf backup preview <backup-id>
shshelf backup restore <backup-id> --yes
```

- 备份文件以 `0600` 权限原子写入 `<workspace>/backups/<id>/`。
- 恢复前自动校验 JSON 与 Schema 版本并创建 `pre-restore` 保护快照，恢复后自动复检数据与索引一致性。

---

### 7. 诊断中心与常见问题（Doctor & Troubleshooting）

```bash
shshelf doctor
shshelf doctor --update
```

`shshelf doctor` **默认严格只读**，按 `PASS / WARN / FAIL / SKIP` 输出 **Workspace、Profile、Shell Loader、Secret 引用、Plugin、Compose** 六大领域诊断及五类资产健康检查，并附带逐条修复建议。

#### 常见问题

- **Q: 为什么 `env add KEY val --secret` 会报错？**
  A: 命令行位置参数会进入 shell history 与 `ps` 进程列表。请省略位置值以无回显交互输入，或通过 `--stdin` 从管道传入。
- **Q: 为什么提示“无法关闭终端回显”？**
  A: 在不支持 `stty -echo` 的终端中，`shshelf` 采用失败关闭策略避免明文泄露，请改用 `--stdin` 管道传入。
- **Q: 切换 Profile 后如何在当前终端立即生效？**
  A: 子进程无法直接修改父 Shell 环境。运行 `shshelf profile init` 并在 rc 中手动 `source` 一次 `init.sh` / `init.fish`，之后执行 `shshelf-reload` 即可。
