#!/usr/bin/env bash
# shshelf 的开发/运行入口。
#
# 所有东西都在这个项目目录里：工具链在 .toolchain/，状态在 .shshelf/。
# 不会修改 ~/.zshrc、~/.bashrc 或任何项目外文件。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# 优先使用项目本地的 Rust 工具链（不污染系统 PATH），若不存在则回退到系统 cargo。
if [ -d "$ROOT/.toolchain/cargo/bin" ]; then
  export RUSTUP_HOME="$ROOT/.toolchain/rustup"
  export CARGO_HOME="$ROOT/.toolchain/cargo"
  export PATH="$ROOT/.toolchain/cargo/bin:$PATH"
fi

case "${1:-run}" in
  build)
    cargo build --release
    echo "已构建: $ROOT/target/release/shshelf"
    ;;
  run)
    shift || true
    if [ ! -x "$ROOT/target/release/shshelf" ]; then
      cargo build --release
    fi
    exec "$ROOT/target/release/shshelf" "$@"
    ;;
  dev)
    shift || true
    cargo run -- "$@"
    ;;
  list)
    shift || true
    if [ -x "$ROOT/target/release/shshelf" ]; then
      exec "$ROOT/target/release/shshelf" --list "$@"
    fi
    cargo run -- --list "$@"
    ;;
  rc)
    shift || true
    if [ -x "$ROOT/target/release/shshelf" ]; then
      exec "$ROOT/target/release/shshelf" --list-rc "$@"
    fi
    cargo run -- --list-rc "$@"
    ;;
  export-env)
    shift || true
    if [ -x "$ROOT/target/release/shshelf" ]; then
      exec "$ROOT/target/release/shshelf" --export-env "$@"
    fi
    cargo run -- --export-env "$@"
    ;;
  test)
    cargo test
    ;;
  clean)
    cargo clean
    echo "已清理 target/。.toolchain/ 和 .shshelf/ 保留。"
    ;;
  *)
    cat <<EOF
用法: ./run.sh [命令] [参数...]

命令:
  build       构建 release 版本
  run         运行 TUI（默认）
  dev         用 cargo run 运行调试版
  list        列出扫描到的条目及 PATH 状态
  rc          打印解析出的 shell 定义
  export-env  安全生成 .shshelf/env.sh（不改系统 rc 文件）
  test        运行单元测试
  clean       清理构建产物

示例:
  ./run.sh                     # 启动
  ./run.sh run -s ~/scripts    # 指定额外脚本目录
  ./run.sh list | head -20
  ./run.sh export-env
EOF
    ;;
esac
