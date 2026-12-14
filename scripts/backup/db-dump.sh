#!/usr/bin/env bash
# 备份本地 PostgreSQL 到 ~/backups/
set -euo pipefail
out="$HOME/backups/pg-$(date +%F-%H%M).sql"
mkdir -p "$HOME/backups"
pg_dump "${1:-postgres}" > "$out"
echo "已备份到 $out"
