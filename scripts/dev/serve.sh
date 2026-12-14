#!/usr/bin/env bash
# 在当前目录起一个静态文件服务器
python3 -m http.server "${1:-8000}"
