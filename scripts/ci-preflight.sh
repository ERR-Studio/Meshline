#!/usr/bin/env bash
# 自托管 runner 不是 GitHub 的镜像。缺工具的时候要一句话说清楚缺哪个，而不是让链接器在四十层依赖
# 之后报一句看不懂的错。
#
# 用法：bash scripts/ci-preflight.sh <job>
#   rust       根工作区的门禁
#   chain      链（pallets 与 runtime，wasm 目标）
#   chain-node 链节点（额外要 libclang 与 protoc）
#   app        外壳的 Linux 打包（额外要 webkit2gtk 等系统库）
#   ui         界面（额外要 node 与 pnpm）
#
# 检查只看「这台机器上有没有」，装什么由工作流自己的步骤负责；这里不装任何东西。
set -u

mode=${1:-}
if [ -z "$mode" ]; then
    echo "preflight: usage: $0 <rust|chain|chain-node|app|ui>" >&2
    exit 2
fi

missing=()

need() {
    command -v "$1" >/dev/null 2>&1 || missing+=("$1")
}

need_rust() {
    need cargo
    need rustc
    if command -v rustc >/dev/null 2>&1; then
        # rust-toolchain.toml 钉的是 1.99.0；更老的编译器连 edition 2024 都不认。
        version=$(rustc --version 2>/dev/null | awk '{print $2}')
        if [ -n "$version" ]; then
            major=$(printf '%s' "$version" | cut -d. -f1)
            minor=$(printf '%s' "$version" | cut -d. -f2)
            if [ "$major" -lt 1 ] || { [ "$major" -eq 1 ] && [ "$minor" -lt 99 ]; }; then
                missing+=("rustc >= 1.99.0 (found $version; rust-toolchain.toml asks for 1.99.0)")
            fi
        fi
    fi
}

need_pkg() {
    # pkg-config 文件：系统库的「有没有装开发包」这一问。
    if command -v pkg-config >/dev/null 2>&1; then
        pkg-config --exists "$1" 2>/dev/null || missing+=("$1 (pkg-config: $(apt_hint "$1"))")
    else
        missing+=("pkg-config")
    fi
}

apt_hint() {
    case "$1" in
        webkit2gtk-4.1) echo "apt install libwebkit2gtk-4.1-dev" ;;
        gtk+-3.0) echo "apt install libgtk-3-dev" ;;
        libsoup-3.0) echo "apt install libsoup-3.0-dev" ;;
        javascriptcoregtk-4.1) echo "apt install libjavascriptcoregtk-4.1-dev" ;;
        *) echo "install the -dev package for $1" ;;
    esac
}

case "$mode" in
    rust)
        need_rust
        need git
        ;;
    chain)
        need_rust
        need git
        if command -v rustup >/dev/null 2>&1; then
            rustup target list --installed 2>/dev/null | grep -qx wasm32v1-none ||
                missing+=("rustup target wasm32v1-none (rustup target add wasm32v1-none)")
        fi
        ;;
    chain-node)
        need_rust
        need git
        need protoc
        if ! ldconfig -p 2>/dev/null | grep -q libclang; then
            missing+=("libclang (apt install libclang-dev)")
        fi
        # 这个 job 的 debug 目标实测要几十 GB；自托管 runner 的盘不一定是新的。
        free_gb=$(df -Pk "$PWD" | awk 'NR==2 {printf "%d", $4/1024/1024}')
        if [ -n "$free_gb" ] && [ "$free_gb" -lt 30 ]; then
            missing+=("at least 30 GB free on the build volume (found ${free_gb} GB)")
        fi
        ;;
    app)
        need_rust
        need git
        need node
        need pnpm
        need_pkg webkit2gtk-4.1
        need_pkg gtk+-3.0
        need_pkg libsoup-3.0
        need_pkg javascriptcoregtk-4.1
        ;;
    ui)
        need git
        need node
        need pnpm
        ;;
    *)
        echo "preflight: unknown job '$mode'" >&2
        exit 2
        ;;
esac

if [ ${#missing[@]} -gt 0 ]; then
    echo "preflight: this runner is missing what the '$mode' job needs:" >&2
    for item in "${missing[@]}"; do
        echo "  - $item" >&2
    done
    echo "" >&2
    echo "Install these on the runner and re-run; see docs/PROJECT-CONSTRAINTS.md for the toolchain pin." >&2
    exit 1
fi

echo "preflight: '$mode' has everything it needs"
