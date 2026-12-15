# Sprint 计划与进度

上游来源：`shshelf产品迭代与项目管理计划.md`。本文件是**执行看板**：计划里的复选框
勾选状态以本文件为准，并在每轮结束时更新。

状态：`Backlog` → `Todo` → `In Progress` → `Testing` → `Done`（另有 `Blocked` / `Deferred` / `Cancelled`）

---

## 阶段一：代码审计与基础架构（Sprint 01–03）

### Sprint 01 — 现有项目审计

**状态：Done（文档已完成，代码零改动）**

| 任务 | 状态 |
|---|---|
| 检查项目结构与模块 | Done |
| 梳理功能清单 | Done |
| 检查数据结构与 Store 实现 | Done |
| 检查扫描、rc 解析、执行模块、TUI 布局 | Done |
| 记录现有问题（P0–P3） | Done |
| 标记可复用代码 | Done |
| 建立 `docs/` 文档体系 | Done |

交付物：`docs/AUDIT.md`（结构说明、功能清单、问题清单、复用清单、改造方案）、
`docs/ARCHITECTURE.md`、`docs/DATA_MODEL.md`、`docs/STORAGE.md`、`docs/TESTING.md`、
`docs/ROADMAP.md`、`docs/DEVELOPMENT.md`、`docs/KNOWN_ISSUES.md`。

验收自检：五个问题均可在 `AUDIT.md` 找到答案。✅
本轮不做大规模重构。✅

---

### Sprint 02 — 统一数据模型设计

**状态：Done**

| 任务 | 状态 |
|---|---|
| 定义 `Asset` | Done |
| 定义 `AssetType` / `AssetData` / `AssetStatus` | Done |
| 定义五种专属数据结构 | Done |
| 设计统一资产 ID 与 `legacy_ids` | Done |
| 标签与收藏关系统一 | Done |
| Schema Version 字段 | Done |
| 序列化/反序列化测试（含旧 JSON 兼容） | Done |

交付物：`src/core/asset.rs`、`src/core/convert.rs`（`Entry`+`Meta` → `Asset` 适配器）。
验收：五种资产可用同一结构保存与读取 ✅；新增类型只需扩展枚举与适配器 ✅。
**行为不变** ✅：UI 与执行路径继续用 `Entry`。

实现说明：

- `command`（自定义启动命令）与 `env`（条目级变量）放在 `Asset` 共享元数据，
  不放在 `ScriptData` 里 —— 其它资产类型也需要，避免双份真源。
- `Asset::extra` 用 `#[serde(flatten)]` 保留未知字段，旧 JSON 可直接读入。
- `AssetId` 序列化为 `"script:/path"` 这类单字符串，可往返解析。

---

### Sprint 03 — 全局工作空间与存储系统

**状态：Done（两项决策已确认：工作空间用项目同级目录，Guard 用方案 A 多根）**

| 任务 | 状态 | 说明 |
|---|---|---|
| 工作空间目录解析 | Done | `$SHSHELF_WORKSPACE` → `../shshelf-workspace` → `~/shshelf-workspace` |
| 全局工作空间初始化 | Done | `Workspace::init`，幂等 |
| 托管目录 | Done | `assets/scripts`、`assets/compose` 已建，Sprint 04 启用 |
| Storage 模块 | Done | `src/storage/` |
| Repository 接口 + JsonRepository | Done | `AssetRepository` + `JsonRepository` |
| 原子写入 | Done | `Guard::write_atomic`（临时文件 + fsync + rename） |
| 基础备份 | Done | 迁移前自动备份到 `backups/<ts>-*/` |
| Schema Version + v1→v2 迁移 | Done | 拒绝更高版本，支持 0/1 → 2 |
| 清理 `store.rs` 绕过 Guard 的写入 | Done | 新增 `Guard::rename/copy/remove_tree` |
| Guard 多根 | Done | `Guard::multi`，工作空间 + 项目根 |

与计划的偏差：计划写的是 XDG 目录，实际按维护者决定改为项目同级的 `shshelf-workspace`。
配置目录与缓存目录尚未实现，留到需要时（当前无配置文件可选）。

验收：首次运行自动创建工作空间 ✅；重启后数据仍在 ✅（原子写入）；
旧 store 可迁移且原文件保留 ✅（`backups/` 中留副本）。

本轮发现并修复的缺陷：

- `Paths::for_workspace` 与 `JsonRepository` 指向同一个 `assets.json`，导致导入的 v1 数据
  被仓库层保存覆盖。现在旧 Store 写 `store/store.json`，仓库写 `store/assets.json`，
  并加了回归测试。
- 仓库层测试会读到宿主机真实的 `.shshelf/store.json`。新增 `$SHSHELF_LEGACY_STORE`
  覆盖，测试套件用不存在的路径隔离。

---

## 阶段二：核心资产管理（Sprint 04–06）

| Sprint | 主题 | 状态 | 备注 |
|---|---|---|---|
| 04 | Scripts 托管管理（导入/复制/移动/编辑/回收站） | Backlog | Sprint 03 已完成，可开工 |
| 05 | Commands 发现与管理（去重/版本/可用性） | Backlog | |
| 06 | Environment 与 Alias 管理（CRUD、启用停用） | Backlog | Alias 写入需要新存储位置 |

## 阶段三：执行与环境工作流（Sprint 07–09）

| Sprint | 主题 | 状态 | 备注 |
|---|---|---|---|
| 07 | 统一搜索与 TUI 优化 | Backlog | 需先补筛选逻辑测试 |
| 08 | 统一执行引擎与运行历史 | Backlog | 历史需独立存储 |
| 09 | Profiles 与 Shell 集成 | Backlog | 区分「目标 Profile」与「已加载」 |

## 阶段四：Docker Compose（Sprint 10–11）

| Sprint | 主题 | 状态 |
|---|---|---|
| 10 | Compose 项目托管（发现/导入/服务列表） | Backlog |
| 11 | Compose 操作管理（up/stop/restart/ps/logs） | Backlog |

## 阶段五：体验与稳定性（Sprint 12–14）

| Sprint | 主题 | 状态 |
|---|---|---|
| 12 | 统一健康检查 | Backlog |
| 13 | 数据备份与恢复 | Backlog |
| 14 | TUI 与产品体验完善 | Backlog |

## 阶段六：测试与发布（Sprint 15–16）

| Sprint | 主题 | 状态 |
|---|---|---|
| 15 | 全面测试与问题修复 | Backlog |
| 16 | V1.0 发布 | Backlog |

---

## 复盘模板（每轮结束填写）

```text
Sprint XX 复盘
1. 完成内容
2. 未完成内容
3. 新发现的问题
4. 技术债务
5. 需求调整
6. 下一轮计划
7. 本轮回填到看板的状态
```
