<div align="center">

# Contributing to shshelf / 贡献指南

[**English**](#english) · [**简体中文**](#简体中文) · [**README**](README.md) · [**Security**](SECURITY.md)

</div>

---

<a id="english"></a>

## English

Thanks for taking the time to contribute! `shshelf` is a focused, lightweight Rust CLI/TUI project, so our workflow is straightforward and fast.

### Getting Started

Requires **Rust 1.85+** (Edition 2024):

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build
cargo test --all-targets
```

If crates.io is slow in your network, create a local `.cargo/config.toml` pointing to a mirror (already gitignored).

### Before Opening a Pull Request

Verify all four CI gates pass locally:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --release
```

### Core Engineering Principles

1. **The safety boundary (`safety::Guard`) is non-negotiable**:
   - `shshelf` never modifies user shell rc files (`~/.bashrc`, `~/.zshrc`, `~/.config/fish/config.fish`).
   - Every filesystem write, symlink, rename, chmod, or delete inside the workspace must go through `safety::Guard` (never raw `std::fs` writes), with tests proving out-of-boundary paths and symlink escapes are rejected.
2. **Never leak secrets**:
   - Secret CLI inputs must forbid positional plaintext arguments and fail closed if terminal echo cannot be disabled.
   - Never print secret values in logs, error messages, diagnostics, or tests.
3. **Keep tests host-independent**:
   - Health checks accept an injected `Exists` predicate; filesystem and CLI integration tests run in isolated temporary workspaces (`SHSHELF_WORKSPACE`).
4. **Honest state & read-only rendering**:
   - `ui::draw` must remain strictly read-only.
   - `shshelf doctor` must remain read-only by default.
   - Detached tmux launches have no observable exit code and are recorded as `running`, never fabricated as `success`.
5. **Bilingual UI & docs**:
   - User-facing TUI strings belong in `src/i18n.rs` (both `zh` and `en`).
   - Public docs (`README.md`, `GUIDE.md`, `SECURITY.md`, `CHANGELOG.md`) should keep English and Simplified Chinese in sync.

### Commit Messages & Issues

- Use concise, conventional commit subjects (e.g. `fix(security): ...`, `feat(doctor): ...`, `docs: ...`), one topic per commit.
- When reporting a bug, include `shshelf --version`, OS, terminal/shell, and minimal reproduction steps (always redact secrets or private rc contents).

---
---

<a id="简体中文"></a>

## 简体中文

[↑ 返回英文贡献指南](#english)

非常感谢你参与 `shshelf` 的共建！这是一个轻量克制的 Rust CLI/TUI 项目，贡献流程清晰直接。

### 本地开发环境

需要 **Rust 1.85+**（Edition 2024）：

```bash
git clone https://github.com/sh1j13/shshelf.git
cd shshelf
cargo build
cargo test --all-targets
```

如果访问 crates.io 较慢，可在本地创建 `.cargo/config.toml` 配置镜像源（该文件已加入 `.gitignore`）。

### 提交 PR 前必过门禁

请确保本地四道 CI 门禁全部通过：

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build --release
```

### 核心工程约定

1. **安全边界（`safety::Guard`）不可妥协**：
   - `shshelf` 绝不修改用户的 `~/.bashrc`、`~/.zshrc`、`~/.config/fish/config.fish`。
   - 所有工作空间内的文件写入、软链、移动、改权与删除必须经由 `safety::Guard`，并补充越界路径与符号链接逃逸测试。
2. **绝不泄露敏感信息**：
   - 敏感输入命令必须禁止命令行位置参数明文，且终端关闭回显失败时必须失败关闭（Fail-Closed）。
   - 禁止在日志、报错信息或诊断报告中回显 Secret 明文。
3. **测试不依赖宿主机环境**：
   - 健康检查使用注入式 `Exists` 谓词；集成测试全部在独立临时 `SHSHELF_WORKSPACE` 目录中执行。
4. **诚实状态与只读约束**：
   - `ui::draw` 保持纯只读渲染；`shshelf doctor` 默认严格只读。
   - 后台 tmux 运行无法直接观测退出码，必须如实记为 `running` 而非伪造成功。
5. **中英文双语同步**：
   - 新增 TUI 文案请同步维护 `src/i18n.rs` 的 `zh` 与 `en`。
   - 公开文档（`README.md`、`GUIDE.md`、`SECURITY.md`、`CHANGELOG.md`）保持中英文同步更新。

### 提交信息与 Issue 规范

- 推荐使用规范化小步提交（如 `fix(security): ...`、`feat(doctor): ...`、`docs: ...`），每个提交聚焦一类改动。
- 提交 Bug Report 请附上 `shshelf --version`、操作系统、终端/Shell 类型及最小复现步骤（请务必脱敏真实密钥与私人 rc 内容）。
