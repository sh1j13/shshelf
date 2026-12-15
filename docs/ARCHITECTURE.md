# 架构与模块边界

> 本文件描述**当前代码**的真实结构，以及目标结构。两者不一致处会明确标注。
> 目标结构来自 `shshelf开发设计文档.md` 第 4、7 章。

---

## 1. 当前结构（v0.1.0，单 crate）

```text
src/
├── main.rs      CLI 解析；--list / --list-rc / --export-env / --profile
├── app.rs       App 状态；Tab / Focus / Mode / InputKind 状态机；筛选
├── event.rs     事件循环；按键分发；执行入口；终端挂起/恢复
├── ui.rs        全部渲染（纯读 App）
├── model.rs     Entry/Kind/Source/Meta/Profile/TrashItem；扫描；健康检查
├── rcfile.rs    rc 文件只读解析 → Entry
├── launch.rs    组命令；tmux / 前台；$EDITOR
├── store.rs     Store（旧持久化层）；profiles；trash；env.sh + bin 软链农场
├── core/        统一资产模型 asset.rs + Entry 适配器 convert.rs
├── storage/     Workspace / JsonRepository / migration
└── safety.rs    Guard 写入边界（多根）
```

依赖方向（单向，无环）：

```text
main ──┬──> app ──> store ──> model ──> safety
       │       │                ^            ^
       │       └──> storage ────┤            │
       ├──> event ──> launch ───┘            │
       └──> ui ──> app                       │
                    ^                        │
              rcfile ┘                core::convert ──> core::asset
```

`core` 不依赖 UI，也不依赖 `storage`；`storage` 依赖 `core` 与 `safety`。

规则：

- `ui` 只读 `App`，不写文件、不执行命令（唯一例外：`read_head` 读预览）。
- `model` 不依赖 `app` / `ui`。
- 所有写入经 `safety::Guard`。

---

## 2. 目标结构（V1.0）

按设计文档 7.1 拆分为分层模块：

```text
src/
├── main.rs
├── core/          Asset/AssetType/AssetData/AssetStatus/Error（不依赖 UI）
├── app/           状态与动作分发
├── ui/            布局、列表、详情、搜索、面板
├── discovery/     scripts / commands / environment / aliases / compose
├── managers/      各类资产的 CRUD
├── execution/     script / command / compose
├── environment/   profile / exporter / shell_integration
├── health/        script / command / compose
├── storage/       repository / store / backup / migration
└── history/       运行历史
```

### 分层职责

| 层 | 职责 | 禁止 |
|---|---|---|
| TUI | 绘制、输入、导航 | 直接读写文件、执行命令 |
| Application | 状态、动作分发、协调 | 直接读写 JSON、直接操作托管文件 |
| Core | 数据结构、领域规则、错误类型 | 依赖 UI |
| Services | 发现、管理、执行、环境、健康、历史 | 决定 UI 呈现 |
| Infrastructure | 文件系统、持久化、进程、Docker CLI | 业务规则 |

### 迁移路径（不推倒重来）

```text
✅ Sprint 02  core/asset.rs   新增统一模型 + adapter；Entry 暂留
✅ Sprint 03  storage/        Workspace、Repository、atomic write、migration
Sprint 04–06 managers/        按资产类型落 CRUD
Sprint 07–09 execution/ + environment/
Sprint 10–11 compose/         新增资产类型
Sprint 12    health/          统一健康检查
Sprint 13    storage/backup
Sprint 14    ui/ 拆分与体验优化
```

原则：**每一步都要能编译、能测试、能运行**。

---

## 3. 数据流

```text
discovery ──> Vec<Asset> ──> App.entries ──> App.filtered(索引) ──> App.selected
                                                        │
                                     ui::draw（只读）   │   event（变更）
                                                        ↓
                                              managers ──> storage ──> Guard
```

- `filtered` 存的是 `entries` 的下标，不是条目副本——减少拷贝，但要求 `entries` 重建时
  保持「按 id 重新定位选中项」（`App::refilter` 已实现）。
- 选中项用 **id** 锚定，不是下标，避免刷新后跳位。

---

## 4. 模块边界检查清单

改动时逐条自查：

- [ ] 新写入是否经过 `Guard`？
- [ ] 是否新增了 `std::fs::write/symlink/remove*` 直调？（除测试外不应出现）
- [ ] 是否改动了 entry ID 格式？若是，是否同时改了迁移？
- [ ] `ui.rs` 是否新增了文件系统或进程调用？
- [ ] 新增依赖方向是否成环？
- [ ] 是否为新增的纯逻辑补了不依赖宿主机的单测？
