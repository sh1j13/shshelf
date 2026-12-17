# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **全局工作空间完善**（Sprint 06）：
  - **资产索引**：`storage::index` 在每次保存后自动刷新 `<workspace>/store/index.json`（只保存轻量摘要与统计，绝不含环境变量值），并提供 `shshelf workspace status` / `reindex`。
  - **手动备份与安全恢复**：`storage::backup` 与 `shshelf backup create|list|preview|restore` 支持带清单的手动快照、备份列表、恢复差异预览与合法性校验、恢复前自动生成 `pre-restore` 保护备份，以及旧 schema 版本自动迁移。
  - **权限收紧与敏感信息保护**：`Guard::write_atomic_private` 在 Unix 下以 `0600` 权限原子写入 `assets.json`、`index.json`、`env.sh`、`aliases.sh` 与备份文件；`core::secret` 提供敏感脱敏与日志过滤，TUI Profile 面板与 Toast 默认隐藏敏感变量值（注意：隐藏显示与 `0600` 权限不等于加密存储，系统密钥环接入留待 Post-1.0）。
- 单元测试 113 → 121（含旧 `Health` 缺 `deps` 与旧 v1 资产缺 `category` 的迁移回归测试）。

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
