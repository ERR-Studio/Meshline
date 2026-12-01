#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 文件长度门禁。
#
# 硬上限 1000 行：任何受版本管理的源文件超过它，CI 失败。
# 软目标 200 行：超过时打印警告，但退出码仍为 0。
#
# 源文件指 .rs / .toml / .sh / .yml / .yaml；文档（Markdown）与生成物（Cargo.lock、
# pnpm-lock.yaml 等锁文件）不计入。
set -euo pipefail

HARD_LIMIT=1000
SOFT_LIMIT=200

# `chain/**` is exempt from the 200-line *soft warning only*, and the 1000-line hard limit still
# applies to it. Reason: FRAME pallet and runtime boilerplate is macro-heavy by convention — a
# pallet's `#[pallet::config]` + storage + events + errors + calls block is one declaration that
# cannot be split without fragmenting the macro, and `construct_runtime!` is a single item. The
# exemption is recorded in docs/PROJECT-CONSTRAINTS.md B1; it is not a silent exception.
is_chain_exempt() {
    case "$1" in
        chain/*) return 0 ;;
        *) return 1 ;;
    esac
}

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "check-file-size: not a git work tree, nothing to check"
    exit 0
fi

hard_violations=0
soft_violations=0
soft_report=""

while IFS= read -r file; do
    [ -f "$file" ] || continue
    case "$(basename "$file")" in
        Cargo.lock | pnpm-lock.yaml | package-lock.json | yarn.lock) continue ;;
    esac
    lines=$(wc -l <"$file" | tr -d ' ')
    if [ "$lines" -gt "$HARD_LIMIT" ]; then
        printf 'FAIL %s: %s lines exceeds the hard limit of %s\n' "$file" "$lines" "$HARD_LIMIT"
        hard_violations=$((hard_violations + 1))
    elif [ "$lines" -gt "$SOFT_LIMIT" ] && is_chain_exempt "$file"; then
        continue
    elif [ "$lines" -gt "$SOFT_LIMIT" ]; then
        soft_report="${soft_report}WARN ${file}: ${lines} lines exceeds the soft target of ${SOFT_LIMIT}"$'\n'
        soft_violations=$((soft_violations + 1))
    fi
done < <(git ls-files -- '*.rs' '*.toml' '*.sh' '*.yml' '*.yaml')

if [ -n "$soft_report" ]; then
    printf '%s' "$soft_report"
fi

printf 'check-file-size: %s over the hard limit (%s lines), %s over the soft target (%s lines)\n' \
    "$hard_violations" "$HARD_LIMIT" "$soft_violations" "$SOFT_LIMIT"

if [ "$hard_violations" -gt 0 ]; then
    exit 1
fi
exit 0
