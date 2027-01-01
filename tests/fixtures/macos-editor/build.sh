#!/bin/bash
# Build the external receiver, never launch it on the build machine.
set -euo pipefail
umask 077
cd "$(dirname "$0")"
dir=${1:-../../../.stage/macos-receiver}
mkdir -p "$dir"
root=$(mktemp -d "$dir/Receiver.XXXXXXXX")
out="$root/Receiver.app"
mkdir -p "$out/Contents/MacOS"
cp Info.plist "$out/Contents/Info.plist"
plutil -lint "$out/Contents/Info.plist"
xcrun --no-cache clang -target arm64-apple-macos14.0 -O2 -Wall -Werror -fobjc-arc \
    -framework AppKit -framework Foundation Receiver.m -o "$out/Contents/MacOS/Receiver"
codesign --force -s - "$out"
codesign --verify --strict "$out"
file "$out/Contents/MacOS/Receiver"
echo "$out"
