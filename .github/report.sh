#!/usr/bin/env bash
# 用法：report.sh <标题> <命令...>
# 照常运行命令。失败时把输出的末尾写成注解，在 PR 的检查页就能看到原因，不必下载日志。
set -uo pipefail

title=$1
shift
log=$(mktemp)
"$@" 2>&1 | tee "$log"
status=$?
if [ "$status" -ne 0 ]; then
  # 单条注解最多 4096 个字符，每一步最多 10 条。
  text=$(grep -vE '^ *(Compiling|Downloaded|Downloading|Checking|Running) |\.\.\. ok$' "$log" | tail -c 24000)
  part=1
  while [ -n "$text" ] && [ "$part" -le 9 ]; do
    chunk=${text:0:3000}
    text=${text:3000}
    chunk=${chunk//'%'/'%25'}
    chunk=${chunk//$'\r'/}
    chunk=${chunk//$'\n'/'%0A'}
    echo "::error title=$title 失败（$part）::$chunk"
    part=$((part + 1))
  done
fi
exit "$status"
