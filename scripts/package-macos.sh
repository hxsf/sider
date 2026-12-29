#!/bin/bash
# Compatible with the system Bash on macOS. Never installs, launches or grants
# accessibility access. Signing happens after assembling the complete bundle.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
assets="$root/packaging/macos"
out="$root/dist/macos"
bundle="$out/Cliploom.app"
mode=${1:-build}
die() { printf 'Cliploom: %s\n' "$*" >&2; exit 1; }

case "$mode" in
    -h|--help)
        cat <<'HELP'
scripts/package-macos.sh            Build and sign dist/macos/Cliploom.app on a Mac.
scripts/package-macos.sh --check    Check the generated plist and icon. Linux needs Python 3.
scripts/package-macos.sh --verify   Verify the existing app, executable and signature.

The default is a local ad hoc signature. Rebuilds may require renewing
Accessibility consent. To use a Keychain identity and a secure timestamp, set
CLIPLOOM_SIGN_IDENTITY to a signing certificate name or fingerprint. Set
CLIPLOOM_BUILD_NUMBER to an integer from 1 to 9999 (default 1).
This creates a local bundle. Public distribution also requires notarization.
HELP
        exit 0 ;;
    build|--check|--verify) ;;
    *) die "unknown option $mode, see --help" ;;
esac
[[ $# -le 1 ]] || die 'unexpected arguments, see --help'
version=$(awk -F '"' '
    /^\[package\]/ {pkg=1; next}
    /^\[/ {pkg=0}
    pkg && /^version[[:space:]]*=/ {print $2; exit}
' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][a-zA-Z0-9.+-]+)?$ ]] || die 'invalid Cargo version'
short=${version%%[-+]*}
build=${CLIPLOOM_BUILD_NUMBER:-1}
[[ "$build" =~ ^[1-9][0-9]{0,3}$ ]] || die 'invalid build number'
export MACOSX_DEPLOYMENT_TARGET=11.0
source_icon="$assets/Cliploom.icns"
[[ -f "$source_icon" && -s "$source_icon" && ! -L "$source_icon" ]] || die 'missing or invalid source icon'

make_plist() {
    local icon='<key>CFBundleIconFile</key><string>Cliploom.icns</string>'
    sed -e "s/@VERSION@/$version/g" -e "s/@SHORT_VERSION@/$short/g" \
        -e "s/@BUILD@/$build/g" -e "s/@MIN_OS@/$MACOSX_DEPLOYMENT_TARGET/g" \
        -e "s|<!-- @ICON@ -->|$icon|" "$assets/Info.plist.in" > "$1"
}

check_plist() {
    local icon_file=$2 revision=${3:-current}
    if [[ $(uname -s) == Darwin ]]; then
        /usr/bin/plutil -lint "$1"
        local full product number
        full=$(/usr/libexec/PlistBuddy -c 'Print :CliploomVersion' "$1")
        product=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$1")
        number=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$1")
        [[ "$product" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ &&
           "$product" == "${full%%[-+]*}" &&
           "$number" =~ ^[1-9][0-9]{0,3}$ ]] || die 'unexpected bundle version'
        if [[ "$revision" == current ]]; then
            [[ "$full" == "$version" ]] || die 'bundle version differs from Cargo.toml'
            # A previously built app may have a custom build number. Only pin
            # it on re-verification if the caller explicitly supplied one.
            if [[ "$mode" != --verify || -n "${CLIPLOOM_BUILD_NUMBER:-}" ]]; then
                [[ "$number" == "$build" ]] || die 'unexpected build number'
            fi
        fi
        [[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$1") == Cliploom &&
           $(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$1") == org.cliploom.desktop &&
           $(/usr/libexec/PlistBuddy -c 'Print :CFBundlePackageType' "$1") == APPL &&
           $(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$1") == "$MACOSX_DEPLOYMENT_TARGET" &&
           $(/usr/libexec/PlistBuddy -c 'Print :LSUIElement' "$1") == true ]] || die 'unexpected bundle identity'
        local icon_name
        icon_name=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIconFile' "$1" 2>/dev/null || true)
        if [[ "$revision" == current || -f "$icon_file" || -n "$icon_name" ]]; then
            [[ "$icon_name" == Cliploom.icns && -f "$icon_file" && -s "$icon_file" && ! -L "$icon_file" ]] || die 'missing or mismatched icon'
            [[ $(/usr/bin/sips -g format "$icon_file") == *'format: icns'* ]] || die 'invalid icon'
            if [[ "$revision" == current ]]; then
                /usr/bin/cmp -s "$source_icon" "$icon_file" || die 'bundle icon differs from source'
            fi
        fi
        printf 'Bundle version %s (%s)\n' "$full" "$number"
    else
        python3 - "$1" "$version" "$short" "$build" "$MACOSX_DEPLOYMENT_TARGET" "$icon_file" <<'PY'
import pathlib, plistlib, struct, sys
with open(sys.argv[1], 'rb') as stream:
    data = plistlib.load(stream)
expected = dict(CFBundleExecutable="Cliploom", CFBundleIdentifier="org.cliploom.desktop",
                LSUIElement=True, CFBundlePackageType="APPL", CliploomVersion=sys.argv[2],
                CFBundleShortVersionString=sys.argv[3], CFBundleVersion=sys.argv[4],
                LSMinimumSystemVersion=sys.argv[5], CFBundleIconFile="Cliploom.icns")
for key, value in expected.items():
    if data.get(key) != value:
        sys.exit(f"invalid {key}")
icon = pathlib.Path(sys.argv[6])
if not icon.is_file() or icon.is_symlink():
    sys.exit("missing or mismatched icon")
raw = icon.read_bytes()
if len(raw) <= 8 or raw[:8] != struct.pack(">4sI", b"icns", len(raw)):
    sys.exit("invalid icns header")
at = 8
while at < len(raw):
    length = int.from_bytes(raw[at + 4:at + 8], "big")
    if length <= 8 or at + length > len(raw):
        sys.exit("invalid icns entry")
    at += length
PY
    fi
}

# Enforce the one-executable layout before accepting or replacing any bundle.
verify_app() {
    local app=$1 exe="$1/Contents/MacOS/Cliploom" other linked
    [[ -d "$app" && ! -L "$app" && -f "$exe" && -x "$exe" ]] || die 'missing or invalid app'
    other=$(cd "$app" && find . ! -type d \
        ! \( -type f \( -path ./Contents/Info.plist -o -path ./Contents/MacOS/Cliploom \
        -o -path ./Contents/Resources/Cliploom.icns -o -path ./Contents/_CodeSignature/CodeResources \) \) -print)
    [[ -z "$other" ]] || die 'unexpected file or symlink in the app'
    check_plist "$app/Contents/Info.plist" "$app/Contents/Resources/Cliploom.icns" "${2:-current}"
    [[ $(/usr/bin/file -b "$exe") == *Mach-O*executable* ]] || die 'expected a Mach-O executable'
    linked=$(/usr/bin/otool -L "$exe" | awk 'NR>1 && $1 !~ /^\/(System\/Library|usr\/lib)\// {print $1}')
    [[ -z "$linked" ]] || die "non-system dependency: $linked"
    /usr/bin/codesign --verify --strict --verbose=2 "$app"
}

if [[ "$mode" == --check ]]; then
    scratch=$(mktemp -d "${TMPDIR:-/tmp}/cliploom-plist.XXXXXXXX")
    trap 'rm -rf "$scratch"' EXIT
    make_plist "$scratch/Info.plist"
    check_plist "$scratch/Info.plist" "$assets/Cliploom.icns"
    printf 'Validated Cliploom %s (%s) bundle metadata. No binary built or signed.\n' "$version" "$build"
    exit 0
fi
[[ $(uname -s) == Darwin ]] || die 'build/signature verification requires macOS. Use --check for plist validation'
if [[ "$mode" == --verify ]]; then
    verify_app "$bundle"
    /usr/bin/codesign --display --verbose=2 "$bundle"
    exit 0
fi

host=$(rustc -vV | awk '/^host: / {print $2}')
case "$host" in
    aarch64-apple-darwin|x86_64-apple-darwin) ;;
    *) die "unsupported host $host" ;;
esac
target=${CARGO_TARGET_DIR:-$root/.stage/macos}
cargo build --locked --release --target "$host" --target-dir "$target" --bin cliploom
mkdir -p "$out"
stage=$(mktemp -d "$out/.cliploom.XXXXXXXX")
cleanup() {
    if [[ -d "$stage/previous.app" && ! -e "$bundle" ]]; then
        mv "$stage/previous.app" "$bundle" || return 1
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
app="$stage/Cliploom.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$target/$host/release/cliploom" "$app/Contents/MacOS/Cliploom"
make_plist "$app/Contents/Info.plist"
install -m 644 "$source_icon" "$app/Contents/Resources/Cliploom.icns"

identity=${CLIPLOOM_SIGN_IDENTITY:--}
stamp=--timestamp
[[ "$identity" != - ]] || stamp=--timestamp=none
/usr/bin/codesign --force --options runtime "$stamp" --sign "$identity" "$app"
verify_app "$app"
if [[ -e "$bundle" || -L "$bundle" ]]; then
    # A previously signed version may have a different version and artwork.
    # Retain its identity, layout, dependency and signature checks.
    verify_app "$bundle" previous
    mv "$bundle" "$stage/previous.app"
fi
mv "$app" "$bundle"
/usr/bin/codesign --display --verbose=2 "$bundle"
printf 'Cliploom %s (%s) for %s: %s\n' "$version" "$build" "$host" "$bundle"
