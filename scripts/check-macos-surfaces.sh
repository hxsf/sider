#!/usr/bin/env bash
# Exercise private IOSurfaces without opening an application or a test window.
# The upstream renderer test target also embeds fonts from the upstream tree.
set -euo pipefail
if [[ $(uname -s) != Darwin || $# != 1 ]]; then
    echo "macOS usage: $0 /path/to/upstream/assets/fonts | --download" >&2
    exit 2
fi
umask 077
root=$(cd "$(dirname "$0")/.." && pwd -P)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
dest="$build/vendor/assets/fonts"
mkdir -p "$dest"
commit=1ae45c625a4f63c00e7c4814a406711393dda7bc
while read -r digest name; do
    if [[ $1 == --download ]]; then
        curl -fsSL --proto '=https' "https://raw.githubusercontent.com/DEEIX-AI/cpui/$commit/assets/fonts/$name" -o "$dest/$name"
    else
        cp "$1/$name" "$dest/$name"
    fi
    printf '%s  %s\n' "$digest" "$dest/$name" | shasum -a 256 -c -
done <<'FONTS'
686914333e77a620c85b35481064788deb33fc25f69901bdbf296c1bbc26a7fe GeistMono-Regular.ttf
40d692fce188e4471e2b3cba937be967878f631ad3ebbbdcd587687c7ebe0c82 Inter-Regular.ttf
78a843fade9d4612a5567302fb595b56976eb5fcebf4fea5a5912d638bafcde3 Inter-SemiBold.ttf
FONTS

# Never add font binaries, build outputs or a sibling workspace to the checkout.
(cd "$root" && tar --exclude=target -cf - Cargo.toml Cargo.lock native tests vendor/cpui) | tar -xf - -C "$build"
cd "$build"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
cargo test --frozen -p cpui-render --lib -- present::apple::burst:: --test-threads=1
