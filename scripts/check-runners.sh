#!/usr/bin/env bash
# runner 白名单门禁。
#
# 仓库是公开的：fork 的 PR 会执行任意代码，所以每个 job 都必须在 GitHub 托管的镜像上跑。这不是
# 「别写某个字符串」——`runs-on` 与矩阵里的 `os` 只允许取下面这几张镜像。
#
# 这个脚本是 fail-closed 的：看不懂的写法一律判红，而不是放过。YAML 里声明 runner 有好几种写法
# （单行值、块列表、`labels:`、矩阵的 `include:`），只认认得的那一种，别的就让构建失败、由人来
# 把脚本补上。放过一个不认识的写法，等于给「把 job 挪到某台自托管机器上」留了一道没人看得见的门。
#
# 边界要说清楚：fork PR 跑的是它自己那份工作流与脚本，所以这道门禁防的是维护者的手滑，不是敌对的
# fork。真正的边界是「这个仓库没有注册任何自托管 runner」加上 GitHub 的 fork PR 审批设置。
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

# 单行的 `runs-on: <值>`：值必须在白名单里（矩阵的那一个变量名单独放行，它的取值由下面的循环查）。
while IFS= read -r line; do
    value=$(printf '%s' "${line##*runs-on: }" | tr -d '[:space:]')
    if ! printf '%s' "$value" | grep -Eq "^($HOSTED|\\$\\{\\{matrix\\.os\\}\\})$"; then
        echo "FAIL: runner '$value' is not a GitHub-hosted image: $line"
        fail=1
    fi
done < <(grep -rnE '^ *runs-on: .+' "$WORKFLOWS")

# 块形式的 `runs-on:`（下面跟 `- 标签` 或 `labels:`）：不认识，判红。
while IFS= read -r line; do
    echo "FAIL: block-form runs-on is not supported by this check; use one hosted label: $line"
    fail=1
done < <(grep -rnE '^ *runs-on: *$' "$WORKFLOWS")

# 矩阵的两种写法都查：`os: [a, b]` 与 `include:` 里的 `- os: x`。任何 `os:` 取值不在白名单里就红。
while IFS= read -r line; do
    list=${line#*os: [}
    if [ "$list" = "$line" ]; then
        # `[` 之后没有内容：多半是块列表，判红。
        echo "FAIL: os: with no inline list is not supported by this check: $line"
        fail=1
        continue
    fi
    list=${list%%]*}
    for value in ${list//,/ }; do
        if ! printf '%s' "$value" | grep -Eq "^($HOSTED)$"; then
            echo "FAIL: matrix runner '$value' is not a GitHub-hosted image: $line"
            fail=1
        fi
    done
done < <(grep -rnE '^ *(- +)?os: ' "$WORKFLOWS")

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "check-runners: every job runs on a GitHub-hosted image"
