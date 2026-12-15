# shshelf 开发设计文档

**项目名称：** shshelf
**产品定位：** Personal CLI Workspace
**文档类型：** 产品需求与技术开发设计文档
**目标版本：** V1.0
**技术栈：** Rust、Ratatui、Crossterm、Serde
**首发平台：** Linux
**文档状态：** 开发基线草案

---

# 目录

1. 项目概述
2. 产品定位与设计原则
3. 产品范围与功能需求
4. 系统总体架构
5. 资产模型设计
6. 数据存储与目录设计
7. 核心模块设计
8. TUI 交互设计
9. 核心业务流程
10. Shell 环境集成设计
11. Docker Compose 集成设计
12. 数据迁移与兼容性
13. 错误处理与日志
14. 测试策略
15. 开发路线图
16. 版本验收标准
17. V1.0 暂不实现的功能

---

# 1. 项目概述

## 1.1 项目背景

Linux 用户在长期使用终端的过程中，会逐渐积累大量命令行资产：

- 自己编写的 Shell、Python 等自动化脚本。
- 安装在系统中的 CLI 工具。
- Shell 配置文件中的环境变量。
- 用户自定义 Alias。
- Docker Compose 项目及其配置文件。

这些资产通常分散在不同目录、配置文件和系统路径中。

用户需要记忆文件位置、命令名称、参数、环境变量和项目路径，缺乏统一的管理入口。

现有工具通常只解决其中某一个问题：

- 文件管理器负责浏览文件。
- fzf 负责模糊搜索。
- tmux 负责终端会话。
- direnv 负责目录级环境变量。
- Docker Compose 负责容器项目生命周期。

shshelf 希望将这些分散的命令行资产整合到统一的工作台中。

## 1.2 产品定义

shshelf 是一个面向 Linux 开发者和终端用户的个人命令行资产管理工作台。

通过统一发现、托管、组织、搜索、配置、执行和诊断，实现个人命令行工作环境的集中管理。

## 1.3 核心目标

用户通过一个入口完成以下操作：

1. 发现系统中的命令行资产。
2. 将个人资产导入 shshelf。
3. 统一组织和搜索资产。
4. 管理环境变量和 Alias。
5. 直接执行脚本和 Compose 项目。
6. 查看执行结果和历史。
7. 检查资产可用性。
8. 备份和恢复个人命令行工作环境。

---

# 2. 产品定位与设计原则

## 2.1 产品核心能力

shshelf 由五种核心能力组成。

### Discover：资产发现

自动发现：

- 用户脚本。
- PATH 命令。
- Shell 环境变量。
- Shell Alias。
- Docker Compose 项目。

### Organize：资产组织

支持：

- 分类。
- 标签。
- 收藏。
- 备注。
- 统一搜索。
- 资产详情。

### Execute：资产执行

支持：

- 脚本运行。
- 命令运行。
- 参数传递。
- 工作目录配置。
- Compose 操作。
- 执行历史。

### Configure：环境配置

支持：

- 环境变量管理。
- Alias 管理。
- Profile 创建和切换。
- Shell 集成。
- 环境配置导入和导出。

### Diagnose：状态诊断

支持：

- 脚本权限检查。
- Shebang 解释器检查。
- 依赖检查。
- CLI 工具可用性检查。
- Compose 配置检查。
- 执行结果记录。

## 2.2 核心设计原则

| 原则 | 说明 |
|---|---|
| Unified | 所有命令行资产统一管理 |
| Local-first | 数据优先保存在本地 |
| Managed-first | 用户资产默认集中托管 |
| Discoverable | 尽可能自动发现现有资产 |
| Actionable | 资产可以直接执行和管理 |
| Lightweight | 保持轻量、快速 |
| Non-intrusive | 不破坏用户原有 Shell 和系统配置 |
| Extensible | 为未来新增资产类型保留扩展能力 |

## 2.3 资产管理边界

必须区分两种对象：

**用户资产：** 由 shshelf 创建或托管，例如脚本、Compose 项目、环境配置和 Alias。

**系统资产：** 由 Linux 系统和软件包管理器管理，例如 git、docker、python3、nmap。

系统资产由 shshelf 发现和索引，但不接管其安装和卸载。

在 Fedora 环境下，系统软件的安装和卸载继续交给 DNF 或其他原生包管理器。

---

# 3. 产品范围与功能需求

## 3.1 首发资产范围

V1.0 管理五类资产。

| 资产类型 | 管理方式 | 核心能力 |
|---|---|---|
| Scripts | 托管 | 创建、导入、编辑、执行 |
| Commands | 索引 | 扫描、搜索、收藏、检查 |
| Environment | 托管 | 创建、编辑、Profile |
| Aliases | 托管 | 创建、编辑、Shell 集成 |
| Docker Compose | 托管 | 导入、管理、执行 |

## 3.2 Scripts 管理

### 功能需求

- 创建脚本。
- 导入现有脚本。
- 编辑脚本。
- 删除脚本。
- 回收站和恢复。
- 分类、标签和收藏。
- 脚本备注。
- 启动命令配置。
- 参数配置。
- 工作目录配置。
- 运行历史。
- 健康检查。

### 支持的脚本类型

初期支持：

- Bash。
- POSIX Shell。
- Python。
- 其他可以通过用户自定义启动命令执行的脚本。

### 脚本导入规则

默认采用复制导入：

1. 用户选择原始脚本。
2. shshelf 读取脚本信息。
3. 用户确认导入。
4. 复制到托管目录。
5. 创建资产元数据。
6. 保留原始文件不变。

用户可以在明确确认后选择移动导入。

### 验收标准

用户能够创建、导入、编辑、搜索和执行脚本，并在应用重新启动后保留所有元数据。

## 3.3 Commands 管理

### 功能需求

- 扫描 PATH。
- 获取命令名称。
- 获取可执行文件路径。
- 显示命令来源。
- 查询版本信息。
- 检查命令是否可用。
- 添加收藏。
- 添加备注。
- 快速执行。

### 设计边界

Commands 是索引型资产。

shshelf 不复制系统二进制文件，也不替代 DNF、RPM 等软件包管理系统。

### 验收标准

用户可以搜索系统中的命令，查看实际路径和基本信息，并快速执行常用命令。

## 3.4 Environment 管理

### 功能需求

- 创建环境变量。
- 编辑环境变量。
- 删除环境变量。
- 查看变量。
- 创建 Profile。
- 切换 Profile。
- Profile 差异比较。
- 导入和导出配置。
- 生成 Shell 环境文件。

### Profile 示例

- default
- dev
- prod
- security
- docker

### 变量结构

每个变量至少包含：

- 变量名称。
- 变量值。
- 所属 Profile。
- 启用状态。
- 描述。
- 创建和更新时间。

### 生效机制

shshelf 不能直接修改其父 Shell 的环境变量。

因此采用 Shell 集成方式：

1. shshelf 管理 Profile。
2. shshelf 生成环境配置文件。
3. 用户通过 Shell 集成命令加载配置。
4. Shell 应用相应环境变量。
5. shshelf 记录用户选择的目标 Profile。

需要区分：

- shshelf 保存的目标 Profile。
- 当前终端实际加载的 Profile。

二者不应被错误地视为同一个状态。

## 3.5 Aliases 管理

### 功能需求

- 创建 Alias。
- 编辑 Alias。
- 删除 Alias。
- 启用和停用。
- 分类、标签和收藏。
- 查看对应命令。
- 检查命令是否可用。
- 生成 Shell 集成文件。

### 示例

```bash
alias ll='ls -lah'
alias update='sudo dnf upgrade'
alias gs='git status'
```

Alias 由 shshelf 托管，Shell 集成负责将启用的 Alias 加载到当前终端。

## 3.6 Docker Compose 管理

### 功能需求

- 导入 Compose 项目。
- 创建 Compose 项目。
- 管理 Compose 文件。
- 显示服务列表。
- 启动项目。
- 停止项目。
- 重启项目。
- 查看容器状态。
- 查看日志。
- 检查 Compose 配置。

### 资产组织方式

Compose 项目应以目录为单位管理，而不是只复制单个 YAML 文件。

例如：

```text
compose/
└── nginx-stack/
    ├── compose.yaml
    ├── .env
    ├── config/
    └── README.md
```

导入项目时应保留相关配置文件和相对路径关系。

Compose 实际执行由 Docker Compose CLI 负责，shshelf 负责统一管理入口和操作流程。

---

# 4. 系统总体架构

## 4.1 架构分层

采用分层架构：

```text
┌───────────────────────────────┐
│          TUI Layer            │
│ Ratatui / Crossterm           │
├───────────────────────────────┤
│          Application          │
│ State / Actions / Navigation  │
├───────────────────────────────┤
│          Domain Core          │
│ Asset / Workspace / Models    │
├───────────────────────────────┤
│          Services              │
│ Discovery / Managers          │
│ Execution / Environment       │
│ Health / History              │
├───────────────────────────────┤
│          Infrastructure       │
│ Storage / Filesystem / Shell  │
│ Process / Docker CLI          │
└───────────────────────────────┘
```

## 4.2 分层职责

### TUI Layer

负责：

- 界面绘制。
- 用户输入。
- 页面导航。
- 资产列表。
- 详情面板。
- 状态显示。

不直接操作文件系统和执行系统命令。

### Application Layer

负责：

- 应用状态。
- 用户操作分发。
- 页面状态更新。
- 调用业务服务。
- 协调不同模块。

### Domain Core

负责：

- 核心数据结构。
- 资产类型。
- 工作空间定义。
- 领域规则。
- 统一错误类型。

### Services

负责：

- 资产发现。
- 资产管理。
- 命令执行。
- 环境配置。
- 健康检查。
- 历史记录。

### Infrastructure

负责：

- 文件系统。
- 数据持久化。
- 外部进程调用。
- Shell 文件生成。
- Docker CLI 调用。

---

# 5. 资产模型设计

## 5.1 统一资产模型

所有资产使用统一的元数据结构。

示意结构：

```rust
pub struct Asset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub asset_type: AssetType,

    pub tags: Vec<String>,
    pub favorite: bool,

    pub status: AssetStatus,
    pub managed: bool,

    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,

    pub data: AssetData,
}
```

资产类型：

```rust
pub enum AssetType {
    Script,
    Command,
    Environment,
    Alias,
    Compose,
}
```

资产状态：

```rust
pub enum AssetStatus {
    Ready,
    Warning,
    Unavailable,
    Unknown,
}
```

资产专属数据：

```rust
pub enum AssetData {
    Script(ScriptData),
    Command(CommandData),
    Environment(EnvironmentData),
    Alias(AliasData),
    Compose(ComposeData),
}
```

以上为设计示例，正式实现时应根据 Rust 版本、Serde 序列化方式和现有代码进行调整。

## 5.2 ScriptData

建议字段：

```rust
pub struct ScriptData {
    pub file_path: PathBuf,
    pub interpreter: Option<String>,
    pub working_directory: Option<PathBuf>,
    pub launch_command: Option<String>,
    pub parameters: Vec<Parameter>,
}
```

## 5.3 CommandData

```rust
pub struct CommandData {
    pub executable_path: PathBuf,
    pub version: Option<String>,
    pub source: Option<String>,
}
```

## 5.4 EnvironmentData

```rust
pub struct EnvironmentData {
    pub key: String,
    pub value: String,
    pub profile_id: String,
    pub enabled: bool,
}
```

环境变量值需要支持敏感信息的隐藏展示。

## 5.5 AliasData

```rust
pub struct AliasData {
    pub alias_name: String,
    pub command: String,
    pub shell: String,
    pub enabled: bool,
}
```

## 5.6 ComposeData

```rust
pub struct ComposeData {
    pub project_name: String,
    pub project_path: PathBuf,
    pub compose_files: Vec<PathBuf>,
    pub services: Vec<String>,
}
```

Compose 的运行状态应从 Docker 获取，不应将可能过期的状态作为永久事实存储。

## 5.7 数据模型原则

1. 所有资产拥有独立 ID。
2. 文件名不能作为唯一标识。
3. 统一元数据与类型专属数据分离。
4. 资产文件和资产元数据分离。
5. 系统扫描结果与用户管理信息分离。
6. 资产路径应支持相对路径和绝对路径。
7. 数据格式必须带版本号，支持未来迁移。

---

# 6. 数据存储与目录设计

## 6.1 数据根目录

建议遵循 Linux XDG Base Directory 规范。

应用数据：

```text
~/.local/share/shshelf/
```

应用配置：

```text
~/.config/shshelf/
```

缓存：

```text
~/.cache/shshelf/
```

## 6.2 推荐目录结构

```text
~/.local/share/shshelf/
│
├── assets/
│   ├── scripts/
│   └── compose/
│
├── environments/
│   ├── profiles/
│   └── aliases/
│
├── store/
│   ├── assets.json
│   ├── history.json
│   └── metadata.json
│
├── trash/
│
├── backups/
│
└── logs/
```

配置目录：

```text
~/.config/shshelf/
├── config.toml
└── keybindings.toml
```

缓存目录：

```text
~/.cache/shshelf/
├── command-index.json
└── discovery-cache.json
```

## 6.3 存储设计

第一阶段可以继续使用 JSON。

原因：

- Rust 和 Serde 集成简单。
- 数据容易检查和调试。
- 适合当前个人单用户场景。
- 迁移成本相对低。

但需要注意：

- 写入应采用临时文件加原子替换。
- 避免多个任务同时覆盖同一个 Store。
- 数据应带 Schema Version。
- 大型运行日志不宜全部塞进 assets.json。
- 缓存可以随时重建。
- 重要操作应有备份和恢复机制。

未来数据规模或查询复杂度明显增长后，再评估 SQLite，而不是现在就引入不必要的复杂度。

---

# 7. 核心模块设计

## 7.1 推荐 Rust 项目结构

```text
src/
│
├── main.rs
│
├── app/
│   ├── mod.rs
│   ├── state.rs
│   └── actions.rs
│
├── ui/
│   ├── mod.rs
│   ├── layout.rs
│   ├── navigation.rs
│   ├── assets.rs
│   ├── details.rs
│   ├── search.rs
│   └── components/
│
├── core/
│   ├── mod.rs
│   ├── model.rs
│   ├── asset.rs
│   ├── workspace.rs
│   └── error.rs
│
├── discovery/
│   ├── mod.rs
│   ├── scripts.rs
│   ├── commands.rs
│   ├── environment.rs
│   ├── aliases.rs
│   └── compose.rs
│
├── managers/
│   ├── mod.rs
│   ├── asset.rs
│   ├── script.rs
│   ├── command.rs
│   ├── environment.rs
│   ├── alias.rs
│   ├── compose.rs
│   └── workspace.rs
│
├── execution/
│   ├── mod.rs
│   ├── script.rs
│   ├── command.rs
│   └── compose.rs
│
├── environment/
│   ├── mod.rs
│   ├── profile.rs
│   ├── exporter.rs
│   └── shell_integration.rs
│
├── health/
│   ├── mod.rs
│   ├── script.rs
│   ├── command.rs
│   └── compose.rs
│
├── storage/
│   ├── mod.rs
│   ├── repository.rs
│   ├── store.rs
│   ├── backup.rs
│   └── migration.rs
│
└── history/
    ├── mod.rs
    └── manager.rs
```

## 7.2 App

职责：

- 应用状态管理。
- 用户操作分发。
- 模块之间的协调。
- 页面和选中资产状态管理。

不负责：

- 直接读写 JSON。
- 直接操作托管文件。
- 直接执行 Docker 命令。

## 7.3 UI

职责：

- 三栏布局。
- 资产列表。
- 资产详情。
- 搜索界面。
- Profile 面板。
- Compose 面板。
- 快捷键提示。

## 7.4 Core

职责：

- 统一资产模型。
- 工作空间模型。
- 数据类型定义。
- 错误类型。
- 领域规则。

Core 不依赖 UI。

## 7.5 Discovery

职责：

- 发现现有脚本。
- 扫描 PATH。
- 读取环境变量。
- 解析 Shell Alias。
- 发现 Compose 文件。

Discovery 负责发现，不负责擅自导入或移动资产。

## 7.6 Managers

职责：

- 资产创建。
- 资产导入。
- 资产编辑。
- 资产删除。
- 分类和标签。
- 收藏。
- 元数据更新。

## 7.7 Execution

职责：

- 启动脚本。
- 启动命令。
- 管理执行参数。
- 设置工作目录。
- 收集退出码。
- 管理运行状态。

## 7.8 Environment

职责：

- Profile 管理。
- 环境变量管理。
- Alias 管理。
- Shell 配置生成。
- Shell 集成状态。

## 7.9 Health

职责：

- 检查脚本权限。
- 检查解释器。
- 检查声明依赖。
- 检查命令可用性。
- 检查 Compose 配置。

## 7.10 Storage

职责：

- Store 读写。
- 数据持久化。
- 数据版本管理。
- 备份和恢复。
- 数据迁移。

## 7.11 History

职责：

- 运行时间。
- 运行参数。
- 退出码。
- 执行耗时。
- 相关资产 ID。
- 日志引用。

---

# 8. TUI 交互设计

## 8.1 主界面

采用 Yazi 风格的三栏布局。

```text
┌──────────────────────────────────────────────────────────┐
│ shshelf                         GLOBAL       Search  /   │
├──────────────┬───────────────────────┬───────────────────┤
│ NAVIGATION   │ ASSETS                │ DETAILS           │
│              │                       │                   │
│ All          │ docker-backup.sh      │ Name              │
│ Scripts      │ network-check.sh      │ docker-backup.sh  │
│ Commands     │ system-clean.sh       │                   │
│ Environment  │ python3               │ Type: Script      │
│ Aliases      │ git                   │ Status: Ready     │
│ Compose      │ DEV_API_URL           │                   │
│ Favorites    │                       │ Path              │
│              │                       │ Tags              │
│              │                       │ Description       │
├──────────────┴───────────────────────┴───────────────────┤
│ Enter Run   E Edit   Space Select   / Search   ? Help     │
└──────────────────────────────────────────────────────────┘
```

## 8.2 左侧导航

建议包括：

- All
- Scripts
- Commands
- Environment
- Aliases
- Compose
- Favorites
- Profiles
- Trash
- Settings

## 8.3 中间列表

展示：

- 名称。
- 资产类型。
- 收藏状态。
- 健康状态。
- 简要描述。

不同类型资产共享统一列表组件。

## 8.4 右侧详情

根据资产类型动态展示。

Script：

- 路径。
- 解释器。
- 参数。
- 工作目录。
- 标签。
- 运行历史。
- 健康状态。

Command：

- 命令名称。
- 实际路径。
- 版本。
- 可用状态。
- 备注。

Environment：

- 变量名称。
- 变量值。
- Profile。
- 启用状态。

Alias：

- Alias 名称。
- 命令内容。
- Shell。
- 启用状态。

Compose：

- 项目名称。
- 项目目录。
- Compose 文件。
- 服务列表。
- 容器状态。

## 8.5 交互原则

- 全局搜索始终可用。
- 高频操作可以使用快捷键。
- 低频功能使用独立弹窗。
- 操作结果要有明确反馈。
- 不同资产类型使用统一的操作逻辑。
- 不能要求用户记住大量快捷键才能完成基本任务。

---

# 9. 核心业务流程

## 9.1 资产导入

```text
用户选择文件
    ↓
Discovery 识别资产
    ↓
显示导入信息
    ↓
用户确认
    ↓
Asset Manager
    ↓
复制到托管目录
    ↓
创建元数据
    ↓
Storage 保存
    ↓
UI 刷新
```

## 9.2 脚本执行

```text
用户选择脚本
    ↓
查看脚本详情
    ↓
配置参数
    ↓
选择工作目录
    ↓
选择环境 Profile
    ↓
Execution Manager
    ↓
执行任务
    ↓
收集执行结果
    ↓
History Manager
    ↓
Storage 保存记录
```

## 9.3 环境 Profile 切换

```text
用户选择 Profile
    ↓
Environment Manager
    ↓
读取 Profile 配置
    ↓
生成环境文件
    ↓
用户通过 Shell 集成加载
    ↓
Shell 应用变量
    ↓
记录目标 Profile
```

## 9.4 Compose 操作

```text
用户选择 Compose 项目
    ↓
Compose Manager
    ↓
读取项目配置
    ↓
显示服务信息
    ↓
用户选择启动/停止/重启
    ↓
Execution Manager
    ↓
调用 Docker Compose
    ↓
获取执行结果
    ↓
更新界面状态
```

---

# 10. Shell 环境集成设计

## 10.1 支持范围

首期建议支持：

- Bash。
- Zsh。

其他 Shell 后续扩展。

## 10.2 集成目标

实现：

- 环境变量加载。
- Alias 加载。
- Profile 应用。
- 当前 Profile 显示。
- 用户配置重新加载。

## 10.3 设计原则

不要直接重写用户的 `.bashrc` 或 `.zshrc`。

推荐提供单独的 Shell 集成文件，由用户在 Shell 初始化文件中添加一条受控的 source 配置。

shshelf 管理自己的生成文件，不覆盖用户原有配置。

## 10.4 Profile 设计

Profile 应支持：

- 变量集合。
- Alias 集合或引用。
- 启用状态。
- 描述。
- Profile 继承关系（未来扩展）。

V1.0 可以先不实现复杂继承。

---

# 11. Docker Compose 集成设计

## 11.1 管理范围

shshelf 负责：

- 项目登记。
- 文件托管。
- 服务信息展示。
- 操作入口。
- 执行结果。
- 日志查看。

Docker Compose 负责：

- 容器创建。
- 容器运行。
- 容器停止。
- 镜像拉取。
- 网络和 Volume 管理。

## 11.2 推荐命令操作

```bash
docker compose -f compose.yaml config --quiet

docker compose -f compose.yaml up -d

docker compose -f compose.yaml stop

docker compose -f compose.yaml restart

docker compose -f compose.yaml ps

docker compose -f compose.yaml logs
```

实际执行时应通过参数数组调用外部程序，而不是将用户提供的路径和参数拼接成未经控制的 Shell 命令字符串。

## 11.3 V1.0 边界

不实现完整的 Docker Dashboard。

暂不提供：

- 镜像生命周期管理。
- Volume 管理。
- Docker 网络管理。
- 多主机容器管理。
- 容器编排。

---

# 12. 数据迁移与兼容性

当前项目已有 `.shshelf/store.json` 等旧版数据结构。

新版本需要建立明确的数据迁移机制。

## 12.1 迁移原则

1. 不直接覆盖旧数据。
2. 迁移前创建备份。
3. 迁移过程可以报告错误。
4. 迁移成功后再更新数据版本。
5. 失败时保留原始数据。
6. 对旧版无法识别的数据提供人工处理方式。

## 12.2 Schema Version

建议在 Store 中增加：

```json
{
  "schema_version": 1,
  "assets": []
}
```

未来修改结构时，通过迁移模块逐版本升级。

---

# 13. 错误处理与日志

## 13.1 错误分类

建议建立统一错误类型：

- StorageError
- DiscoveryError
- AssetError
- ExecutionError
- EnvironmentError
- ComposeError
- MigrationError

## 13.2 日志要求

记录：

- 应用启动和退出。
- 数据加载失败。
- 资产导入失败。
- 数据迁移结果。
- 脚本执行结果。
- Compose 操作结果。
- 外部命令失败信息。

不要将敏感环境变量明文写入普通日志。

---

# 14. 测试策略

## 14.1 单元测试

重点测试：

- Asset 模型序列化。
- Asset 类型识别。
- 标签和收藏。
- Store 读写。
- Profile 配置。
- Alias 解析。
- 命令路径解析。
- 迁移逻辑。

## 14.2 集成测试

重点测试：

- 脚本导入和恢复。
- PATH 扫描。
- Shell 配置加载。
- Profile 导出。
- Compose 项目导入。
- Compose 命令调用。
- 运行历史持久化。

## 14.3 手动验收

在 Fedora 环境中测试：

- Bash。
- Zsh。
- DNF 安装的常用 CLI。
- Docker Compose。
- 不同工作目录。
- 不同权限状态。
- 不同 Profile。

---

# 15. 开发路线图

## M0：基础架构

目标：建立五类资产共同使用的底层基础。

任务：

- [ ] 盘点现有代码。
- [ ] 设计统一 Asset 模型。
- [ ] 定义 AssetType 和 AssetData。
- [ ] 建立 Global Workspace。
- [ ] 建立 XDG 数据目录。
- [ ] 建立 Storage 和 Repository。
- [ ] 增加 Schema Version。
- [ ] 建立旧版数据迁移机制。
- [ ] 建立托管文件导入能力。

验收：

可以在新工作空间创建和保存资产，重新启动后能够恢复。

## M1：核心资产管理

目标：五类资产可以统一浏览和管理。

任务：

- [ ] Scripts CRUD。
- [ ] Commands Discovery。
- [ ] Environment CRUD。
- [ ] Aliases CRUD。
- [ ] Compose 项目导入基础能力。
- [ ] 统一列表。
- [ ] 统一搜索。
- [ ] 标签、分类和收藏。
- [ ] 资产详情面板。

验收：

五类资产能够在一个工作台中展示和搜索。

## M2：执行和环境

目标：建立实际使用闭环。

任务：

- [ ] Script Execution。
- [ ] Command Execution。
- [ ] 参数管理。
- [ ] 工作目录管理。
- [ ] 执行历史。
- [ ] Profile 管理。
- [ ] 环境变量导出。
- [ ] Bash 集成。
- [ ] Zsh 集成。
- [ ] Alias 加载。

验收：

用户能够搜索资产、配置环境并完成执行。

## M3：Compose 管理

目标：实现 Docker Compose 项目管理。

任务：

- [ ] Compose 项目导入。
- [ ] Compose 项目详情。
- [ ] 服务列表。
- [ ] 启动和停止。
- [ ] 重启。
- [ ] 状态查询。
- [ ] 日志查看。

验收：

用户可以在 shshelf 内完成常用 Compose 项目操作。

## M4：完善与发布

目标：达到 V1.0 可发布状态。

任务：

- [ ] 健康检查。
- [ ] 备份和恢复。
- [ ] 完善错误处理。
- [ ] 数据迁移测试。
- [ ] 性能测试。
- [ ] TUI 体验优化。
- [ ] 首次启动引导。
- [ ] 文档完善。
- [ ] Linux 发布包。

验收：

新用户可以安装、导入、组织、搜索、执行和恢复自己的命令行资产。

---

# 16. V1.0 验收标准

V1.0 必须达到以下目标：

| 编号 | 验收内容 |
|---|---|
| AC-01 | 可以创建全局工作空间 |
| AC-02 | 可以托管个人脚本 |
| AC-03 | 可以索引 PATH 命令 |
| AC-04 | 可以管理环境变量 |
| AC-05 | 可以管理 Alias |
| AC-06 | 可以管理 Compose 项目 |
| AC-07 | 可以统一搜索五类资产 |
| AC-08 | 可以统一管理标签和收藏 |
| AC-09 | 可以执行脚本和命令 |
| AC-10 | 可以管理 Profile |
| AC-11 | 可以查看运行历史 |
| AC-12 | 可以执行 Compose 常用操作 |
| AC-13 | 可以进行基础健康检查 |
| AC-14 | 可以备份和恢复数据 |
| AC-15 | 升级时可以迁移旧版数据 |

---

# 17. V1.0 暂不实现的功能

为了控制项目复杂度，以下内容暂时不纳入首发版本：

- 云端同步。
- 多用户协作。
- 企业级权限管理。
- 插件市场。
- 在线脚本市场。
- 复杂任务编排。
- 定时任务平台。
- 完整项目级工作空间。
- 多主机 Docker 管理。
- 自动安装和卸载系统软件。

这些能力可以作为后续版本探索。

---

# 最终产品目标

shshelf 的最终目标不是再造一个文件管理器、终端模拟器或者 Docker Dashboard。

它希望成为 Linux 用户的个人命令行资产中心。

用户不必记忆所有脚本所在位置，不必反复寻找 Shell 配置文件，不必在多个目录间切换管理 Compose 项目。

通过一个轻量、统一、可扩展的终端工作台，完成个人命令行工作环境的发现、组织、配置、执行和维护。

**shshelf — Your Personal CLI Workspace.**
