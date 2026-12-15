# 数据存储、工作空间与迁移

> 状态：Sprint 03 已实施。本文件描述**当前**实现，并保留设计目标作为后续参照。

---

## 1. 工作空间位置（已定稿）

**决策：工作空间不是 XDG 目录，而是项目同级的一个独立文件夹。**

解析顺序（`storage::Workspace::resolve`）：

1. `$SHSHELF_WORKSPACE` —— 完全覆盖，测试用
2. `<项目根的父目录>/shshelf-workspace`
3. `$HOME/shshelf-workspace`（项目根没有父目录时的兜底）

本机默认值：`/home/mirror/项目/shshelf-workspace`。

这样做的理由：

- 一份数据服务所有运行目录，不再随 `$PWD` 变化。
- 工作空间与源码仓库分离，可以单独备份、单独移动。
- 不违背「不写项目外配置」的原则：写入范围由 `Guard` 显式列出。

### 目录结构

```text
shshelf-workspace/
├── store/assets.json      # 资产元数据（带 schema_version）
├── env.sh                 # 生成的 shell 片段
├── bin/                   # 去扩展名的相对软链农场
├── assets/scripts/        # 托管脚本（Sprint 04 开始使用）
├── assets/compose/        # 托管 Compose 项目（Sprint 10）
├── trash/                 # 回收站
├── backups/               # 迁移前与手动备份
└── logs/
```

旧的 `<project>/.shshelf/` 仍然会被读取一次用于迁移（见 §4）。

---

## 2. `Guard` 多根（已定稿）

**决策：方案 A —— Guard 持有允许写入的根集合。**

```rust
Guard::multi([workspace_root, project_root])   // Workspace::guard()
Guard::new(root)                               // 单根，测试与迁移用
```

- `allows()` 对每个根做 canonicalize 后 `starts_with` 判断，命中任一即允许。
- 仍保留完整防护：相对路径先锚定 → 词法归一化 `..` → 解析最深的已存在祖先的真实软链 → 末尾再归一化。
- 业务代码只持有 `Guard`，不感知根的个数。

项目根仍在集合里的原因：`scripts/` 目前位于项目内（Sprint 04 移到 `assets/scripts/` 之后再收紧）。

### 写入 API

| 方法 | 用途 |
|---|---|
| `write` | 普通写入（`env.sh` 等可再生成的文件） |
| `write_atomic` | 临时文件 + `fsync` + `rename`，`assets.json` 与 `store.json` 使用 |
| `create_dir` / `remove` / `symlink` / `set_executable` | 原有语义 |
| `rename` / `copy` / `remove_tree` | 两端都在允许根内才执行（回收站、恢复、清空） |

`store.rs` 中原先直接调用 `std::fs::rename/copy/remove_file/remove_dir_all/create_dir_all`
的位置现在全部改走这些方法。`docs/KNOWN_ISSUES.md` P1-1 已关闭。

---

## 3. 持久化格式

工作空间里**有两个不同的状态文件**，格式不同，不能共用路径：

| 文件 | 写入方 | 说明 |
|---|---|---|
| `store/assets.json` | `storage::JsonRepository` | 新格式，`schema_version = 2` |
| `store/store.json` | `store::Store`（旧） | v1 格式，迁移过渡期使用 |

早期实现把两者指向了同一个 `assets.json`，导致导入的旧数据被仓库层自己的保存覆盖。
现在路径分开，并有回归测试 `repository_and_legacy_store_use_different_files`。

`store/assets.json`：

```json
{
  "schema_version": 2,
  "assets": { "script:/abs/path/a.sh": { /* Asset */ } },
  "profiles": [ { "name": "dev", "description": "", "vars": [] } ],
  "active_profile": "dev",
  "trash": [ { "id": "…", "original": "…", "at": 0, "size": 0, "asset_id": null } ],
  "legacy_meta": { "<v1 条目 ID>": { /* v1 Meta */ } }
}
```

- 未知顶层字段通过 `#[serde(flatten)] unknown` 原样保留。
- 未知资产内字段通过 `Asset::extra` 原样保留。
- `schema_version` 高于程序支持值时**拒绝启动并提示升级**，不猜测。

写入始终原子：崩溃不会留下截断的 JSON。

---

## 4. 迁移

### 4.1 旧数据来源

`storage::migration::detect_legacy_store()` 查找 `<项目根>/.shshelf/store.json`，
`$SHSHELF_LEGACY_STORE` 可覆盖（测试用它把套件与真实工作空间隔离开）。

### 4.2 流程

```text
工作空间首次加载且 assets.json 不存在
  ↓
发现旧 store
  ↓
备份旧文件到 backups/<ts>-legacy/store.json
  ↓
解析为 LegacyStore（结构不符则报错，不写新格式）
  ↓
import_legacy：entries → legacy_meta，profiles/active_profile/trash 转换
  ↓
原子写入 assets.json
  ↓
旧文件保留不动
```

`legacy_meta` 里的键是 v1 的条目 ID。资产通过 `legacy_ids` 找回自己的元数据，
所以 ID 方案改变不会让备注、标签、运行历史失联。

### 4.3 Schema 升级

`migration::migrate(data, target)` 逐版本调用：

| 从 | 到 | 函数 |
|---|---|---|
| 0 / 1 | 2 | `v1_to_v2` |

升级前自动把现有 `assets.json` 备份到 `backups/<ts>-pre-migrate/`。
不支持降级：目标版本低于数据版本时直接报错。

### 4.4 旧 `Meta` 兼容

`model::Meta` 的 `last_run` 增加了 `cwd` / `profile` / `log`（全部 `#[serde(default)]`），
v1 文件无需改动即可反序列化。

---

## 5. 尚未实现（后续 Sprint）

- `history.json` 独立文件（当前 `last_run` + `param_history` 存在资产内）。
- 配置目录 `config.toml` / 快捷键绑定。
- 缓存目录与命令索引。
- 手动备份/恢复（Sprint 13）。
- 完整性检查（Sprint 13）。
- 托管脚本迁移到 `assets/scripts/`（Sprint 04）。
