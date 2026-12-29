#!/bin/bash
# macOS system Bash. The temporary package is never opened or installed.
set -euo pipefail
if [[ $# == 0 || ( $# == 1 && ( ${1:-} == -h || ${1:-} == --help ) ) ]]; then
    cat <<'HELP'
scripts/check-m0-macos.sh --build
在 Mac 上离线运行逻辑测试，构建并核验临时签名包，结束后删除。
需要本机架构的 Rust、Apple 开发工具和已缓存的依赖。不会启动应用或执行真机交互。
HELP
    exit 0
fi
if [[ $# != 1 || $1 != --build ]]; then
    printf '%s\n' '参数无效。请使用 --help 或 --build。'
    exit 2
fi

# Only fixed labels and validated values may reach the caller.
exec 3>&1 </dev/null >/dev/null 2>&1
umask 077
unset CDPATH CLIPLOOM_TEST_MACOS_PASTEBOARD
export RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER=
export LC_ALL=C CARGO_NET_OFFLINE=true RUSTUP_AUTO_INSTALL=0
export CLIPLOOM_SIGN_IDENTITY=- MACOSX_DEPLOYMENT_TARGET=11.0
work=
stage='需要在 macOS 上执行'
finish() {
    local status=$?
    trap - EXIT
    cd /
    if [[ -n "$work" ]] && ! /bin/rm -rf "$work"; then
        stage='临时目录清理'
        status=1
    fi
    if [[ $status != 0 ]]; then
        printf '自检失败 · %s\n' "$stage" >&3
    else
        printf '%s\n' '自检通过 · 临时包已清除' >&3
    fi
    printf '%s\n' '人工待验 · 启动、授权、剪贴板、快捷键、实际粘贴、锁屏和性能' >&3
    exit "$status"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM

[[ $(/usr/bin/uname -s) == Darwin ]] || exit 1
stage='系统版本和原生架构检查'
version=$(/usr/bin/sw_vers -productVersion)
[[ $version =~ ^[0-9]+\.[0-9]+(\.[0-9]+)?$ ]]
arch=$(/usr/bin/uname -m)
case "$arch" in
    arm64) host=aarch64-apple-darwin ;;
    x86_64) host=x86_64-apple-darwin ;;
    *) exit 1 ;;
esac
printf '系统 · macOS %s · %s\n' "$version" "$arch" >&3
[[ $(/usr/sbin/sysctl -in sysctl.proc_translated) != 1 ]]

stage='已安装的 Apple 开发工具与 SDK'
developer=$(/usr/bin/xcode-select -p)
[[ -x "$developer/usr/bin/clang" || -x "$developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clang" ]]
/usr/bin/xcrun --sdk macosx --show-sdk-version

# The existing packager writes dist/macos relative to itself. Stage a private
# source tree so neither an existing bundle nor a shared build cache is used.
stage='临时工作区准备'
cd "$(dirname "$0")/.."
work=$(/usr/bin/mktemp -d /tmp/cliploom-m0.XXXXXXXX)
/usr/bin/tar --exclude=target -cf - Cargo.toml Cargo.lock native tests vendor/cpui \
    packaging/macos scripts/package-macos.sh | /usr/bin/tar -xf - -C "$work"
cd "$work"
export CARGO_TARGET_DIR="$work/target" TMPDIR="$work"
stage='本机 Rust 工具链与架构匹配'
[[ $(rustc -vV | awk '/^host: / {print $2}') == "$host" ]]
cargo -V
stage='包描述和图标预检'
/bin/bash scripts/package-macos.sh --check

stage='离线逻辑测试与依赖缓存'
# Only libtest harnesses, including offscreen CPUI frames. Do not run any
# harness-free desktop target, even if the caller left a test switch set.
suites=(capture cpui_isolation history keyboard lifecycle runtime submission)
targets=(--lib --bin cliploom)
for suite in "${suites[@]}"; do targets+=(--test "$suite"); done
passed=$(cargo test --frozen --target "$host" --color never "${targets[@]}" \
    -- --color never --skip platform::macos::board::isolated |
    awk -v expected=$((${#suites[@]} + 2)) '
         /^test result: ok\. [0-9]+ passed; 0 failed;/ {sets++; n += $4; if (!$4) empty=1}
         END {if (sets != expected || empty) exit 1; print n}')
printf '离线逻辑测试 · %s 项通过\n' "$passed" >&3
stage='本机 release 构建与链接'
cargo build --frozen --release --target "$host" --bin cliploom
printf '%s\n' '本机构建 · 通过' >&3
stage='临时打包、签名与首次核验'
/bin/bash scripts/package-macos.sh
printf '%s\n' '打包与 ad hoc 签名 · 通过' >&3
stage='包结构、签名和架构核验'
/bin/bash scripts/package-macos.sh --verify
exe=dist/macos/Cliploom.app/Contents/MacOS/Cliploom
[[ $(/usr/bin/lipo -archs "$exe") == "$arch" ]]
printf '%s\n' '包结构、签名和架构核验 · 通过' >&3
stage='临时包主程序摘要'
sha=$(/usr/bin/shasum -a 256 "$exe" | awk '{print $1}')
[[ $sha =~ ^[a-f0-9]{64}$ ]]
printf '临时包主程序 SHA-256 · %s\n' "$sha" >&3
