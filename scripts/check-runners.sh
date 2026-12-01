#!/usr/bin/env bash
# runner 白名单门禁。
#
# 仓库是公开的：fork 的 PR 会执行任意代码，所以每个 job 都必须在 GitHub 托管的镜像上跑。这不是
# 「别写某个字符串」——`runs-on` 与矩阵里的 `os` 只允许取下面这几张镜像。
#
# 与 check-file-size.sh 一样单独成文件：它是策略，不是某个 job 的步骤，本机也能直接跑。
set -uo pipefail

# 待查的字符串拆成两半再拼起来：写成整串的话，这个 grep 会匹配到脚本自己那一行。
NEEDLE="self""-hosted"
HOSTED='ubuntu-latest|ubuntu-24\.04|windows-latest|macos-latest|macos-14|macos-15'
WORKFLOWS=${1:-.github/workflows}

fail=0
if grep -rnF -- "$NEEDLE" "$WORKFLOWS"; then
    echo "FAIL: a workflow names a $NEEDLE runner; this repository runs on hosted images only"
    fail=1
fi

# 匹配锚在行首（允许缩进），脚本自己那几行里出现的 `runs-on:` 不会被当成配置。
while IFS= read -r line; do
    value=$(printf '%s' "${line##*runs-on: }" | tr -d '[:space:]')
    if ! printf '%s' "$value" | grep -Eq "^($HOSTED|\\$\\{\\{matrix\\.os\\}\\})$"; then
        echo "FAIL: runner '$value' is not a GitHub-hosted image: $line"
        fail=1
    fi
done < <(grep -rnE '^ *runs-on: ' "$WORKFLOWS")

while IFS= read -r line; do
    list=$(printf '%s' "${line##*os: [}")
    list=${list%]}
    for value in ${list//,/ }; do
        if ! printf '%s' "$value" | grep -Eq "^($HOSTED)$"; then
            echo "FAIL: matrix runner '$value' is not a GitHub-hosted image: $line"
            fail=1
        fi
    done
done < <(grep -rnE '^ *os: \[' "$WORKFLOWS")

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "check-runners: every job runs on a GitHub-hosted image"
