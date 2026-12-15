# 已知问题

按计划文档的 P0–P3 分级。每轮结束更新。

最后更新：Sprint 03（2026-12-15），基线 `7b397a9` + Sprint 02/03 改动

---

## P0

无。v0.1.0 可构建、可运行、43 个测试全绿、fmt/clippy 干净。

---

## P1

### 1. ~~`store.rs` 多处写入绕过 `Guard`~~ — Sprint 03 已修复

改用 `Guard::rename` / `copy` / `remove_tree` / `create_dir`，两端都做边界检查。

### 2. ~~状态根随当前目录变化~~ — Sprint 03 已修复

固定工作空间 `../shshelf-workspace`（`$SHSHELF_WORKSPACE` 可覆盖）。

### 3. ~~`store.json` 写入非原子~~ — Sprint 03 已修复

`Guard::write_atomic`（临时文件 + fsync + rename），`assets.json` 与 `store.json` 均使用。

### 4. 无完整备份/恢复

- 迁移前已自动备份（`backups/<ts>-*/`），但没有手动备份、备份列表与恢复入口。
- 计划：Sprint 13。

---

## P2

### 5. 条目 ID 依赖绝对路径（部分缓解）

- 新模型已引入 `legacy_ids`，ID 变更时可以通过迁移找回元数据。
- 但托管脚本的 ID 目前仍是绝对路径；Sprint 04 移入 `assets/scripts/` 后改用工作空间相对路径。
- 未托管脚本只能跟绝对路径走，这是「只索引不托管」的固有代价。

### 6. `App::pending_profile_name` 是死字段

- 位置：`src/app.rs:203`，仅被置 `None`（`event.rs:232`），从未读取。
- 计划：Sprint 07 清理或接入新建 profile 流程。

### 7. `Store::watch_paths` 只写不读

- 位置：`src/store.rs:25`、`seed_watch_paths`。UI 无任何使用。
- 计划：Sprint 05 接入（作为 Commands 的候选扫描目录）或删除。

### 8. 目录类条目执行会报错

- `Kind::Directory` 按 Enter 生成 `'<目录>'`，bash 报 "Is a directory"。
- 计划：Sprint 08 执行前按类型校验并提示。

### 9. `app.rs` 筛选逻辑无测试

- `flags_match` / `tags_match` / `refilter` 的排序与优先级没有单测。
- 计划：Sprint 07 先补测再改。

### 10. 两套并存的存储路径

- `storage::repository::JsonRepository`（新，`store/assets.json`，v2）与
  `store::Store`（旧，`store/store.json`，v1）都在维护；`App` 目前仍用旧的那套，
  新的一套只有测试覆盖。
- 两者路径已分开（曾经共用导致导入数据被覆盖，已修复并有回归测试）。
- 计划：Sprint 04–07 把 `App` 切到 Repository，然后删除 `store::Store`。
- 在此之前，改持久化逻辑要同时确认两处，别只改一处。

### 11. `ui.rs` / `event.rs` 无测试

- 按键路由与布局宽度计算无回归保护；历史上窄终端出过 panic。
- 计划：Sprint 07 补 `Mode` 状态机测试；Sprint 15 补手动验收清单。

---

## P3

### 12. 预览无截断提示

- `read_head` 固定 120 行，超过时不提示。

### 13. 搜索无结果无引导

- 仅显示「没有匹配项」。

### 14. 帮助弹窗与按键实现无自动一致性校验

- 当前一致，但改键时容易漂移。

### 15. 文档位置重复

- README 与根目录两份中文文档、`docs/` 三处描述同一内容，后续统一到 `docs/`。

### 16. 预览读取无大小上限

- 大文件靠 120 行限制，但不检查文件大小；极端情况下 `open` 本身没问题，属可接受风险，记录备查。
