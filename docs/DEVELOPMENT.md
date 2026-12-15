# 开发指南

面向在本仓库写代码的开发者（含 AI 助手）。命令、约束与常见陷阱。

---

## 1. 环境

Rust 1.85+，edition 2024。工具链默认装在项目本地 `.toolchain/`（不污染系统）。

```bash
./run.sh            # 构建（如需要）并启动
./run.sh dev        # cargo run，调试用
./run.sh test       # cargo test
./run.sh build      # release 构建
./run.sh clean      # cargo clean
```

`run.sh test` 不转发参数。跑单个测试或 fmt/clippy 时自行注入工具链：

```bash
export RUSTUP_HOME=$PWD/.toolchain/rustup
export CARGO_HOME=$PWD/.toolchain/cargo
export PATH=$PWD/.toolchain/cargo/bin:$PATH

cargo test fuzzy_score          # 按名字跑单个测试
cargo test model::tests         # 跑一个测试模块
cargo fmt --all
cargo clippy --all-targets -- -D warnings
```

## 2. 提交前必须通过

与 CI（`.github/workflows/ci.yml`）一致：

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
```

任何一项失败都不得进入下一轮迭代。

## 3. 不可破坏的约束

### 3.1 写入边界

所有写入必须经 `safety::Guard`：

```rust
guard.write(&path, bytes)      // 文件
guard.create_dir(&path)        // 目录
guard.symlink(&link, target)   // 软链（link 与 target 都要在边界内）
guard.remove(&path)            // 文件/软链
guard.set_executable(&path)    // chmod +x
```

`Guard` 会：anchoring 相对路径 → 词法归一化 `..` → 对最深的已存在祖先
`canonicalize` 解软链 → 末尾再做一次词法归一化 → `starts_with(root)`。

改动写入逻辑时，必须补一条「项目外路径被拒绝」的测试，参照 `safety::tests`。

> 已知例外：`store.rs` 的 trash 相关操作目前用 `std::fs::rename/copy/remove_file`，
> 前面有 `guard.allows()` 检查。这是 Sprint 03 要清理的技术债，不要照抄。

### 3.2 状态位置

当前（Sprint 03 起）：全局工作空间，默认 `<项目根的同级目录>/shshelf-workspace`，
`$SHSHELF_WORKSPACE` 可覆盖（测试必须用它隔离）。

```text
shshelf-workspace/
├── store/assets.json   # 资产元数据（schema_version = 2）
├── env.sh              # 生成，可再生成
├── bin/                # 脚本软链农场
├── assets/{scripts,compose}/
├── trash/ backups/ logs/
```

旧的 `<project>/.shshelf/store.json` 仍会被读取一次用于迁移，旧文件保留不删。

`Guard` 是多根的（工作空间 + 项目根），见 `Workspace::guard()`。
改动持久化结构时必须同时提供迁移函数 + 迁移测试，并提高 `schema_version`。

### 3.3 Entry ID 即持久化键

| 来源 | v1 条目 ID（`legacy_ids`） | v2 资产 ID |
|---|---|---|
| PATH 扫描 | `path:<绝对路径>` | `command:<绝对路径>` |
| 项目脚本 | `script:<绝对路径>` | `script:<绝对路径>` |
| rc 变量 | `rc:<rc文件>:env:<名称>` | `env:<profile>:<键>` |
| rc 别名 | `rc:<rc文件>:alias:<名称>` | `alias:<shell>:<名称>` |

备注、标签、收藏、启动命令、条目环境变量、运行历史都以 ID 为键。
**改 ID 格式 = 用户数据失联。** 必须迁移，不得直接换格式。

v1 → v2 的做法：v1 元数据原样存进 `assets.json` 的 `legacy_meta`（键是 v1 ID），
资产把自己的 v1 ID 记在 `legacy_ids` 里，查找时两者对照。

rc ID 刻意不含行号，这样编辑 rc 文件不会让备注孤儿化。

### 3.4 不谎报状态

- tmux 后台运行观察不到退出码 → 记为 `exit_code: None`（"▶ 运行中"），不是成功。
- 健康检查的 `Exists` 是注入的（`&dyn Exists`，闭包自动实现），测试不得依赖宿主机 PATH。
- 扫描用 `CachedExists` 缓存命令存在性。

### 3.5 测试自清理

文件系统测试用本地 `TempRoot` + `Drop` 删目录，不要往 `/tmp` 留垃圾。
见 `safety::tests::TempRoot`、`store::tests::TempRoot`。

## 4. 代码风格

- 注释解释 **why**，不解释 what。
- UI 中文字符串用中文；代码注释用英文。
- 渲染代码用 `saturating_sub` 等检查算术；窄终端曾导致 panic。
- 用户可控的文件系统路径不 `unwrap()`，错误经 `App::notify(..., true)` 变成 toast。
- `unicode-width` 锁在 `=0.2.0`（ratatui 要求），不要升级。
- `.cargo/config.toml` 指向国内镜像且被 gitignore，不要提交。

## 5. 领域约定

- **脚本**：第一行 `#!`，第二行 `# 一句话说明`（成为自动备注），可加
  `# deps: jq, ffmpeg`（也认 `# 依赖: ...`）。
- **env.sh**：只往 PATH 加一个目录 `.shshelf/bin/`，里面是去扩展名的相对软链；
  重名加父目录前缀（`dev-run`）；过期软链下次导出时清除。
- **运行命令优先级**：profile 变量 → 条目变量（同名条目覆盖）。
- **回收站**：`rename` 进 `.shshelf/trash/<id>/`；恢复拒绝覆盖；30 天自动清理。
- **健康检查只对脚本**：`path_dir_is_managed` 限定有脚本扩展名或有 shebang 的文件。

## 6. 新功能开发流程

1. 在 `docs/SPRINTS.md` 找到当前 Sprint 与任务。
2. 确认改动范围与验收标准（计划文档 §5.2 要求的输入）。
3. 实现 + 单测。
4. 跑 §2 的四条命令。
5. 数据结构有变 → 同时提交迁移 + 迁移测试 + 更新 `DATA_MODEL.md`。
6. 更新 `CHANGELOG.md`。
7. 按计划 §5.4 输出开发完成报告。
