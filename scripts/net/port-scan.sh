#!/usr/bin/env bash
# 快速端口探测：用法 ./port-scan.sh <host> <ports>
host="${1:?需要 host}"; ports="${2:-22,80,443}"
for p in ${ports//,/ }; do
  (echo > "/dev/tcp/$host/$p") 2>/dev/null && echo "open  $host:$p"
done
