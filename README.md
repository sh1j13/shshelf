# shshelf

> Your personal developer environment manager in the terminal — scripts, commands, environment variables, shell aliases, and Docker Compose projects in one place.

`shshelf` is a Rust TUI + CLI that keeps your scripts, `$PATH` commands,
environment variables, shell aliases, and Docker Compose projects organized in
a single global workspace — with notes, tags, categories, health checks, run
history, switchable profiles, and backup/restore — while **never touching
`~/.zshrc` or `~/.bashrc`**.

终端里的个人开发者环境管理器。散落在 `~/.local/bin`、`~/go/bin`、项目目录里的脚本，
`~/.zshrc` 里堆着的 `export` 和 `alias`，以及常用的 Docker Compose 项目，
shshelf 通过统一的全局工作空间、yazi 风格三栏 TUI 与完整 CLI 子命令集中管理。

- **五类核心资产**：托管脚本（Scripts）、索引命令（Commands）、环境变量（Environment）、Shell 别名（Aliases）与 Docker Compose 项目。
- **全局工作空间**：默认位于项目同级的 `../shshelf-workspace`（`$SHSHELF_WORKSPACE` 可覆盖），在任意目录启动均访问同一份数据。
- **只读系统配置与安全边界**：`~/.zshrc`、`~/.bashrc` 只读不写；所有写入均经 `src/safety.rs` 的多根 `Guard` 校验，状态文件与导出脚本在 Unix 下采用 `0600` 权限原子写入。
- **脚本健康检查**：缺执行权限、解释器不在 PATH、`# deps:` 声明的依赖缺失，一眼看到，`X` 一键修复。
- **环境 Profiles 与 Shell 集成**：`dev` / `prod` 整套变量一键切换，导出可 `source` 的 `env.sh` 与独立的 `aliases.sh`。
- **备份与回收站**：支持手动快照、备份列表、恢复差异预览与恢复前自动 `pre-restore` 保护备份；删除脚本先进工作空间 `trash/`，可恢复。

## 目录

- [功能](#功能)
- [安装](#安装)
- [快速开始](#快速开始)
- [快捷键](#快捷键)
- [安全边界](#安全边界)
- [配置](#配置)
- [开发](#开发)
- [贡献](#贡献)
- [许可证](#许可证)

## 功能

| | |
|---|---|
| **三栏 TUI** | 列表 / 预览 / 元数据，`h` `l` 切换焦点，与 yazi 同款手感，窄终端安全 |
| **五类统一资产** | Scripts（托管）、Commands（索引）、Environment（托管+敏感脱敏）、Aliases（托管+`aliases.sh`）、Docker Compose（目录导入+服务解析+`up/stop/restart/ps/logs`） |
| **备注、分类与标签** | 从脚本首行 `#` 注释自动提取备注，支持分类、多标签与收藏 |
| **健康检查** | 执行权限、shebang 解释器、`# deps:` 声明的外部命令、命令可用性与版本探测 |
| **运行与记录** | tmux 新窗口或前台运行；`R` 带参数并记住历史；记录耗时与退出码 |
| **模糊搜索** | `dbd` 匹配 `db-dump.sh`；`@no-path` `@warn` `@fav` 结构化过滤；`#标签` 过滤 |
| **环境与别名导出** | `env.sh`（Profiles + 托管变量 + `bin/` 软链农场）与独立 `aliases.sh`（支持 `sh`/`bash`/`zsh`） |
| **备份与恢复** | 手动快照、备份列表、恢复预览校验、恢复前自动 `pre-restore` 备份、旧版自动迁移 |
| **回收站** | 软删除、恢复、永久删除，30 天自动清理 |
| **无字体依赖** | 默认通用 Unicode 图标，不装 Nerd Font 也不乱码 |

## 安装

### 预编译二进制（推荐）

从 [Releases](https://github.com/sh1j13/shshelf/releases) 下载对应平台的压缩包：

| 平台 | 文件名 |
|------|--------|
| Linux x86_64（静态） | `shshelf-x86_64-unknown-linux-musl.tar.gz` |
| Linux aarch64（静态） | `shshelf-aarch64-unknown-linux-musl.tar.gz` |
| macOS Intel | `shshelf-x86_64-apple-darwin.tar.gz` |
| macOS Apple Silicon | `shshelf-aarch64-apple-darwin.tar.gz` |

```bash
sha256sum -c shshelf-<target>.tar.gz.sha256   # macOS 用 shasum -a 256 -c
tar -xzf shshelf-<target>.tar.gz
install -m 755 shshelf ~/.local/bin/
```

Linux 版本是**静态链接**的（musl），不依赖 glibc 版本，任何发行版都能直接跑。

### 从源码编译

需要 Rust 1.85+（edition 2024）。

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build --release
./target/release/shshelf
```

或直接使用仓库里的 `run.sh`，它会优先使用项目本地的 `.toolchain/`（如果存在），
否则回退到系统 `cargo`：

```bash
./run.sh          # 启动
./run.sh build    # 构建 release
```

装到 PATH，方便在任意目录启动：

```bash
cargo install --path .
# 或
ln -s "$PWD/target/release/shshelf" ~/.local/bin/shshelf
```

## 快速开始

```bash
shshelf -s ./scripts   # 指定额外扫描的脚本目录（默认项目内 scripts/）
```

不进 TUI 也能看：

```bash
./run.sh list | head -30   # 扫描到的脚本/二进制及 PATH 状态（✓ / ✗）
./run.sh rc                # 解析出的顶层 export / alias 定义
./run.sh export-env        # 生成工作空间的 env.sh + bin/ 软链
```

### 导出的 PATH 是怎么组织的

`export-env` **不会**把 `scripts/` 下的每个子目录都塞进 PATH。它只往 PATH
加一个目录（工作空间的 `bin/`），然后在里面给每个脚本建一个**去掉扩展名**的软链：

```
shshelf-workspace/bin/db-dump   -> ../../shshelf/scripts/backup/db-dump.sh
shshelf-workspace/bin/serve     -> ../../shshelf/scripts/dev/serve.sh
shshelf-workspace/bin/kit       -> ../../shshelf/scripts/dev/kit.sh
```

所以 `db-dump.sh` 实际敲的是 `db-dump`。软链是相对路径，整个项目目录
挪了位置也不会断。重名脚本会自动加父目录前缀（`dev-run` / `net-run`）。
软链指向项目外会被 `Guard` 拒绝；脚本删除后下次导出会自动清掉对应软链。

生成的 `env.sh` 是否 `source` 由你决定，shshelf 从不改你的 rc 文件。

## 快捷键

| 键 | 作用 |
|----|------|
| `j` / `k` 或 `↑` / `↓` | 列表移动 / 预览滚动 / 选择环境变量 |
| `h` / `l` 或 `←` / `→` | 在 列表 / 预览 / 元数据 三栏间切换焦点 |
| `g` / `G` | 跳到首项 / 末项 |
| `Tab` / `Shift+Tab` | 切换顶部标签页 |
| `Enter` | 在 tmux 窗口运行（在元数据栏时编辑选中环境变量） |
| `Shift+Enter` | 前台运行，退出后返回 |
| `R` | 带参数运行，`↑` / `↓` 在历史参数间切换 |
| `X` | 一键 `chmod +x` 修复选中脚本的执行权限 |
| `f` | 收藏 / 取消收藏 |
| `n` | 编辑备注（支持多行，`Shift+Enter` 换行） |
| `t` | 编辑标签（中英文逗号分隔） |
| `c` | 自定义启动命令 |
| `E` | 添加环境变量（先输入名，再输入值） |
| `Space` / `e` / `d` | 在元数据栏：启用/禁用、修改值、删除选中的环境变量 |
| `a` | 在项目 `scripts/` 下新建可执行脚本（自动创建子目录与模板） |
| `x` | 安全导出 `env.sh` |
| `P` / `p` | 打开 profile 面板 / 直接切到下一个 profile |
| `T` | 打开回收站面板 |
| `D` | 把选中脚本移入回收站（可恢复） |
| `/` 或 `s` | 搜索（见下） |
| `r` | 重新扫描 |
| `y` | 复制路径到剪贴板（支持 `wl-copy`/`xclip`/`xsel`/`pbcopy`） |
| `o` | 在 `$EDITOR` 中打开（安全挂起并恢复 TUI） |
| `M` | 循环切换内置主题（Tokyo Night / Catppuccin Mocha / Gruvbox / Nord / Dracula / Solarized Light） |
| `L` | 切换界面语言（简体中文 / English） |
| `?` | 帮助 |
| `q` / `Ctrl+C` | 退出 |

### 搜索与过滤

`/` 打开搜索框，支持三种写法混用：

| 写法 | 含义 | 例子 |
|------|------|------|
| 文字 | 名称模糊匹配（子序列，fzf 风格）；备注/标签用子串匹配 | `dbd` → `db-dump.sh` |
| `@flag` | 结构化过滤 | `@no-path` `@warn` `@fav` `@script` `@run` `@fail` |
| `#tag` | 按标签过滤（多个标签是 AND） | `#backup` `#dev #工具` |

例如 `@warn dbd` 表示"有健康问题且名字像 dbd"。`Esc` 清空搜索。

### 脚本健康检查

扫描时自动检查每个脚本，有问题就在列表里标 `⚠`，详情栏给出具体原因：

- **缺执行权限** —— 按 `X` 一键修复（仍受 `Guard` 约束，只改项目内文件）。
- **解释器不在 PATH** —— 读 shebang（含 `#!/usr/bin/env -S ...`），找不到就警告。
- **缺少依赖** —— 脚本里写一行 `# deps: jq, ffmpeg`（也认 `# 依赖: ...`），
  shshelf 会检查这些命令是否存在，详情栏里逐个标 ✓/✗。

### 运行记录

前台运行（`Shift+Enter` 或 `R` + `Shift+Enter`）会记录退出码与耗时，
列表里显示 `✓` / `✗`，详情栏显示上次运行时间、耗时、参数和历史参数。
tmux 后台运行时无法观察退出码，记为"▶ 运行中"而不是谎报成功。

## 界面

三栏布局，支持 `h` / `l`（或方向键 `←` / `→`）在三栏间切换焦点：

1. **scripts**（左栏）：脚本/二进制/环境变量列表，实时标记 `✓PATH` / `✗PATH`、收藏星标、标签与首行备注。
2. **preview**（中栏）：路径、来源、PATH 状态、rc 定义行号与源码，以及可滚动的脚本内容预览（最多 120 行带行号）。
3. **meta**（右栏）：备注、完整启动命令、健康检查结果、运行记录、依赖、标签，以及可逐项开关/修改/删除的环境变量。

顶部五个标签页：

| 标签 | 内容 |
|------|------|
| 全部 | 所有条目，收藏置顶 |
| 收藏 | 标星的条目 |
| 脚本 | 项目 `scripts/` 及所有脚本文件 |
| PATH | `$PATH` 及常见用户 bin 目录中的条目 |
| 环境变量 | 从 rc 文件解析出的顶层 `export` 和 `alias` |

## 安全边界

**shshelf 不会修改工作空间与项目目录之外的任何文件。**

- `~/.zshrc`、`~/.bashrc`、`.bash_profile`、`.profile` 只被**读取解析**，从不写入。
- 所有状态（`store/assets.json`、`store/index.json`、托管脚本与 Compose 项目、回收站、备份）
  存在**全局工作空间**里：默认是项目同级的 `../shshelf-workspace/`（可用 `$SHSHELF_WORKSPACE` 覆盖），
  因此换目录启动也能访问同一份数据。
- 导出的 shell 片段分别写入工作空间的 `env.sh` 与 `aliases.sh`，是否 `source` 完全由你决定。
- 敏感信息保护：`assets.json`、`index.json`、`env.sh`、`aliases.sh` 与备份文件在 Unix 下均以 `0600` 权限原子写入；
  标记为敏感的变量在 TUI 和 CLI 列表中默认隐藏显示为 `••••••••`（`env list --reveal` 可显式查看）。
  > **注意**：隐藏显示与 `0600` 文件权限仅用于降低本地暴露风险，**不等于加密存储**；系统密钥环集成计划在后续版本中提供。
- 在外部编辑器打开项目外文件时（按 `o`），会先弹出确认框。
- 这条约束由 `src/safety.rs` 的多根 `Guard` 强制执行：所有写入都必须经过
  `Guard::write` / `write_atomic` / `write_atomic_private` / `symlink` / `create_dir` / `remove` / `rename` / `copy` / `remove_tree`。
  路径经符号链接解析与词法规范化（`..` 防逃逸）后，不落在允许根目录内即拒绝。

## 配置

### 环境变量

| 变量 | 作用 |
|------|------|
| `SHSHELF_SYSTEM=1` | 连 `/usr/bin` 等系统目录一起扫描 |
| `SHSHELF_NERD=1` | 启用 Nerd Font 图标（默认通用 Unicode 符号，无字体依赖） |
| `SHSHELF_WORKSPACE=/path` | 覆盖工作空间位置（默认项目同级 `shshelf-workspace/`） |
| `SHSHELF_THEME=<name>` | 覆盖界面主题（`tokyo-night` / `catppuccin-mocha` / `gruvbox-dark` / `nord` / `dracula` / `solarized-light`） |
| `SHSHELF_LANG=<zh\|en>` | 覆盖界面语言（默认 `zh` 简体中文，可选 `en` English） |

### CLI

```
shshelf [选项]
shshelf <子命令> [参数...]

选项:
  -s, --scripts <DIR>   额外扫描的脚本目录（默认项目内 scripts/）
  -C, --cwd <DIR>       运行脚本时的工作目录（默认当前目录）
      --list            列出发现的条目后退出
      --list-rc         打印解析出的 shell 定义后退出
      --export-env      生成工作空间的 env.sh
      --export-fish     生成 Fish 格式的 env.fish 与 aliases.fish
      --export-aliases  生成工作空间的 aliases.sh
      --profile <NAME>  配合 --export-env/--export-fish：导出指定 profile（不改保存的选择）
  -h, --help            显示帮助
  -V, --version         显示版本

子命令:
  asset     list|show|tag|category|fav|rm             统一管理五类资产
  script    import|edit|rm                            导入/编辑/删除托管脚本
  command   sync|check                                索引 PATH 命令与可用性检查
  env       add|set|rm|list                           环境变量 CRUD（支持 --secret 与启停）
  alias     add|set|rm|list|export                    别名 CRUD 与 aliases.sh / aliases.fish 导出
  compose   import|services|up|stop|restart|ps|logs|rm Docker Compose 项目管理与执行
  profile   status|diff|init                          Profile 状态同步、差异比较与 Shell 加载器
  doctor    [--update]                                五类资产统一健康检查
  secret    status|set|get|rm                         系统密钥环凭据管理（secret-tool / security）
  plugin    list|run                                  发现与执行 shshelf-* 插件
  theme     list|set                                  列出或切换内置 TUI 主题
  lang      list|set                                  列出或切换界面语言（zh / en）
  workspace status|reindex                            工作空间概览与索引重建
  backup    create|list|preview|restore               手动备份、列表、预览与恢复
```

### 环境 Profiles

把一整套环境变量打包成一个可切换的单元，比如 `dev` / `prod`：

```
按 P 打开面板
  a  新建 profile（输入名字）
  v  给选中的 profile 加变量（先输名字，再输值）
  Enter  激活选中的 profile
  n  停用当前 profile
  d  删除 profile
```

切换后 `env.sh` 会自动重新生成，运行脚本时也会注入当前 profile 的变量
（按条目单独设置的变量优先级更高，同名时覆盖 profile 的）。

```bash
./run.sh export-env --profile prod   # 一次性用指定 profile 导出
```

### 回收站

删除脚本按 `D`，文件会移到工作空间的 `trash/<id>/` 而不是直接消失，
`T` 打开面板可以 `Enter` 恢复、`d` 永久删除（会二次确认）。

只有项目 `scripts/` 下的文件能删除——PATH 里的系统二进制和符号链接不在
shshelf 的管理范围内，按 `D` 会直接拒绝。恢复时如果原路径已被别的文件占用，
会报错而不是覆盖。超过 30 天的回收站条目在启动时自动清理。

## 开发

工具链装在项目的 `.toolchain/` 下（不污染系统 `~/.cargo`、`~/.rustup`），
通过 `run.sh` 注入环境变量：

```bash
./run.sh test      # 运行单元测试
./run.sh build     # release 构建
./run.sh clean     # 清理 target/
```

> `.cargo/config.toml` 配置的是国内 crates.io 镜像（rsproxy），
> 已加入 `.gitignore`，不会进仓库。克隆后如需加速可自行创建。

### 项目结构

```
src/
├── main.rs     # 参数解析与入口分发
├── cli.rs      # 统一资产管理与工作空间 CLI 子命令
├── app.rs      # 应用状态、筛选、导航、profiles、回收站动作
├── ui.rs       # 纯只读 TUI 渲染（三栏 + 弹窗 + profiles/回收站面板）
├── event.rs    # 键盘事件、动作分发与终端挂起/恢复
├── model.rs    # 条目模型、扫描、健康检查、模糊匹配
├── rcfile.rs   # shell rc 文件只读解析
├── launch.rs   # tmux / 前台执行 / 编辑器
├── ops.rs      # env.sh / env.fish / init.sh / init.fish 与 bin/ 软链农场导出、回收站操作
├── plugins.rs  # 轻量可执行插件（shshelf-*）发现与执行
├── core/       # 资产模型（asset）、适配器（convert）、查询（query）、健康检查（health）、脱敏（secret）、系统密钥环（keyring）
├── assets/     # 五类资产管理（scripts / commands / environment / aliases / compose）
├── storage/    # 全局工作空间（workspace）、JSON 仓库（repository）、索引（index）、备份恢复（backup）、迁移（migration）
└── safety.rs   # 写入边界（多根 Guard + 0600 原子私有写入）
tests/
└── integration_cli.rs  # 端到端二进制与 bash/zsh Shell 集成测试
```

## 贡献

欢迎 issue 和 PR。提交前请确保：

```bash
cargo fmt --all
cargo clippy --all-targets
cargo test
```

改动涉及写入逻辑时，请补充或更新 `src/safety.rs` 的边界测试。

## 许可证

[MIT](LICENSE)
