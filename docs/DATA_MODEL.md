# 数据模型

> 现状 + 目标。Sprint 02 已落地统一模型（`src/core/asset.rs`）；`Entry` 仍在扫描与 UI 中使用，
> Sprint 04–07 逐步迁移到 `Asset`。

---

## 1. 现状（v0.1.0）

### 运行时条目 `Entry`（不持久化）

```rust
pub struct Entry {
    pub id: String,                  // 持久化键，见 §3
    pub name: String,
    pub kind: Kind,                  // Script/Symlink/Binary/Directory/Variable/Alias
    pub path: PathBuf,
    pub origin: Option<PathBuf>,     // 软链本体 / rc 文件
    pub executable: bool,
    pub in_path: bool,
    pub size: u64,
    pub modified: Option<i64>,       // Unix 秒
    pub path_dir: Option<PathBuf>,
    pub source: Source,              // Path / ScriptDir(dir) / Rc(file)
    pub auto_note: Option<String>,
    pub line_no: Option<usize>,      // rc 行号（仅展示）
    pub raw_def: Option<String>,     // rc 原始行
    pub health: Health,
}
```

### 用户元数据 `Meta`（持久化，键为 entry id）

```rust
pub struct Meta {
    pub note: String,
    pub tags: Vec<String>,
    pub command: String,             // 自定义启动命令
    pub env: Vec<EnvVar>,            // { key, value, enabled }
    pub favorite: bool,
    pub last_run: Option<RunRecord>, // { at, duration_ms, exit_code: Option<i32>, args }
    pub param_history: Vec<String>,  // 最新在前，最多 10 条
}
```

### Store 文件 `.shshelf/store.json`

```json
{
  "version": 1,
  "entries": { "<id>": { /* Meta */ } },
  "watch_paths": [],
  "profiles": [{ "name": "dev", "description": "", "vars": [{ "key": "A", "value": "1", "enabled": true }] }],
  "active_profile": "dev",
  "trash": [{ "id": "<ts>-<hash>", "original": "/abs/path", "at": 0, "size": 0 }]
}
```

问题：

- `Entry` 是扫描产物，`Meta` 是用户数据，二者只在 `App` 里靠 id 关联；
  资产一旦扫描不到，元数据就变成孤儿（但保留）。
- `Kind` 混了两种语义：文件类型（Symlink/Binary/Directory）与资产类型（Script/Variable/Alias）。
- 没有统一的「资产」概念，加第五类资产要改动多处匹配。

---

## 2. 统一模型（Sprint 02 已落地）

实现位置：`src/core/asset.rs`；由 `src/core/convert.rs` 从 `Entry` + `Meta` 适配而来。

### 统一资产

```rust
pub struct Asset {
    pub id: AssetId,              // 稳定、不依赖行号
    pub name: String,
    pub description: String,      // 来自 Meta.note / auto_note
    pub asset_type: AssetType,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub status: AssetStatus,      // Ready / Warning / Unavailable / Unknown
    pub managed: bool,            // shshelf 是否托管其文件
    pub created_at: i64,
    pub updated_at: i64,
    pub data: AssetData,
}

pub enum AssetType { Script, Command, Environment, Alias, Compose }

pub enum AssetStatus { Ready, Warning, Unavailable, Unknown }

pub enum AssetData {
    Script(ScriptData),
    Command(CommandData),
    Environment(EnvironmentData),
    Alias(AliasData),
    Compose(ComposeData),
}
```

### 类型专属数据

```rust
pub struct ScriptData {
    pub file_path: PathBuf,
    pub interpreter: Option<String>,   // 取自 shebang
    pub working_directory: Option<PathBuf>,
    pub parameters: Vec<Parameter>,    // 命名参数（Sprint 08 使用）
}
// `command`（自定义启动命令）与 `env`（条目级变量）放在 Asset 的共享元数据里，
// 因为其它资产类型也可能需要，避免同一份配置存两处。

pub struct CommandData {
    pub executable_path: PathBuf,
    pub version: Option<String>,
    pub source: Option<String>,        // 来自哪个 PATH 目录
}

pub struct EnvironmentData {
    pub key: String,
    pub value: String,
    pub profile_id: String,            // 所属 profile
    pub enabled: bool,
    pub description: String,
    pub secret: bool,                  // UI 隐藏值
}

pub struct AliasData {
    pub alias_name: String,
    pub command: String,
    pub shell: String,                 // bash / zsh
    pub enabled: bool,
}

pub struct Profile { name, description, vars: Vec<ProfileVar> }
pub struct ProfileVar { key, value, enabled, description, secret }

pub struct ComposeData {
    pub project_name: String,
    pub project_path: PathBuf,
    pub compose_files: Vec<PathBuf>,
    pub services: Vec<String>,
}
```

### 设计原则（对应设计文档 5.7）

1. 每类资产有独立 ID。
2. 文件名不是唯一标识。
3. 统一元数据与类型专属数据分离。
4. 资产文件与资产元数据分离。
5. 扫描结果与用户管理信息分离。
6. 路径支持相对与绝对。
7. 数据格式带版本号，支持迁移。

---

## 3. ID 策略

`AssetId` 已实现（`src/core/asset.rs`），序列化为 `"<tag>:<key>"` 单字符串，可从字符串解析。

### 已发布的 ID 方案（`core::convert::asset_id`）

| 扫描来源 | AssetId |
|---|---|
| `scripts/` 脚本、软链、目录 | `script:<绝对路径>` |
| PATH 中的可执行文件 | `command:<绝对路径>` |
| shell 条目（变量） | `env:<profile>:<键>`，缺省 profile 为空串 |
| shell 条目（别名） | `alias:<shell>:<名称>`，shell 由 rc 文件名推断 |

每个资产同时把 v1 的条目 ID 存进 `legacy_ids`，v1 元数据按该键保存在
`assets.json` 的 `legacy_meta` 中，因此 ID 变更不会丢数据。

### 早期设计（保留）

| 来源 | ID |
|---|---|
| PATH | `path:<绝对路径>` |
| 项目脚本 | `script:<绝对路径>` |
| rc 定义 | `rc:<rc文件>:<kind>:<name>[#n]` |

缺陷：依赖绝对路径，目录搬迁后失联。

### 现状

`AssetId` 为显式类型，序列化为字符串，带类型前缀：

```text
script:<host>|<相对路径或绝对路径>       # 托管脚本偏相对（相对工作空间根）
command:<绝对路径>                       # 系统二进制天然唯一
env:<profile_id>:<key>                   # 变量在 profile 内唯一
alias:<shell>:<name>                     # 同名 alias 仅保留一个
compose:<工作空间内相对路径>             # 项目目录
```

迁移时必须保留旧 ID 的映射，见 `STORAGE.md`。

---

## 4. 序列化约定

- 全部 `serde` + `serde_json`；`#[serde(default)]` 覆盖所有新增字段，保证旧文件可读。
- 枚举用默认的外部标签形式（`{"Script": {...}}`），可在迁移中改为 `#[serde(tag = "type")]`，
  一旦发布就不得再随意变更。
- 时间统一为 Unix 秒 `i64`；UI 侧用 `chrono` 转本地时区。
- `Option<T>` 缺省即 `None`，不用空字符串表示「无」。

---

## 5. 测试要求

新增/修改数据结构时必须同时提交：

- 序列化往返测试（`serde_json::to_string` → `from_str` → 相等）。
- 旧版本 JSON 字符串可直接反序列化的兼容测试（内联 JSON 字面量，不读磁盘）。
- 迁移函数的逐级测试。
