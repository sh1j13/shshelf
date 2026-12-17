<div align="center">

# ◆ shshelf

**shshelf v1.5.0 — Stable Release · Your Personal Developer Environment Manager in the Terminal**

*Keep every script, `$PATH` command, environment variable, shell alias, and Docker Compose project organized in one blazing-fast Rust TUI & CLI — without ever touching `~/.zshrc` or `~/.bashrc`.*

[![Release](https://img.shields.io/github/v/release/sh1j13/shshelf?style=flat-square&color=7aa2f7)](https://github.com/sh1j13/shshelf/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/sh1j13/shshelf/ci.yml?style=flat-square&label=CI)](https://github.com/sh1j13/shshelf/actions)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20macOS-lightgrey?style=flat-square)](#installation)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=flat-square)](LICENSE)

[**English**](#english) · [**简体中文**](#简体中文) · [**User Guide / 使用手册**](GUIDE.md) · [**Security**](SECURITY.md)

<br/>

<img src="assets/screenshots/tui-main.jpg" alt="shshelf TUI — Tokyo Night three-pane view" width="95%" />

</div>

---

<a id="english"></a>

## ✨ Why `shshelf`?

Developers accumulate dozens of helper scripts across `~/.local/bin`, `~/go/bin`, and project folders, pile `export` and `alias` lines into `~/.zshrc`, and maintain local Docker Compose stacks — until two months later you forget what exists, whether it is on `$PATH`, which profile it needs, or how to invoke it.

**`shshelf`** brings everything onto a single **Yazi-style three-pane terminal shelf** backed by a global workspace and a full CLI:

- 🛡️ **Zero RC Pollution**: Reads `~/.zshrc` / `~/.bashrc` strictly read-only. Every write is enforced by a multi-root `Guard` boundary and atomic `0600` file writes.
- 📦 **Five Unified Asset Types**: Manage **Scripts**, **Commands**, **Environment Variables**, **Aliases**, and **Docker Compose** projects through one consistent model.
- 🎨 **6 Built-in Themes & Bilingual UI**: Press `M` to cycle themes (`Tokyo Night`, `Catppuccin Mocha`, `Gruvbox Dark`, `Nord`, `Dracula`, `Solarized Light`); press `L` to switch between **English** and **简体中文**.
- 🩺 **6-Domain Diagnostic Center (`doctor`)**: Read-only `PASS / WARN / FAIL / SKIP` diagnostics across Workspace, Profile, Shell Loader, Secret references, Plugins, and Compose — plus actionable remediation hints for every asset.
- 🔄 **Backup, Preview & Safe Restore**: Take timestamped snapshots, preview diffs before restoring, and automatically keep a `pre-restore` safety snapshot.
- 🐚 **First-Class Shell Integration**: Generates clean loaders for **Bash**, **Zsh**, and **Fish** (`init.sh` / `init.fish`, `env.sh` / `env.fish`, `aliases.sh` / `aliases.fish`) plus an extension-less `bin/` symlink farm.

---

## 🧩 Five Core Asset Types

| Icon | Asset Type | Boundary | Capabilities |
|:---:|---|---|---|
| 📜 | **Scripts** | Managed / Indexed | Create, copy/move import, edit, trash & restore, auto-note from `#` comments, health checks, tmux & foreground execution with arg history |
| ⚙️ | **Commands** | Indexed only | `$PATH` discovery deduplicated by canonical path, availability check, `--version` probing (never copies or deletes system binaries) |
| 🔐 | **Environment** | Managed | CRUD, named Profiles (`dev`/`prod`), `profile check` & `profile diff`, target vs. loaded sync detection, no-argv `--secret` input, secret masking (`••••••••`), optional OS keyring (`secret://`) |
| ⚡ | **Aliases** | Managed | CRUD with `sh` / `bash` / `zsh` / `fish` targeting, standalone `aliases.sh` & `aliases.fish` export with runtime shell guards |
| 🐳 | **Docker Compose** | Managed | Full directory import (symlink-escape safe, atomic staging), structured `yaml-rust2` parser (anchors & `<<:` merges), 4-level static risk scanner (`CRITICAL`/`HIGH`/`WARN`/`INFO`), `up` / `stop` / `restart` / `ps` / `logs` |

---

## 📸 Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="assets/screenshots/tui-gruvbox-new-script.png" alt="Gruvbox Dark theme & New Script modal" />
      <br/>
      <sub><b>Gruvbox Dark Theme</b> — Creating a new script in-place</sub>
    </td>
    <td align="center" width="50%">
      <img src="assets/screenshots/tui-help.jpg" alt="Built-in keyboard shortcut reference" />
      <br/>
      <sub><b>Full Keyboard Workflow</b> — Built-in help overlay (<code>?</code>)</sub>
    </td>
  </tr>
</table>

---

## 📦 Installation

### Prebuilt Binaries (Recommended)

Download the archive for your platform from [GitHub Releases](https://github.com/sh1j13/shshelf/releases):

| Platform | Archive |
|---|---|
| Linux x86_64 (static musl) | `shshelf-x86_64-unknown-linux-musl.tar.gz` |
| Linux aarch64 (static musl) | `shshelf-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `shshelf-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `shshelf-aarch64-apple-darwin.tar.gz` |

```bash
sha256sum -c shshelf-<target>.tar.gz.sha256   # macOS: shasum -a 256 -c
tar -xzf shshelf-<target>.tar.gz
install -m 755 shshelf ~/.local/bin/shshelf
```

> Linux binaries are statically linked with **musl** — zero glibc dependency, runs on any distro (Fedora, Ubuntu, Arch, Alpine, Debian).

### Build from Source

Requires **Rust 1.85+** (Edition 2024):

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build --release
install -m 755 target/release/shshelf ~/.local/bin/shshelf
```

---

## 🚀 Quick Start

### Launch the TUI

```bash
shshelf                                  # Launch the 3-pane TUI
SHSHELF_THEME=catppuccin-mocha shshelf   # Start with a specific theme
SHSHELF_LANG=en shshelf                  # Start in English (default: zh)
```

### Everyday CLI Workflows

```bash
# 1. Manage scripts, env vars, aliases, and Compose projects
shshelf script import ./deploy.sh --category ops --tags ci
shshelf env add APP_ENV production --profile prod
printf '%s\n' "$SECRET" | shshelf env add API_TOKEN --profile prod --secret --stdin
shshelf env list                          # Secrets masked as •••••••• by default (--reveal to show)
shshelf alias add gs "git status" --shell zsh
shshelf compose import ./nginx-stack --category infra
shshelf compose check nginx-stack         # 4-level static risk check (CRITICAL/HIGH/WARN/INFO)
shshelf compose up nginx-stack

# 2. Profiles, consistency check, diff, and unified shell loaders (Bash / Zsh / Fish)
shshelf profile check prod                # Validates keys, duplicates, secret:// refs & sync state
shshelf profile diff dev prod
shshelf profile init                      # Generates init.sh & init.fish
shshelf profile status                    # Compares saved target vs. loaded shell profile
shshelf --export-env                      # Generates env.sh + bin/ symlink farm
shshelf alias export                      # Generates standalone aliases.sh
shshelf --export-fish                     # Generates env.fish & aliases.fish

# 3. Diagnostics, backup/restore, themes, language, keyring & plugins
shshelf doctor                            # Read-only 6-domain environment & asset diagnostic center
shshelf backup create --label before-ops
shshelf backup preview <backup-id>
shshelf backup restore <backup-id> --yes  # Auto-creates a pre-restore safety snapshot
shshelf theme list && shshelf theme set nord
shshelf lang list  && shshelf lang set en
shshelf secret status                     # Linux secret-tool / macOS security CLI
shshelf plugin list                       # Shows source, trust status, SHA-256 prefix & last run
shshelf plugin verify <name>              # Verifies canonical path & SHA-256 (exits non-zero on tamper)
shshelf plugin run <name> --restricted    # Linux Bubblewrap sandbox prototype (fails closed if unavailable)
```

### Clean Shell Integration (Opt-In)

`shshelf` never edits your shell rc files. Whenever you want your scripts, environment variables, and aliases in your terminal, add **one line** manually:

```bash
# ~/.bashrc or ~/.zshrc
source /path/to/shshelf-workspace/init.sh
```

```fish
# ~/.config/fish/config.fish
source /path/to/shshelf-workspace/init.fish
```

Reload anytime in-place with `shshelf-reload`.

---

## ⌨️ Keybindings & Search

| Key | Action |
|---|---|
| `j` / `k` or `↑` / `↓` | Move selection / scroll preview / select env var |
| `h` / `l` or `←` / `→` | Switch focus across **List / Preview / Meta** |
| `Tab` / `Shift+Tab` | Switch top tabs (`All` / `Favorites` / `Scripts` / `PATH` / `Env`) |
| `Enter` / `Shift+Enter` | Run in **tmux** window / run in **foreground** (records duration & exit code) |
| `R` | Run with arguments (`↑`/`↓` recalls parameter history) |
| `X` | One-key `chmod +x` fix for non-executable scripts |
| `/` or `s` | Fuzzy search + structured filters (`@warn`, `@fav`, `@no-path`, `#tag`) |
| `f` / `n` / `t` / `c` | Toggle favorite / edit notes / edit tags / custom launch command |
| `a` / `D` / `T` | Create new script / move to trash / open Trash overlay |
| `P` / `p` | Open Profiles overlay / cycle next profile |
| `E` / `Space` / `e` / `d` | Add / toggle / edit / delete per-entry env vars |
| `x` | Export `env.sh` + relative `bin/` symlink farm |
| `o` / `y` | Open in `$EDITOR` (suspends TUI cleanly) / copy path to clipboard |
| `M` / `L` | Cycle **6 built-in themes** / toggle **Language** (`zh` ↔ `en`) |
| `?` / `q` | Help overlay / Quit |

**Search syntax** (mix freely):
- `dbd` — fuzzy subsequence match on names (`db-dump.sh`)
- `@warn`, `@fav`, `@no-path`, `@script`, `@fail` — structured flag filters
- `#backup #db` — AND-ed tag filters

---

## 🔒 Security & Privacy Model

- **Multi-root dirfd `Guard` (`src/safety.rs`)**: On Unix, every write, atomic replace, `fchmod`, symlink, rename, copy, or tree removal anchors to an opened root directory fd and walks components with `openat(..., O_DIRECTORY | O_NOFOLLOW)`, mitigating TOCTOU symlink-swap races. `set_executable` only adds owner `+x` (`0o100`).
- **`0600` Atomic Private Writes**: `store/assets.json`, `store/index.json`, `env.sh`, `env.fish`, `aliases.sh`, `aliases.fish`, `init.sh`, `init.fish`, imported Compose `.env` files, and all backup files are created with owner-only `0600` permissions on Unix before atomic rename.
- **Secret Protection & OS Keyring**: `shshelf secret set <key>` forbids plaintext CLI argv (echo-disabled prompt or `--stdin`), zeroes buffers on drop, and supports `secret://<key>` references in Profiles without persisting plaintext to `env.sh`/`env.fish`. **Note**: masking + `0600` reduces local exposure but is *not* encryption at rest.
- **Plugin & Compose Safeguards**: Plugins require first-time & change SHA-256 trust confirmation (`shshelf plugin run --trust`); `shshelf compose up` warns on high-risk directives (`privileged`, `docker.sock`, sensitive host mounts) before execution. See [SECURITY.md](SECURITY.md) for the full security model.

---

## 🛠️ Configuration & Environment Variables

| Variable | Description |
|---|---|
| `SHSHELF_WORKSPACE` | Override global workspace path (default: sibling `../shshelf-workspace`) |
| `SHSHELF_THEME` | Override UI theme (`tokyo-night`, `catppuccin-mocha`, `gruvbox-dark`, `nord`, `dracula`, `solarized-light`) |
| `SHSHELF_LANG` | Override UI language (`zh` or `en`) |
| `SHSHELF_SYSTEM=1` | Include system directories (`/usr/bin`, etc.) during `$PATH` scan |
| `SHSHELF_NERD=1` | Enable Nerd Font icons (defaults to universal Unicode symbols) |

---

## 🏗️ Project Structure

```text
src/
├── main.rs        # CLI flags & entrypoint
├── cli.rs         # Unified CLI subcommands (asset/script/command/env/alias/compose/profile/doctor/secret/plugin/theme/lang/workspace/backup)
├── app.rs         # App state machine, filtering, navigation, profiles, trash
├── ui.rs          # Pure read-only 3-pane TUI rendering
├── event.rs       # Keyboard/mouse event loop & terminal suspend/restore
├── theme.rs       # 6 built-in color themes
├── i18n.rs        # Simplified Chinese & English localization
├── model.rs       # Scanning, shebang/# deps parsing, health checks, fuzzy scoring
├── rcfile.rs      # Read-only ~/.zshrc & ~/.bashrc parser
├── launch.rs      # Command builder, tmux / foreground runner, $EDITOR launcher
├── ops.rs         # env.sh/env.fish/init.sh/init.fish export, bin/ link farm, trash ops
├── plugins.rs     # Executable shshelf-* plugin discovery & runner
├── safety.rs      # Multi-root Guard & atomic 0600 writes
├── core/          # Unified Asset model, adapter, query, doctor health, secret & OS keyring
├── assets/        # Domain managers for Scripts, Commands, Environment, Aliases, Compose
└── storage/       # Global Workspace, JsonRepository, AssetIndex, Backup/Restore, Migration
tests/
└── integration_cli.rs  # End-to-end binary & bash/zsh shell integration tests
```

---

## 🤝 Contributing

Contributions of all kinds are welcome — bug reports, feature ideas, new themes, translations, and pull requests!

- 🐛 **Found a bug?** Open a [Bug Report](https://github.com/sh1j13/shshelf/issues/new?template=bug_report.md) with `shshelf --version`, your OS/terminal, and reproduction steps (please redact secrets or private rc contents).
- 💡 **Have an idea?** Start a [Feature Request](https://github.com/sh1j13/shshelf/issues/new?template=feature_request.md).
- 🔧 **Submitting a PR?**
  1. Fork the repository and create a topic branch (`git checkout -b feat/my-change`).
  2. Keep every filesystem write inside [`safety::Guard`](src/safety.rs) with a boundary test, keep tests host-independent, and keep `ui::draw` strictly read-only.
  3. Verify all four CI gates pass locally:
     ```bash
     cargo fmt --all -- --check
     cargo clippy --all-targets --all-features -- -D warnings
     cargo test --all-targets
     cargo build --release
     ```
  4. Open a pull request describing *what* changed and *why*.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full contributor guide.

---

## 📄 License

**shshelf** is open-source software licensed under the **[MIT License](LICENSE)** — `Copyright (c) 2026 5h1j13`.

| Permitted | Conditions | Limitations |
|---|---|---|
| ✅ Commercial use, modification, distribution, private use | ℹ️ Include the copyright & license notice | ⚠️ Provided *"as is"*, without warranty or liability |

See the full text in [LICENSE](LICENSE).

---
---

<a id="简体中文"></a>

# ◆ shshelf（简体中文）

> 终端里的**个人开发者环境管理器** — 用一个极速、克制的 Rust TUI & CLI，把脚本、`$PATH` 命令、环境变量、Shell 别名和 Docker Compose 项目统一收纳进全局工作空间，并且**绝不修改你的 `~/.zshrc` 或 `~/.bashrc`**。

[↑ 返回英文文档](#english)

## ✨ 为什么做 `shshelf`？

日常开发里，脚本散落在 `~/.local/bin`、`~/go/bin` 和各个项目目录下，`~/.zshrc` 里越堆越长的 `export` 和 `alias`，加上本地常用的 Docker Compose 编排目录——过两个月自己都忘了有哪些、加没加 PATH、依赖齐不齐、该怎么启动。

**`shshelf`** 提供了一套 **Yazi 风格三栏终端界面** + **完整 CLI 子命令**，用一个全局工作空间统一管理所有个人环境资产：

- 🛡️ **绝不污染系统配置**：`~/.zshrc`、`~/.bashrc` 只读不写；所有写入均受 `Guard` 多根边界强制约束，敏感数据与导出文件在 Unix 下以 **`0600`** 权限原子落盘。
- 📦 **五类核心资产统一管理**：**Scripts（脚本）**、**Commands（命令）**、**Environment（环境变量）**、**Aliases（别名）**、**Docker Compose** 共用同一套模型、分类、标签与搜索。
- 🎨 **内置 6 套主题 + 中英文双语**：界面内按 `M` 一键切换 6 套经典主题（`Tokyo Night` / `Catppuccin Mocha` / `Gruvbox Dark` / `Nord` / `Dracula` / `Solarized Light`）；按 `L` 一键切换 **简体中文 / English**。
- 🩺 **六大领域健康诊断中心（`doctor`）**：默认严格只读，按 `PASS / WARN / FAIL / SKIP` 覆盖 Workspace、Profile、Shell Loader、Secret 引用、Plugin 与 Compose 六大领域，并逐条给出可操作修复建议。
- 🔄 **备份、预览与安全恢复**：支持手动快照、备份列表、恢复差异预览校验，恢复前自动生成 `pre-restore` 保护备份；支持旧版数据自动迁移。
- 🐚 **原生多 Shell 集成**：同时支持 **Bash**、**Zsh** 与 **Fish**，生成 `init.sh` / `init.fish` 统一加载器与无扩展名 `bin/` 软链农场，并区分「目标 Profile」与「当前终端已加载 Profile」。

---

## 🧩 五类核心资产

| 图标 | 资产类型 | 管理边界 | 核心能力 |
|:---:|---|---|---|
| 📜 | **Scripts（脚本）** | 托管 / 索引 | 新建、复制/移动导入、编辑、回收站与恢复、首行 `#` 注释自动提取备注、健康检查、tmux/前台运行与参数历史 |
| ⚙️ | **Commands（命令）** | 只索引不托管 | 扫描 `$PATH` 并按规范路径去重、可用性检查、`--version` 探测（绝不复制或删除系统二进制） |
| 🔐 | **Environment（环境变量）** | 托管 | CRUD、命名 Profile（`dev`/`prod`）、`profile check` 与 `profile diff`、目标/已加载状态检测、`--secret` 禁止位置参数明文、脱敏（`••••••••`）、系统密钥环（`secret://`） |
| ⚡ | **Aliases（别名）** | 托管 | CRUD、支持 `sh` / `bash` / `zsh` / `fish` 区分，单独导出 `aliases.sh` 与 `aliases.fish`（带 Shell 条件守卫） |
| 🐳 | **Docker Compose** | 托管 | 完整项目目录原子导入（拒绝符号链接逃逸）、`yaml-rust2` 结构化解析（支持锚点与 `<<:` 合并）、四级静态风险扫描（`CRITICAL`/`HIGH`/`WARN`/`INFO`）、`up`/`stop`/`restart`/`ps`/`logs` |

---

## 📦 安装

### 预编译二进制（推荐）

前往 [GitHub Releases](https://github.com/sh1j13/shshelf/releases) 下载对应平台归档包：

| 平台 | 文件名 |
|---|---|
| Linux x86_64（静态 musl） | `shshelf-x86_64-unknown-linux-musl.tar.gz` |
| Linux aarch64（静态 musl） | `shshelf-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `shshelf-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `shshelf-aarch64-apple-darwin.tar.gz` |

```bash
sha256sum -c shshelf-<target>.tar.gz.sha256   # macOS 使用 shasum -a 256 -c
tar -xzf shshelf-<target>.tar.gz
install -m 755 shshelf ~/.local/bin/shshelf
```

> Linux 发行版为 **musl 静态链接**，不依赖 glibc 版本，Fedora / Ubuntu / Arch / Debian / Alpine 均可直接运行。

### 从源码编译

需要 **Rust 1.85+**（Edition 2024）：

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build --release
install -m 755 target/release/shshelf ~/.local/bin/shshelf
```

---

## 🚀 快速开始

### 启动 TUI

```bash
shshelf                                  # 启动三栏 TUI（默认简体中文 + Tokyo Night）
SHSHELF_THEME=gruvbox-dark shshelf       # 指定主题启动
SHSHELF_LANG=en shshelf                  # 以英文界面启动
```

### 常用 CLI 命令

```bash
# 1. 五类资产管理
shshelf script import ./deploy.sh --category ops --tags ci
shshelf env add APP_ENV production --profile prod
printf '%s\n' "$SECRET" | shshelf env add API_TOKEN --profile prod --secret --stdin
shshelf env list                          # 敏感变量默认隐藏为 ••••••••（--reveal 显示明文）
shshelf alias add gs "git status" --shell zsh
shshelf compose import ./nginx-stack --category infra
shshelf compose check nginx-stack         # 四级静态风险扫描（CRITICAL/HIGH/WARN/INFO）
shshelf compose up nginx-stack

# 2. Profiles、一致性检查、差异对比与多 Shell 集成（Bash / Zsh / Fish）
shshelf profile check prod                # 校验变量名、重复定义、secret:// 引用与同步状态
shshelf profile diff dev prod             # 对比两套 profile 的变量差异
shshelf profile init                      # 生成 init.sh 与 init.fish 统一加载器
shshelf profile status                    # 对比工作空间目标 Profile 与终端已加载 Profile
shshelf --export-env                      # 导出 env.sh 与 bin/ 无扩展名软链农场
shshelf alias export                      # 单独导出 aliases.sh
shshelf --export-fish                     # 导出 Fish 专用的 env.fish 与 aliases.fish

# 3. 诊断、备份恢复、主题、语言、系统密钥环与插件
shshelf doctor                            # 六大领域环境与安全诊断中心（默认只读）
shshelf backup create --label before-ops  # 创建带清单的手动备份
shshelf backup preview <backup-id>        # 恢复前差异预览与完整性校验
shshelf backup restore <backup-id> --yes  # 恢复（自动先创建 pre-restore 保护备份）
shshelf theme list && shshelf theme set nord
shshelf lang list  && shshelf lang set zh
shshelf secret status                     # 检测系统密钥环（Linux secret-tool / macOS security）
shshelf plugin list                       # 展示来源、信任状态、SHA-256 前缀与最近执行
shshelf plugin verify <name>              # 校验规范路径与 SHA-256（篡改时返回非零退出码）
shshelf plugin run <name> --restricted    # Linux Bubblewrap 沙箱原型（不可用时失败关闭）
```

### 接入你的 Shell（完全自主可控）

`shshelf` 从不自动修改你的 rc 文件。如需在终端生效，手动添加**一行**即可：

```bash
# ~/.zshrc 或 ~/.bashrc
source /你的工作空间路径/shshelf-workspace/init.sh
```

```fish
# ~/.config/fish/config.fish
source /你的工作空间路径/shshelf-workspace/init.fish
```

之后在终端内随时执行 `shshelf-reload` 即可重载最新环境与别名。

---

## ⌨️ TUI 快捷键与搜索

| 快捷键 | 作用 |
|---|---|
| `j` / `k` 或 `↑` / `↓` | 列表移动 / 预览滚动 / 选择环境变量 |
| `h` / `l` 或 `←` / `→` | 在 **列表 / 预览 / 元数据** 三栏间切换焦点 |
| `Tab` / `Shift+Tab` | 切换顶部标签页（全部 / 收藏 / 脚本 / PATH / 环境变量） |
| `Enter` / `Shift+Enter` | 在 **tmux** 新窗口运行 / **前台运行**（记录耗时与退出码） |
| `R` | 带参数运行（`↑`/`↓` 调出历史参数） |
| `X` | 一键 `chmod +x` 修复脚本执行权限 |
| `/` 或 `s` | 模糊搜索 + `@flag` 结构化过滤（`@warn` `@fav` `@no-path`）+ `#标签` |
| `f` / `n` / `t` / `c` | 收藏 / 编辑多行备注 / 编辑标签 / 自定义启动命令 |
| `a` / `D` / `T` | 新建脚本 / 移入回收站 / 打开回收站面板（30 天自动清理） |
| `P` / `p` | 打开 Profile 面板 / 快速切换到下一个 Profile |
| `E` / `Space` / `e` / `d` | 新增 / 开关 / 修改 / 删除当前条目的环境变量 |
| `x` | 导出 `env.sh` 与相对路径 `bin/` 软链农场 |
| `o` / `y` | 用 `$EDITOR` 打开（安全挂起恢复 TUI） / 复制路径到剪贴板 |
| `M` / `L` | 循环切换 **6 套内置主题** / 切换 **简体中文 ↔ English** |
| `?` / `q` | 帮助弹窗 / 退出 |

---

## 🔒 安全边界与隐私说明

- **多根 dirfd `Guard` 防 TOCTOU（`src/safety.rs`）**：Unix 下所有写入、原子替换、`fchmod`、软链、移动、复制与删树均锚定在授权根目录 fd 上逐级 `openat(..., O_DIRECTORY | O_NOFOLLOW)`，杜绝路径替换竞争；`set_executable` 仅增加属主执行位（`0o100`）。
- **Unix `0600` 原子私有写入**：`store/assets.json`、`store/index.json`、`env.sh`、`env.fish`、`aliases.sh`、`aliases.fish`、`init.sh`、`init.fish`、导入的 Compose `.env` 及所有备份文件均以 `0600` 权限原子落盘。
- **Secret 保护与系统密钥环**：`shshelf secret set <key>` 禁止命令行明文参数（改用无回显输入或 `--stdin`），支持在 Profile 中使用 `secret://<key>` 引用而不落盘明文；插件首次或变更运行需 SHA-256 信任确认；Compose `up` 执行前提供静态高风险提示。完整安全模型请参阅 [SECURITY.md](SECURITY.md)。

---

## ⚙️ 环境变量配置

| 环境变量 | 说明 |
|---|---|
| `SHSHELF_WORKSPACE` | 覆盖全局工作空间路径（默认项目同级 `../shshelf-workspace`） |
| `SHSHELF_THEME` | 覆盖内置主题（`tokyo-night` / `catppuccin-mocha` / `gruvbox-dark` / `nord` / `dracula` / `solarized-light`） |
| `SHSHELF_LANG` | 覆盖界面语言（`zh` 简体中文 / `en` English） |
| `SHSHELF_SYSTEM=1` | 扫描 `$PATH` 时一并包含 `/usr/bin` 等系统目录 |
| `SHSHELF_NERD=1` | 启用 Nerd Font 图标（默认通用 Unicode 符号，无字体依赖） |

---

## 🤝 贡献指南

非常欢迎任何形式的贡献 —— 包括问题反馈、功能建议、新主题配色、文档完善与代码 PR！

- 🐛 **反馈 Bug**：前往 [提交 Bug Report](https://github.com/sh1j13/shshelf/issues/new?template=bug_report.md)，附上 `shshelf --version`、操作系统与终端类型及复现步骤（请勿粘贴真实密钥或私人 rc 配置）。
- 💡 **功能建议**：前往 [提交 Feature Request](https://github.com/sh1j13/shshelf/issues/new?template=feature_request.md) 讨论需求与设计。
- 🔧 **提交 Pull Request**：
  1. Fork 本仓库并创建特性分支（`git checkout -b feat/my-change`）。
  2. 遵守项目核心约定：所有文件写入必须经过 [`safety::Guard`](src/safety.rs) 并附带越界测试；单元测试不依赖宿主机环境；`ui::draw` 保持纯只读渲染。
  3. 提交前确保本地四道 CI 门禁全部通过：
     ```bash
     cargo fmt --all -- --check
     cargo clippy --all-targets --all-features -- -D warnings
     cargo test --all-targets
     cargo build --release
     ```
  4. 发起 Pull Request，简明说明改动内容与原因。

更多细节请参阅完整的 [CONTRIBUTING.md](CONTRIBUTING.md)。

---

## 📄 开源许可证

**shshelf** 基于 **[MIT License](LICENSE)** 开源发布 — `Copyright (c) 2026 5h1j13`。

| 允许 | 条件 | 声明 |
|---|---|---|
| ✅ 商业使用、修改、分发、私人使用 | ℹ️ 保留原始版权与许可声明 | ⚠️ 按"原样"提供，不附带任何明示或暗示担保 |

完整许可条款请参阅 [LICENSE](LICENSE)。

<div align="center">
<sub>如果 <b>shshelf</b> 帮你理清了散落的脚本与环境，欢迎点一颗 ⭐ Star 支持一下！</sub>
</div>
