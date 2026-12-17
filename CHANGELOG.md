# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [1.5.0] - 2026-12-17

### English — Stability & Developer Experience

#### Security & Reliability
- **Hardened Plugin Execution (`src/plugins.rs`)**:
  - Switched pre-execution verification to file-descriptor-anchored reading & SHA-256 hashing with Unix `(st_dev, st_ino)` identity checks, and rejected world-writable (`o+w`) plugin executables.
  - Added an opt-in Linux `--restricted` execution prototype powered by Bubblewrap (`bwrap --ro-bind / / --unshare-net --die-with-parent`). Fails closed if `bwrap` is missing or on non-Linux platforms — never silently downgrades to normal user privileges.
  - Added optional companion `<plugin>.manifest.json` metadata display in `shshelf plugin verify`, explicitly distinguishing informational metadata from cryptographic signatures.
- **Structured Docker Compose Parser & 4-Level Risk Scanner (`src/assets/compose.rs`)**:
  - Replaced line-based scanning with pure-Rust `yaml-rust2` behind a decoupled `ComposeProject` / `ComposeService` model supporting YAML 1.2 anchors/aliases, `<<:` merge keys, multi-line strings, and long-syntax volumes (strictly read-only; never modifies original files).
  - Upgraded static risk classification to `CRITICAL` / `HIGH` / `WARN` / `INFO` (covering `privileged`, `docker.sock`, sensitive host mounts, `network_mode: host`, dangerous `cap_add`, `security_opt: unconfined`, plaintext likely-secret env vars, `user: root`, `:latest` images, and YAML syntax errors). `HIGH` and `CRITICAL` findings require confirmation or `--yes` before `compose up`.

#### Added & Improved
- **6-Domain Doctor Diagnostic Center (`src/core/health.rs`)**: Expanded `shshelf doctor` (strictly read-only by default) with `PASS / WARN / FAIL / SKIP` checks across **Workspace** (leftover `.tmp-`/`.staging-` files & `0600` permissions), **Profile**, **Shell Loader**, **Secret References** (never prints secret values), **Plugins**, and **Compose**.
- **Profile Consistency Validation (`shshelf profile check`)**: Validates profile existence, POSIX key syntax, duplicate definitions, `secret://` reference formatting, and terminal sync state.
- **Release Engineering & Bilingual Docs**: Added tag-vs-`Cargo.toml` version verification, native binary smoke tests, `cargo-audit` / `cargo-deny` CI checks (`deny.toml`), and full English + Simplified Chinese documentation across `README.md`, `GUIDE.md`, `SECURITY.md`, and `CONTRIBUTING.md`.

---

### 简体中文 — 稳定性与开发者体验升级

#### 安全与可靠性
- **插件执行安全增强（`src/plugins.rs`）**：
  - 执行前改为 fd 锚定读取与 SHA-256 校验，复核 Unix `(st_dev, st_ino)` 文件身份，并拒绝具有全局可写权限（`o+w`）的插件文件。
  - 新增可选 Linux `--restricted` 受限执行原型（基于 Bubblewrap `bwrap` 只读根挂载 + `--unshare-net`）；当 `bwrap` 不可用或处于非 Linux 平台时一律失败关闭，绝不静默降级为普通权限。
  - 支持读取可选伴随元数据清单 `<plugin>.manifest.json`，并在 `shshelf plugin verify` 中明确区分“清单元数据”与“未签名（仅 SHA-256 内容校验）”。
- **Docker Compose 结构化解析与四级风险扫描（`src/assets/compose.rs`）**：
  - 引入纯 Rust 解析库 `yaml-rust2`，建立与底层库解耦的内部模型 `ComposeProject` / `ComposeService`，原生支持 YAML 1.2 锚点/别名、`<<:` 合并键展开、多行字符串与长语法 volumes，解析全程只读不修改原始文件。
  - 风险分类升级为 `CRITICAL` / `HIGH` / `WARN` / `INFO`（覆盖 `privileged`、`docker.sock`、敏感宿主机挂载、`network_mode: host`、`cap_add`、`security_opt: unconfined`、明文敏感 env、`user: root`、`:latest` 镜像与 YAML 语法错误），`HIGH`/`CRITICAL` 项在 `compose up` 前强制确认或 `--yes`。

#### 新增与改进
- **Doctor 六大领域诊断中心（`src/core/health.rs`）**：`shshelf doctor`（默认严格只读）扩展覆盖 **Workspace**（含 `.tmp-`/`.staging-` 残留与 `0600` 权限）、**Profile**、**Shell Loader**、**Secret 引用**（绝不输出明文）、**Plugin** 与 **Compose** 六大领域，并给出逐条修复建议。
- **Profile 一致性校验（`shshelf profile check`）**：校验 Profile 存在性、变量名合法性、重复定义、`secret://` 引用格式与当前终端同步状态。
- **发布工程与全套中英双语文档**：Release workflow 增加 Tag 与 `Cargo.toml` 版本一致性硬门禁、原生平台 Smoke Test、自动提取双语发布说明；CI 接入 `cargo-audit` 与 `cargo-deny`（`deny.toml`）；`README.md`、`GUIDE.md`、`SECURITY.md` 与 `CONTRIBUTING.md` 全面升级为中英双语。

## [1.4.2] - 2026-12-17

### Security

- **环境变量 `--secret` 输入加固**：`shshelf env add <key> --secret` 与更新敏感变量的 `shshelf env set` 禁止通过命令行位置参数传入明文，强制使用无回显交互输入或 `--stdin`/`--prompt`，且错误输出绝不回显敏感值。
- **终端回显失败关闭**：`EchoGuard::disable()` 改为先保存 `stty -g` 状态并返回 `Result`，当无法关闭终端回显时直接中止读取（Fail-Closed），退出时恢复原终端设置。

### Added & Improved

- **插件信任管理命令与列表增强**：新增 `shshelf plugin trust <name> [--yes]`、`shshelf plugin untrust <name>`、`shshelf plugin verify <name>`；`shshelf plugin list` 展示来源、文字信任状态、SHA-256 摘要前缀、最近执行结果与规范路径。
- **Doctor 环境与安全诊断报告**：`shshelf doctor` 新增 `[PASS]`/`[WARN]`/`[FAIL]`/`[SKIP]` 分级环境与安全诊断（版本平台、`$SHELL`、敏感文件 `0600` 权限检查、系统密钥环状态、已信任插件 SHA-256 完整性校验与修复建议）。
- **Compose 扫描与测试覆盖强化**：Compose 静态风险扫描附带 `[service]` 上下文并提示未展开的 YAML 锚点/别名/合并语法（`&` / `*` / `<<:`）；补充 Guard 中间目录并发切换测试与只读 `store/` 恢复异常测试。
- **用户手册**：新增 [GUIDE.md](./GUIDE.md) 涵盖快速入门、Managed/Indexed 边界、五类资产管理、Profile 与多 Shell 集成、插件开发与故障排查。

## [1.4.1] - 2026-12-17

### Added

- **TUI 首次启动引导弹窗（`Mode::Onboarding`）**：首次创建工作空间打开 TUI 时居中展示欢迎引导，说明工作空间路径、Managed/Indexed 边界、只读系统 rc 承诺、Shell 接入命令与常用快捷键；支持在引导弹窗内直接按 `M` 实时预览主题、按 `L` 切换简体中文/English，按 `Enter`/`Esc` 关闭后持久化记住不再弹出。

## [1.4.0] - 2026-12-17

**Security Hardening & Reliability** 正式版本（Sprint 09–13）：全面加固 Secret、文件系统 Guard、文件权限、插件与 Compose 安全，提升异常恢复可靠性并扩展跨平台与多 Shell CI 验证。

### Security

- **Secret 输入与 macOS Keychain 加固（SEC-01 / SEC-02）**：`shshelf secret set <key>` 禁止命令行位置参数明文传值，改为终端无回显输入或 `--stdin` 管道，新增 `SecretString` 与 `zeroize_bytes` 内存清零；macOS 后端改为 `security -i` stdin 批处理模式，明文不进入子进程 argv。
- **Guard TOCTOU 加固（SEC-03）**：Unix 下全部 9 项 `Guard` 写入/权限/删除/移动/复制/软链/删树操作重构为基于授权根目录 fd 的 `openat(..., O_DIRECTORY | O_NOFOLLOW)` 与 `*at`/`fchmod` 系统调用，附多线程并发软链替换攻击测试。
- **文件权限最小化（SEC-04）**：`Guard::set_executable` 由 `| 0o755` 改为仅添加属主执行位 `| 0o100`，不再意外扩大 group/other 权限。
- **插件信任与防替换（SEC-05）**：内置纯 Rust SHA-256 校验，首次运行陌生插件或路径/内容变更时要求确认（非交互需 `--trust`），执行前二次校验防替换，并记录执行历史（`shshelf plugin history`）。
- **Compose 静态风险提示（SEC-06）**：新增 `shshelf compose check` 与 `compose up` 执行前静态风险扫描（`privileged`、`docker.sock`、敏感宿主机挂载、`network_mode: host`、明文敏感 env），高风险配置需确认或 `--yes`。
- **`secret://` 引用联动（SEC-07）**：支持 `secret://<key>` / `secret://<profile>:<key>` 引用，`env.sh`/`env.fish` 生成运行时按需密钥环拉取，明文不落盘，解析失败明确报错绝不静默为空。

### Added & Improved

- **可靠性（Sprint 10）**：Compose 导入改为隐藏暂存目录 + 校验后原子 `rename` 提交（失败自动回滚，`.env` 保持 `0600`）；Backup/Restore 增加恢复后数据与索引一致性复检；补充只读目录与并发原子写入测试；统一 `RunStatus` 语义。
- **跨平台与多 Shell CI（Sprint 11）**：`.github/workflows/ci.yml` 扩展为 `ubuntu-latest`（含 `zsh` + `fish` 真实集成测试）+ `macos-latest` 双平台矩阵；补充极端终端尺寸 resize 渲染测试。
- **用户体验与文档（Sprint 12–13）**：`shshelf doctor` 输出逐条可操作修复建议；新增 `shshelf workspace init` 首次初始化引导；新增 `SECURITY.md`。
- 单元测试 134 → 147，集成测试 4 组（含真实 Bash / Zsh / Fish 集成测试），总计 151 个测试全绿。

## [1.3.1] - 2026-12-17

### Fixed

- 补全英文模式（`en`）下顶部副标题/搜索提示、中栏预览字段、右栏详情标签及 Profile/回收站面板的剩余中文文案，消除中英文混显。

## [1.3.0] - 2026-12-17

### Added

- **中英文双语切换**（`src/i18n.rs`）：内置 `zh`（简体中文，默认）与 `en`（English）。
- 支持在 TUI 中按 `L` 一键切换语言并持久化到工作空间，也可通过 `shshelf lang list|set <zh|en>` 或 `$SHSHELF_LANG=en|zh` 环境变量指定。

## [1.2.0] - 2026-12-17

### Added

- **内置 6 套默认 TUI 主题**（`src/theme.rs`）：`tokyo-night`（默认）、`catppuccin-mocha`、`gruvbox-dark`、`nord`、`dracula`、`solarized-light`。
- 支持在 TUI 中按 `M` 一键循环切换并持久化到工作空间，也可通过 `shshelf theme list|set <name>` 或 `$SHSHELF_THEME` 环境变量指定。

## [1.1.0] - 2026-12-17

完整能力增强版：Profiles 与 Shell 统一加载器、Profile 差异比较、五类资产统一健康检查、Fish Shell 支持、系统密钥环接入与轻量插件机制。

### Added

- **Profiles 与 Shell 统一集成**：`shshelf profile init` 生成 `init.sh`（bash/zsh）与 `init.fish`（Fish）加载器（带 `shshelf-reload` 函数）；`env.sh` / `env.fish` 导出 `SHSHELF_ACTIVE_PROFILE`，`shshelf profile status` 清晰区分「目标 Profile」与「当前终端已加载 Profile」。
- **Profile 差异比较**：`shshelf profile diff <p1> <p2> [--reveal]` 对比两套 Profile（合并 `Profile::vars` 与托管环境变量资产），敏感变量默认脱敏显示。
- **统一健康检查（`shshelf doctor`）**：`core::health` 将健康检查从脚本扩展到全部五类资产（Script / Command / Environment / Alias / Compose），支持 `--update` 回写资产状态。
- **Fish Shell 支持**：支持 `alias --shell fish`、`--export-fish` 与 `alias export --fish`，原子写入 `0600` 权限的 `env.fish` 与 `aliases.fish`。
- **系统密钥环接入（`shshelf secret`）**：`core::keyring` 适配 Linux `secret-tool`（GNOME Keyring / KDE Wallet）与 macOS `security` CLI，密码经 stdin 传递不落命令行，保持零 C 依赖与 musl 静态编译兼容，无密钥环环境优雅降级。
- **轻量插件机制（`shshelf plugin`）**：`plugins` 模块自动发现 `<workspace>/plugins/shshelf-*` 与 `$PATH` 中的可执行插件，执行时自动注入 `SHSHELF_WORKSPACE` 与 `SHSHELF_VERSION`。

## [1.0.0] - 2026-12-17

首个正式版本（M3 里程碑）：五类核心资产统一管理、全局工作空间、备份与安全恢复、三栏 TUI 与完整 CLI、以及端到端集成测试。

### Added

- **端到端集成测试与多 Shell 实测**（Sprint 08）：新增 `tests/integration_cli.rs`，针对编译产物实测五类资产跨目录访问、`0600` 文件权限、备份预览与恢复、旧版 v1 `store.json` 迁移，以及真实 `bash` / `zsh` 加载 `env.sh` 与 `aliases.sh`。
- **CI 增强**：`.github/workflows/ci.yml` 自动安装 `zsh`，在每次 PR / 推送时验证双 Shell 集成。

### Changed

- 全面校对并更新 `README.md` 与安装、CLI、安全边界、项目结构文档，与 `v1.0.0` 实现保持一致。

## [0.4.0] - 2026-12-17

工作空间完善与 TUI 交互统一版本（M2 里程碑）。

### Added

- **全局工作空间完善**（Sprint 06）：
  - **资产索引**：`storage::index` 在每次保存后自动刷新 `<workspace>/store/index.json`（只保存轻量摘要与统计，绝不含环境变量值），并提供 `shshelf workspace status` / `reindex`。
  - **手动备份与安全恢复**：`storage::backup` 与 `shshelf backup create|list|preview|restore` 支持带清单的手动快照、备份列表、恢复差异预览与合法性校验、恢复前自动生成 `pre-restore` 保护备份，以及旧 schema 版本自动迁移。
  - **权限收紧与敏感信息保护**：`Guard::write_atomic_private` 在 Unix 下以 `0600` 权限原子写入 `assets.json`、`index.json`、`env.sh`、`aliases.sh` 与备份文件；`core::secret` 提供敏感脱敏与日志过滤，TUI Profile 面板与 Toast 默认隐藏敏感变量值（注意：隐藏显示与 `0600` 权限不等于加密存储，系统密钥环接入留待 Post-1.0）。
- **TUI 交互完善**（Sprint 07）：
  - **统一托管资产展示**：TUI 启动与刷新时同时扫描 `<workspace>/assets/scripts/` 并投影托管的环境变量（敏感值脱敏）、别名与 Compose 项目，五类资产均可统一浏览与搜索。
  - **空状态、搜索引导与首次启动提示**：搜索无结果与空分类提供操作指引，首次创建工作空间时弹出快捷键引导，超长文件预览在 120 行处显示截断提示。
  - **右侧详情增强**：展示资产的「托管/索引」状态与分类信息。
- 单元测试 113 → 127（新增 `app` 筛选/状态机/脱敏单测、`ui` 极窄终端全模式渲染测试，以及旧 `Health` 缺 `deps` 与旧 v1 资产缺 `category` 的迁移回归测试）。

### Changed

- 恢复「`ui::draw` 纯读 `&App`」架构约束，将 `ensure_preview_loaded()` 移入事件循环。
- 阻止直接运行目录或环境变量条目（未配置自定义启动命令时给出中文提示，不再触发 bash `Is a directory` 报错）。
- 清理死字段 `App::pending_profile_name`。

## [0.3.0] - 2026-12-17

架构一致性版本：彻底移除旧存储实现，建立五类核心资产的统一管理机制与 CLI 子命令。

### Added

- **统一资产管理与查询**（Sprint 05）：`core::query` 提供跨五类资产的统一筛选、模糊搜索、分类与标签聚合；`WorkspaceData` 提供统一的 `create_asset` / `upsert_asset` / `update_asset` / `delete_asset` 与类型边界校验。
- **五类资产管理模块**（`src/assets/`）：
  - **Scripts**：复制/移动导入到 `<workspace>/assets/scripts/`（移动导入受 `Guard` 边界保护）、编辑、回收站/彻底删除，并同步纳入 `bin/` 软链农场。
  - **Commands**：按规范路径去重发现 `$PATH` 命令、可用性检查与版本探测，严格保持只索引不托管。
  - **Environment**：托管环境变量 CRUD、启用/停用、敏感标记与默认脱敏显示，同步导出到 `env.sh`。
  - **Aliases**：托管别名 CRUD、支持 `sh` / `bash` / `zsh` 区分，单独导出到 `<workspace>/aliases.sh`（带 Shell 运行时守卫）。
  - **Compose**：目录级导入到 `<workspace>/assets/compose/`（拒绝符号链接逃逸）、零依赖 YAML 服务列表解析，以及 `up` / `stop` / `restart` / `ps` / `logs` 生命周期执行与运行记录。
- **CLI 子命令**（`src/cli.rs`）：新增 `asset` / `script` / `command` / `env` / `alias` / `compose` 子命令及 `--export-aliases` 选项。

### Changed

- **存储架构迁移**（Sprint 04）：`App` 只通过 `JsonRepository` 读写
  `store/assets.json`，备注/标签/收藏/命令/变量/运行记录全部按 `AssetId` 存取，
  旧 ID 经 `legacy_ids` / `legacy_meta` 桥接，迁移不丢数据。
- v0.2.0 工作空间内的 `store/store.json` 会在首次启动时自动导入（先备份）。
- 删除旧的 `store::Store`；`env.sh` 导出与回收站操作移入 `ops` 模块，
  仍全部经 `Guard` 写入，环境变量名校验保留。
- 单元测试 82 → 113。

## [0.2.0] - 2026-12-15

基础架构版本：统一资产模型、全局工作空间、原子持久化与旧数据迁移。

### Added

- **统一资产模型**（Sprint 02）：`core::asset` 定义 `Asset`、`AssetType`、`AssetData`、
  `AssetStatus` 以及五种类型专属数据；`core::convert` 把扫描到的 `Entry` + `Meta`
  适配成 `Asset`。行为不变，UI 仍使用 `Entry`。
- **全局工作空间**（Sprint 03）：`storage::Workspace`，默认
  `<项目根同级>/shshelf-workspace`，`$SHSHELF_WORKSPACE` 可覆盖。
  一份数据服务所有运行目录。
- **持久化仓库**（Sprint 03）：`storage::repository` 的 `AssetRepository` 与
  `JsonRepository`，写入 `store/assets.json`，带 `schema_version`，未知字段原样保留。
- **数据迁移**（Sprint 03）：启动时自动发现旧的 `/.shshelf/store.json`，
  先备份到 `backups/<ts>-legacy/` 再导入；v1 元数据保存在 `legacy_meta`，
  资产通过 `legacy_ids` 找回，ID 方案变化不再丢数据。
- **多根写入边界**：`Guard::multi`，工作空间与项目目录同时受保护。
- `Guard::write_atomic`（临时文件 + fsync + rename）、`rename`、`copy`、`remove_tree`。

### Changed

- 状态根不再跟随当前目录：工作空间固定，重启与换目录都读同一份数据。
- `Store` 与 `assets.json` 的写入改为原子替换，崩溃不会留下截断的 JSON。
- `store.rs` 中所有 `std::fs` 直写改为走 `Guard`（P1 技术债清零）。
- `env.sh`/软链农场移到工作空间（`bin/` 与 `env.sh`），旧路径仅用于迁移。
- 单元测试 43 → 82。

### Notes

- 当前同时存在两套存储路径：`storage::repository`（新）与 `store::Store`（旧）。
  `App` 仍用旧的那套，Sprint 04–07 逐步切换并删除旧实现。
- 配置目录、缓存目录、手动备份/恢复尚未实现。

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
