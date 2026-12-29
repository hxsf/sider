#!/usr/bin/env bash
# Replay our source delta against the two exact crates.io releases without
# modifying the checkout. Pass --download to fetch a missing upstream archive.
set -euo pipefail
: "${CARGO_HOME:=$HOME/.cargo}"
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
fetch=0
if [[ "${1:-}" == --download ]]; then fetch=1; shift; fi
if (( $# > 1 )); then echo "usage: $0 [--download] [patch-output]" >&2; exit 2; fi
out="${1:-"$work/out.patch"}"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac
if [[ -e "$out" || -L "$out" ]]; then
    printf 'Choose a fresh output path. %s already exists.\n' "$out" >&2
    exit 2
fi
if command -v sha256sum >/dev/null; then
    digest=(sha256sum)
else
    digest=(shasum -a 256)
fi
mkdir -p "$work/a/vendor/cpui/render" "$work/b/vendor/cpui"
# Omit only local build artefacts resulting from standalone upstream tests.
(cd "$root/vendor/cpui" && tar --exclude=target --exclude=Cargo.lock -cf - .) |
    tar -xf - -C "$work/b/vendor/cpui"

prepare_release() {
    local name="$1" expected="$2" dst="$3" crate=""
    if [[ -d "$CARGO_HOME/registry/cache" ]]; then
        crate=$(find "$CARGO_HOME/registry/cache" -name "$name-0.4.3.crate" -print -quit)
    fi
    if [[ -z "$crate" ]]; then
        if (( !fetch )); then
            printf '%s 0.4.3 is not in the local registry cache. Use --download to fetch it.\n' "$name" >&2
            exit 1
        fi
        crate="$work/$name.crate"
        curl -fsSL --proto '=https' "https://static.crates.io/crates/$name/$name-0.4.3.crate" -o "$crate"
    fi
    printf '%s  %s\n' "$expected" "$crate" | "${digest[@]}" -c -
    tar -xf "$crate" --strip-components=1 -C "$dst" "$name-0.4.3"/{Cargo.toml,LICENSE,NOTICE,README.md,src}
}
prepare_release cpui 0b3466031864764c2d591821e232f716909dae43a9414613b539726e42946acc "$work/a/vendor/cpui"
prepare_release cpui-render 522fc3fc1aad4958923f488980df9aeb12c99b725cd1add91ab55faf0629104d "$work/a/vendor/cpui/render"

# A patch generated from an incomplete checkout could replay perfectly by
# deleting entire modules. Verify source inventory before deriving the delta.
(
    cd "$work/a/vendor/cpui"
    while IFS= read -r -d '' file; do
        if [[ ! -f "$work/b/vendor/cpui/$file" ]]; then
            printf 'Missing vendored source: vendor/cpui/%s\n' "$file" >&2
            exit 1
        fi
    done < <(find src render/src -type f -name '*.rs' -print0)
)

cd "$work"
git -c color.ui=false diff --no-index --no-ext-diff --no-prefix --abbrev=12 \
    a/vendor/cpui b/vendor/cpui >"$work/replay.patch" || test "$?" = 1
git apply --stat "$work/replay.patch"
cd "$work/a"
git apply --check "$work/replay.patch"
git apply "$work/replay.patch"
diff -qr "$work/a/vendor/cpui" "$work/b/vendor/cpui"
if (( $# == 1 )); then
    (set -C; cat "$work/replay.patch" > "$out")
    "${digest[@]}" "$out"
else
    "${digest[@]}" < "$work/replay.patch"
fi
printf 'Source delta replayed exactly.\n'
