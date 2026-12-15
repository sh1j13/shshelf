# 测试策略与现状

---

## 1. 运行

```bash
./run.sh test                     # 全部
cargo test model::tests           # 单模块
cargo test fuzzy_score            # 单个测试（需先注入 .toolchain，见 DEVELOPMENT.md）
```

提交前四条门禁：`fmt --check`、`clippy -D warnings`、`test --all-targets`、`build --release`。

---

## 2. 现状：82 个单元测试

| 模块 | 数量 | 覆盖 |
|---|---:|---|
| `core::asset::tests` | 8 | ID 往返/拒绝未知类型/键内冒号、Asset JSON 往返、缺省字段、未知字段保留、五种类型全部序列化、运行历史上限 |
| `core::convert::tests` | 6 | 脚本→Script、不健康→Warning、二进制→Command、rc 别名→Alias(shell 推断)、rc 变量→Environment、空备注回落自动备注 |
| `storage::workspace::tests` | 4 | 目录树创建、幂等、多根 guard、环境变量覆盖 |
| `storage::repository::tests` | 7 | 保存/加载往返、首次加载建空文件、拒绝更高 schema、旧 schema 迁移并备份、未知顶层键保留、legacy_id 查找、五种类型往返 |
| `storage::migration::tests` | 6 | 旧元数据逐字保留、profile/trash 导入、0/1→2 收敛、拒绝降级、旧 Meta 可读、仅 version 的空旧库 |
| `storage::migration::import_tests` | 1 | 读→备份→导入→保存→重载端到端 |
| `safety::tests` | 18 | 边界、`..` 逃逸、软链、多根、原子写入、`rename`/`copy`/`remove_tree` 的越界拒绝 |
| `model::tests` | 15 | 自动备注、shellcheck 指令跳过、模糊评分、Query 解析、shebang 变体、deps（中英）、健康检查三例、尺寸格式化 |
| `model::scan_tests` | 1 | 非可执行脚本被标记 |
| `store::tests` | 3 | 去扩展名软链、重名前缀、过期软链清理 |
| `store::run_tests` | 3 | 运行记录与参数历史、空参数不入历史、历史上限 10 |
| `store::profile_trash_tests` | 9 | profile 切换/禁用变量/覆盖不改状态/删除激活项、trash 往返/越界拒绝/永久删除/30 天/恢复冲突 |
| `launch::tests` | 2 | shell 引号、命令拼接含环境变量 |
| `rcfile::tests` | 2 | 顶层解析忽略缩进与条件分支、ID 不随行号变化 |

### 测试基础设施

- `TempRoot`（`safety`、`store` 各一份）：建临时目录，`Drop` 时删除。
- `Exists` 注入：健康检查用闭包模拟 PATH，不依赖宿主机。
- 所有文件系统测试只碰 `std::env::temp_dir()` 下的自有目录。

---

## 3. 缺口

| 缺口 | 风险 | 补测 Sprint |
|---|---|---|
| `app.rs` 筛选逻辑（`flags_match` / `tags_match` / `refilter` 优先级） | 高（Sprint 07 大改） | 07 |
| `app.rs` 导航与选中锚定（id 保持） | 中 | 07 |
| `event.rs` 按键路由（`Mode` 状态机） | 中 | 08 |
| `model::create_script` 路径校验（`..`、绝对路径、重名） | 高（安全相关） | 04 |
| `store::Sync_script_links` 相对路径在目录搬迁后仍有效 | 低 | 04 |
| `rcfile` 更多语法（`export A=1 B=2`、`alias a='x' b='y'`） | 低 | 06 |
| ~~迁移 v1 → v2~~ | 已补（`storage::migration::tests`） | 03 ✅ |
| ~~原子写入~~ | 已补（`safety::tests::atomic_write_*`） | 03 ✅ |
| 备份/恢复往返 | 高 | 13 |
| `Workspace::resolve` 的真实默认路径（不设环境变量） | 中 | 03 后续 |
| 集成测试（真实临时工作空间端到端） | 中 | 15 |
| TUI 手动验收清单 | — | 15 |

---

## 4. 集成测试约定（Sprint 15）

- 用 `SHSHELF_WORKSPACE` 指向临时目录，绝不触碰真实工作空间。
- 每个用例独立工作空间，`Drop` 清理。
- 不调用真实 `docker`、`tmux`：外部命令经注入或跳过（标注 `#[ignore]`）。
- 端到端路径：创建工作空间 → 导入脚本 → 搜索 → 执行 → 记录历史 → 备份 → 恢复 → 校验。

---

## 5. 手动验收（Fedora）

| 场景 | 检查点 |
|---|---|
| Bash / Zsh | rc 解析、`source env.sh`、alias 生效 |
| 权限 | 644 脚本标 `⚠`，`X` 修复 |
| 依赖 | `# deps: jq` 缺失时标红 |
| Profile | 切换后 `env.sh` 内容变化，条目变量覆盖 profile |
| 回收站 | 移入、恢复、冲突拒绝、永久删除 |
| 窄终端 | 80×24、60×20 不 panic、不越界 |
| tmux | 有/无 tmux、会话内外 |
| 迁移 | 用 v1 store 启动，数据完整、旧文件保留 |
