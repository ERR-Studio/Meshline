#!/usr/bin/env python3
"""runner 白名单门禁：每个 job 都必须在 GitHub 托管的镜像上跑。

仓库是公开的，fork 的 PR 会执行任意代码，所以一旦有 job 落到别的机器上（尤其是有人接进来的
自托管 runner），那台机器就收到了一个任意代码执行的口子。

这条规则按 YAML 解析，不按文本匹配：`runs-on` 可以写成字符串、列表、`labels:` 块，矩阵可以写在
`s: [...]`、块列表、`include:`，写成正则去猜只会漏掉其中一种。看不明白的写法一律判红——fail
closed，而不是放过。

边界：fork PR 跑的是它自己那份工作流与脚本，所以这道门禁防的是维护者的手滑，不是敌对的 fork。
真正的边界是「这个仓库没有注册任何自托管 runner」加上 GitHub 的 fork PR 审批设置。

用法：python3 scripts/check-runners.py [工作流目录]
"""

import pathlib
import sys

# GitHub 托管的镜像标签。要加别的托管镜像（例如将来的 macos-16）就在这里加一条。
HOSTED = {
    "ubuntu-latest",
    "ubuntu-24.04",
    "windows-latest",
    "macos-latest",
    "macos-14",
    "macos-15",
}

# 待查的字符串拆成两半再拼起来：写成整串的话，本文件自己会被它匹配到。
NEEDLE = "self" + "-hosted"

# 唯一放行的表达式：它的取值由下面逐个检查的矩阵给出。
MATRIX_OS = "${{ matrix.os }}"

problems = []


def fail(where, message):
    problems.append(f"{where}: {message}")


def matrix_labels(job):
    """矩阵里出现的每一组 `os` 标签；矩阵是表达式或没有矩阵时返回 None。"""
    strategy = job.get("strategy")
    if not isinstance(strategy, dict):
        return []
    matrix = strategy.get("matrix")
    if not isinstance(matrix, dict):
        # `matrix: ${{ ... }}`：取值算不出来，谁用 `matrix.os` 就判红。
        return None
    found = []
    if "os" in matrix:
        values = matrix["os"]
        found.extend(values if isinstance(values, list) else [values])
    for key in ("include", "exclude"):
        entries = matrix.get(key) or []
        for entry in entries if isinstance(entries, list) else []:
            if isinstance(entry, dict) and "os" in entry:
                found.append(entry["os"])
    return found


def check_labels(where, labels):
    for label in labels:
        if not isinstance(label, str):
            fail(where, f"runner label {label!r} is not a string")
            continue
        if label == MATRIX_OS:
            continue
        if label not in HOSTED:
            fail(where, f"runner {label!r} is not a GitHub-hosted image")


def check_job(path, name, job):
    where = f"{path}:{name}"
    # 调用可复用工作流的 job 自己没有 runs-on。只放行仓库内 .github/workflows/ 下的文件——那里
    # 会被单独扫到；外部仓库或别处的文件用哪台机器，这个检查看不见，所以判红。
    if "uses" in job:
        target = job.get("uses")
        if not isinstance(target, str) or not target.startswith("./.github/workflows/"):
            fail(where, f"reusable workflow {target!r} is outside .github/workflows/")
        return
    labels = job.get("runs-on")
    if labels is None:
        fail(where, "no runs-on")
        return
    if isinstance(labels, str):
        labels = [labels]
    if not isinstance(labels, list):
        fail(where, f"runs-on {labels!r} cannot be read")
        return

    check_labels(where, labels)

    if MATRIX_OS in labels:
        sizes = matrix_labels(job)
        if sizes is None:
            fail(where, f"uses {MATRIX_OS} with a matrix this check cannot read")
        elif not sizes:
            fail(where, f"uses {MATRIX_OS} but the matrix defines no os")
        else:
            check_labels(f"{where} (matrix os)", sizes)


def main(argv):
    root = pathlib.Path(argv[1] if len(argv) > 1 else ".github/workflows")
    # GitHub 同时加载 .yml 与 .yaml；只扫一种等于给另一种留了一扇没人看着的门。
    files = sorted(
        p for p in root.rglob("*") if p.suffix in (".yml", ".yaml") and p.is_file()
    )
    if not files:
        print(f"check-runners: no workflows under {root}", file=sys.stderr)
        return 2

    try:
        import yaml
    except ImportError:
        print(
            "check-runners: PyYAML is missing; install it with "
            "`python3 -m pip install --user --break-system-packages pyyaml`",
            file=sys.stderr,
        )
        return 2

    for path in files:
        text = path.read_text(encoding="utf-8")
        for number, line in enumerate(text.splitlines(), 1):
            if NEEDLE in line:
                fail(f"{path}:{number}", f"names a {NEEDLE} runner")
        document = yaml.safe_load(text) or {}
        for name, job in (document.get("jobs") or {}).items():
            if isinstance(job, dict):
                check_job(path, name, job)

    if problems:
        for problem in problems:
            print(f"FAIL: {problem}", file=sys.stderr)
        return 1
    print("check-runners: every job runs on a GitHub-hosted image")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
