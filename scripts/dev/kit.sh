#!/usr/bin/env bash
# 常用开发工具快捷入口
case "${1:-}" in
  fmt)  cargo fmt --all ;;
  check) cargo clippy --all-targets -- -D warnings ;;
  *) echo "用法: kit.sh {fmt|check}" ;;
esac
