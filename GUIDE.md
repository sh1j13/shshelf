# shshelf User Guide / 使用手册

> 本手册覆盖 `shshelf` 的核心概念、五类资产管理、Profile 与多 Shell 集成、敏感凭据安全、插件信任与故障排查。安全边界详见 [SECURITY.md](./SECURITY.md)。

---

## 1. 快速入门（Quick Start）

### 初始化工作空间

```bash
shshelf workspace init
```

默认工作空间位于 `../shshelf-workspace`（或由 `$SHSHELF_WORKSPACE` 指定）。`shshelf` 永远不会自动修改你的 `~/.bashrc`、`~/.zshrc` 或 `~/.config/fish/config.fish`。

### 首次打开 TUI

```bash
shshelf
```

首次进入 TUI 会弹出引导窗口：
- 按 `M` 实时预览 6 套内置主题（`tokyo-night` / `catppuccin-mocha` / `gruvbox-dark` / `nord` / `dracula` / `solarized-light`）
- 按 `L` 切换语言（简体中文 / English）
- 按 `Enter` 或 `Esc` 关闭引导并进入三栏工作台

### 接入你的 Shell（Bash / Zsh / Fish）

生成统一加载器（含 `shshelf-reload`）：

```bash
shshelf profile init
```

- **Bash / Zsh**（手动添加到 `~/.bashrc` 或 `~/.zshrc`）：
  ```bash
  source /path/to/shshelf-workspace/init.sh
  ```
- **Fish**（手动添加到 `~/.config/fish/config.fish`）：
  ```fish
  source /path/to/shshelf-workspace/init.fish
  ```

---

## 2. Managed（托管）与 Indexed（索引）边界

`shshelf` 严格区分两类资产来源，避免误删系统或外部项目文件：

| 模式 | 来源 | 物理位置 | 删除行为 |
|---|---|---|---|
| **Managed（托管）** | 通过 `script import`、`compose import`、TUI 新建或在工作空间内创建的资产 | `<workspace>/assets/...` | 支持移入回收站或连同托管文件一并删除 |
| **Indexed（索引）** | 从 `$PATH`、系统 rc 文件或外部目录扫描登记的资产 | 原始路径（工作空间之外） | 仅移除索引记录，**绝不删除或修改原始文件** |

---

## 3. 五类资产管理（Asset Management）

### 3.1 脚本（Scripts）

```bash
shshelf script import ./deploy.sh --category ops --tags deploy,ci
shshelf script list
shshelf script run <id> [-- arg1 arg2]
shshelf script rm <id> [--delete-file]
```

### 3.2 命令（Commands）

```bash
shshelf command sync [--probe-version]
shshelf command check <id>
```

### 3.3 环境变量（Environment & Secrets）

普通环境变量：

```bash
shshelf env add APP_ENV staging --profile dev --desc "开发环境"
shshelf env set APP_ENV production --profile prod
shshelf env list --profile prod
```

**敏感环境变量（`--secret`）**：禁止在命令行位置参数中传入明文值，请使用无回显交互输入或 `--stdin` 管道：

```bash
# 交互式无回显输入（若无法关闭终端回显则自动失败关闭）
shshelf env add DB_PASSWORD --profile prod --secret

# 管道安全传入
printf '%s\n' "$SECRET" | shshelf env add API_TOKEN --profile prod --secret --stdin

# 更新已有敏感变量的值
printf '%s\n' "$NEW_SECRET" | shshelf env set API_TOKEN --profile prod --stdin
shshelf env set API_TOKEN --profile prod --prompt
```

### 3.4 别名（Aliases）

```bash
shshelf alias add gs "git status" --shell sh
shshelf alias add ll "ls -la" --shell fish
shshelf alias list
shshelf alias export
```

### 3.5 Docker Compose 项目

```bash
shshelf compose import ./my-stack --category infra
shshelf compose services my-stack
shshelf compose check my-stack      # 静态安全风险扫描（高/中风险 + 复杂 YAML 提示）
shshelf compose up my-stack         # 高风险项需确认或显式 --yes
shshelf compose logs my-stack --tail 50
```

---

## 4. Profile 与系统密钥环（Profiles & Keyring）

### Profile 管理与对比

```bash
shshelf profile status
shshelf profile check [prod]             # 校验 Profile 存在性、变量名、重复项与 secret:// 引用
shshelf profile diff dev prod            # 敏感值默认脱敏为 ••••••••
shshelf profile diff dev prod --reveal   # 显式查看差异明文
```

在终端中切换后，执行 `shshelf-reload` 即可重新加载当前激活 Profile 的环境变量与别名。

### 系统密钥环与 `secret://` 引用

```bash
shshelf secret status
shshelf secret set API_KEY --profile prod           # 交互式无回显输入
printf '%s\n' "$KEY" | shshelf secret set API_KEY --profile prod --stdin
shshelf secret get API_KEY --profile prod
shshelf secret rm API_KEY --profile prod
```

在环境变量中写入 `secret://API_KEY` 或 `secret://prod:API_KEY` 后，导出的 `env.sh` / `env.fish` 会在 `source` 时实时调用 `shshelf secret get` 拉取凭据，明文不落盘。

---

## 5. 插件开发与信任机制（Plugins）

将任意可执行文件命名为 `shshelf-<name>` 并放入 `<workspace>/plugins/`（或 `$PATH`）即可被自动发现。运行时 `shshelf` 会注入 `SHSHELF_WORKSPACE` 与 `SHSHELF_VERSION`。

```bash
shshelf plugin list                     # 展示来源、信任状态、SHA-256 前缀、最近执行与路径
shshelf plugin verify <name>            # 核对规范路径与完整 SHA-256（篡改时返回非零退出码）
shshelf plugin trust <name> [--yes]     # 预先信任插件
shshelf plugin untrust <name>           # 撤销信任
shshelf plugin run <name> [--restricted] [--trust] -- [args...]
shshelf plugin history                  # 查看最近执行记录
```

安全规则：首次运行未信任插件，或已信任插件的规范路径 / SHA-256 发生变化时，非交互模式一律拒绝静默执行；执行前会再次核对路径与内容哈希。

---

## 6. 备份与恢复（Backup & Restore）

```bash
shshelf backup create --label before-upgrade
shshelf backup list
shshelf backup preview <backup-id>
shshelf backup restore <backup-id> --yes
```

- 备份文件以 `0600` 权限原子写入 `<workspace>/backups/<id>/`。
- 恢复前自动校验 JSON 与 Schema 版本，并创建 `pre-restore` 安全快照；恢复完成后自动复检数据与索引一致性。

---

## 7. 诊断与常见问题（Doctor & Troubleshooting）

运行统一健康与安全诊断：

```bash
shshelf doctor
shshelf doctor --update
```

`doctor` 输出两部分结果：
1. **环境与安全诊断（`PASS` / `WARN` / `FAIL` / `SKIP`）**：检查运行版本、`$SHELL`、`assets.json`/`env.sh` 是否为 `0600` 权限、系统密钥环可用性以及已信任插件的 SHA-256 完整性。
2. **五类资产健康检查**：检查脚本执行位/解释器/依赖、命令可用性、环境变量与别名合法性、Compose 文件与 Docker 可用性，并给出逐条修复建议。

### 常见问题

- **Q: 为什么 `env add ... --secret` 报拒绝位置参数？**
  A: 命令行位置参数会进入 shell history 与 `ps` 进程列表。请省略位置值直接交互输入，或使用 `--stdin` 从管道传入。
- **Q: 为什么提示“无法关闭终端回显”？**
  A: 在不支持 `stty -echo` 的终端中，`shshelf` 采用失败关闭策略避免密码明文显示，请改用 `--stdin` 管道传入。
- **Q: 如何在切换 Profile 后让当前终端立即生效？**
  A: 子进程无法直接修改父 Shell 环境。请先运行 `shshelf profile init` 并将 `init.sh` / `init.fish` 加入 rc，之后执行 `shshelf-reload` 即可一键同步。
