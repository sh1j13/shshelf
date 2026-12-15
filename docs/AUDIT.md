# 现状审计（Sprint 01）

> 审计对象：commit `7b397a9`（v0.1.0）
> 审计日期：2026-12-15
> 原则：本轮只记录现状，**不重构代码**。

本文件回答 Sprint 01 验收标准要求的五个问题，并给出后续 Sprint 的技术改造基线。

---

## 1. 当前已经实现什么

### 代码规模

| 文件 | 行数 | 职责 |
|---|---:|---|
| `src/ui.rs` | 1108 | 全部渲染：三栏、页签、弹窗、profiles、回收站 |
| `src/model.rs` | 1016 | 条目模型、扫描、健康检查、模糊匹配、shebang/deps 解析 |
| `src/store.rs` | 977 | JSON 持久化、env.sh 导出、profiles、回收站 |
| `src/app.rs` | 783 | 应用状态、筛选、导航、动作 |
| `src/event.rs` | 761 | 事件循环、按键分发、执行入口 |
| `src/safety.rs` | 390 | 写入边界 `Guard` |
| `src/rcfile.rs` | 263 | rc 文件只读解析 |
| `src/launch.rs` | 251 | 组命令、tmux / 前台执行、编辑器 |
| `src/main.rs` | 194 | CLI 解析与非 TUI 子命令 |
| 合计 | 5743 | 单 crate，无 `lib.rs` |

### 功能清单

| 能力 | 状态 | 实现位置 |
|---|---|---|
| PATH 扫描（用户目录） | ✅ | `model::scan_path` / `path_dirs` |
| 递归扫描 `scripts/` | ✅ | `model::scan_script_dir` |
| rc 文件解析（export/alias） | ✅ 只读 | `rcfile::parse_text` |
| 条目去重（按 canonical path） | ✅ | `App::reload` |
| 收藏 / 备注 / 标签 | ✅ | `Store` + `Meta` |
| 自动备注（首行 `#` 注释） | ✅ | `model::extract_auto_note` |
| Shebang 解析（含 `env -S`） | ✅ | `model::parse_shebang` |
| `# deps:` 依赖声明 | ✅ | `model::declared_deps` |
| 健康检查（权限/解释器/依赖） | ✅ | `model::check_health` |
| 一键修权限 | ✅ | `App::fix_permissions` |
| 模糊搜索 + `@flag` + `#tag` | ✅ | `model::Query` / `App::refilter` |
| 三栏 TUI + 焦点切换 | ✅ | `ui::draw` / `event` |
| 五个页签 | ✅ | `app::Tab` |
| tmux / 前台执行 | ✅ | `launch` |
| 带参数执行 + 历史 | ✅ | `InputKind::RunArgs` |
| 运行记录（时间/耗时/退出码） | ✅ | `Meta::last_run` |
| 自定义启动命令 | ✅ | `Meta::command` |
| 单条目环境变量 | ✅ | `Meta::env` |
| Profiles（创建/切换/变量） | ✅ | `Store::profiles` |
| `env.sh` 导出 + `.shshelf/bin/` 软链农场 | ✅ | `Store::export_env_sh` |
| 回收站（移入/恢复/永久删除/30 天清理） | ✅ | `Store::trash_*` |
| 新建脚本（模板） | ✅ | `model::create_script` |
| `$EDITOR` 打开 | ✅ | `launch::run_editor` |
| 复制路径到剪贴板 | ✅ | `event::write_clipboard` |
| CLI：`--list` / `--list-rc` / `--export-env` / `--profile` | ✅ | `main.rs` |
| 写入边界 `Guard` | ✅ | `safety.rs` |

---

## 2. 哪些功能尚未实现

对照 `shshelf开发设计文档.md`，以下能力在代码中**完全不存在**：

| 设计能力 | 设计章节 | 现状 |
|---|---|---|
| 统一 `Asset` / `AssetType` / `AssetData` / `AssetStatus` | 5.1 | 只有 `Entry` + `Kind` + `Meta` |
| XDG 数据目录 / 全局工作空间 | 6.1–6.2 | 状态在 `<project>/.shshelf/` |
| Repository 抽象 | 7.10 | 无，`Store` 直接读写 |
| Schema 版本迁移 | 12 | 只有 `version: u32` 字段，无迁移逻辑 |
| 备份 / 恢复 | 13、Sprint 13 | 无 |
| 脚本导入（复制/移动入库） | 3.2、9.1 | 只能新建 + 扫描外部目录 |
| 脚本在线编辑 | 3.2 | 仅 `o` 调外部编辑器 |
| Command 版本查询 | 3.3 | 无 |
| Command 作为独立资产类型 | 3.3 | 与脚本混在 `Kind::Script/Binary` |
| 环境变量描述/时间戳/敏感值隐藏 | 3.4 | 无 |
| Profile 差异比较 / 导入导出 | 3.4 | 无 |
| Alias CRUD / 启用停用 / Shell 类型 | 3.5 | 仅只读展示 rc 中的定义 |
| Shell 集成文件（bash/zsh 加载器） | 10 | 只有 `env.sh`，无加载器 |
| 「目标 Profile」与「终端已加载 Profile」区分 | 3.4、9.3 | 无 |
| Docker Compose（全部） | 11 | 无 |
| 独立历史存储（cwd/Profile/日志引用） | 7.11 | 只有 `last_run` + 参数历史 |
| 命令/别名/Compose 健康检查 | 7.9 | 仅脚本健康检查 |
| 统一错误类型 / 日志 | 13 | 只有 `anyhow` + toast |
| 左栏导航（All/Scripts/…/Settings） | 8.2 | 顶部页签 |
| 搜索结果高亮 / 空状态引导 | 8.5、Sprint 07 | 无 |
| 首次启动引导 | Sprint 14 | 无 |

---

## 3. 哪些模块需要重构

按「是否阻塞后续 Sprint」排序：

| 优先级 | 模块 | 问题 | 目标 Sprint |
|---|---|---|---|
| P0 | `model::Entry` / `Kind` | 五类资产无法用统一结构表达；`Kind` 混杂文件类型与资产类型 | Sprint 02 |
| P0 | `store::Store` | 无 Repository 边界；`App` 直接持有 `Store` 并调其方法 | Sprint 02–03 |
| P0 | 路径与状态根 | 状态跟 `$PWD` 走，安装后每个目录一个 store | Sprint 03 |
| P1 | `store.rs` 的写入 | 见问题 1：多处 `std::fs` 绕过 `Guard` | Sprint 03 |
| P1 | `store.rs` 持久化 | 直接覆盖写，无原子替换；文件损坏即无法启动 | Sprint 03 |
| P1 | `event.rs` 执行分支 | 执行逻辑与按键处理耦合，无法扩展 Command/Compose | Sprint 08 |
| P2 | `ui.rs` | 1108 行单文件；详情面板按 `Kind` 硬编码 | Sprint 07/14 |
| P2 | `app.rs` | 筛选规则内联；页签语义与资产类型绑定 | Sprint 07 |

---

## 4. 哪些模块可以保留

**几乎全部可复用**，不需要推倒重来：

| 模块 | 复用方式 |
|---|---|
| `safety::Guard` + `lexical_normalize` | 原样保留，作为所有写入的唯一入口（补方法，不改语义） |
| `model` 的扫描/解析纯函数 | `scan_path`、`scan_script_dir`、`parse_shebang`、`declared_deps`、`extract_auto_note`、`fuzzy_score`、`Query` |
| `rcfile` | 原样保留；后续在其上加 Alias CRUD |
| `launch` | 保留 `shell_quote`、tmux/前台执行、编辑器；执行层在 Sprint 08 抽出 |
| `store` 的链接农场算法 | `sync_script_links` / `relative_from` 直接复用 |
| `ui` 的布局与组件 | 保留 `panel`、`draw_*`、`centered`、`textwrap`，逐步拆文件 |
| 43 个单元测试 | 全部保留，作为回归基线 |

---

## 5. 新旧数据如何兼容

现状：`.shshelf/store.json`，`version: 1`，结构为：

```json
{
  "version": 1,
  "entries": { "<id>": { "note": "...", "tags": [], "command": "",
                         "env": [], "favorite": false,
                         "last_run": null, "param_history": [] } },
  "watch_paths": [],
  "profiles": [ { "name": "dev", "description": "", "vars": [] } ],
  "active_profile": "dev",
  "trash": [ { "id": "...", "original": "...", "at": 0, "size": 0 } ]
}
```

迁移策略（Sprint 02/03 实施，需你确认，见报告「待决策」）：

1. **不改旧文件**：迁移时先复制为 `store.json.bak-<时间戳>`。
2. **按 `version` 逐级升级**：`migrations::migrate(store, from, to)`，每级一个纯函数 + 单测。
3. **元数据键仍是 entry ID**：现有 ID 格式（`script:` / `path:` / `rc:`）必须保留，否则用户的备注/标签/运行历史全部失联。
4. **路径可迁移**：若 Sprint 03 改为 XDG，需要把 `entries` 的元数据键映射到新资产 ID；建议保留原 ID 作为 `legacy_id`，首次启动时做一次性映射。
5. **失败不动原数据**：迁移失败则保留旧文件并在 UI 提示，不覆盖。

---

## 6. 现有问题清单

按计划中的 P0–P3 分级。

### P0

无。当前版本可构建、可运行、测试全绿。

### P1

1. **`store.rs` 多处直接使用 `std::fs` 写操作**，绕过 `Guard`：
   - `create_dir_all(bin_dir)`（L245）
   - `trash_file` 的 `rename`/`copy`/`remove_file`（L485–491）
   - `restore_trashed` 的 `rename`/`copy`/`remove_file`（L537–542）
   - `purge_trashed` 的 `remove_dir_all`（L562）

   每处前面都有 `guard.allows()` 检查，边界实际成立；但违反了「所有写入经过 Guard」的项目不变量，后续新增写入容易漏检。

2. **状态根跟随当前目录**。`Guard::detect_project_root()` 从 `current_exe()` 向上找 `Cargo.toml`，找不到就回退 `$PWD`。通过 `cargo install` 安装后，在不同目录启动会得到不同的 `.shshelf/`，元数据「消失」。

3. **`store.json` 写入非原子**。`Guard::write` 内部直接 `std::fs::write`，写一半崩溃会留下截断的 JSON；`Store::load` 解析失败直接返回错误，`App::new` 失败即程序退出，没有备份可回滚。

4. **无数据备份**。与设计文档 12.1「迁移前创建备份」冲突，Sprint 03 必须补。

### P2

5. **入口 ID 依赖绝对路径**。项目目录改名/移动后，`script:` / `path:` 前缀的 ID 全部失效，元数据静默丢失（rc ID 不受影响）。
6. **仓库没有 `docs/` 目录**，设计文档与计划停留在仓库根目录，未纳入文档体系。
7. **`App::pending_profile_name` 是死字段**（仅被置 `None`，从未读取）。
8. **`Store::watch_paths` 只写入不消费**，UI 中没有任何展示或使用。
9. **执行目录类条目**：`Kind::Directory` 的 PATH 条目按 Enter 会执行 bash 命令 `'<目录>'`，报 "Is a directory"。
10. **`app.rs` 的筛选逻辑零测试**：`flags_match` / `tags_match` / `refilter` 的优先级规则没有单测，Sprint 07 改动风险高。
11. **`ui.rs` / `event.rs` 零测试**，按键路由（`Mode` 状态机）无回归保护。

### P3

12. 预览固定读 120 行，无「文件更大」提示。
13. 搜索无结果仅显示「没有匹配项」，无下一步引导。
14. 帮助弹窗为静态文本，与 `event.rs` 实际按键可能漂移（当前一致，但无测试约束）。
15. `README` 与根目录两份中文文档存在重复描述，后续应统一到 `docs/`。

---

## 7. 第一版技术改造方案

不做大爆炸式重构，按 Sprint 推进：

```text
Sprint 02  core/asset.rs
           新增 Asset / AssetType / AssetData / AssetStatus
           用 adapter 从现有 Entry 构造 Asset —— 不删 Entry，UI 继续可用
           纯新增 + 序列化单测，零行为变更

Sprint 03  storage/
           Guard::write 增加 write_atomic（临时文件 + rename）
           trash_file 等改为 Guard 方法
           Workspace（XDG 目录解析，可用 SHSHELF_HOME 覆盖以便测试）
           Repository trait + JsonRepository 实现
           migration v1 → v2（保留 legacy_id）

Sprint 04+  在 Repository 之上做 CRUD，逐步把 App 从 Store 解耦
```

关键约束：

- `Guard` 的语义（只允许项目根内写入）在 Sprint 03 必须重新定义——因为 XDG 目录在项目外。**需你确认方案**，见报告。
- 每次数据结构变更都必须同时提交迁移函数与迁移测试，否则不算完成。

---

## 8. 验收自检

| 问题 | 答案位置 |
|---|---|
| 当前已经实现什么？ | §1 |
| 哪些功能尚未实现？ | §2 |
| 哪些模块需要重构？ | §3 |
| 哪些模块可以保留？ | §4 |
| 新旧数据如何兼容？ | §5 |

本轮**未修改任何业务代码**，仅新增 `docs/` 文档。
