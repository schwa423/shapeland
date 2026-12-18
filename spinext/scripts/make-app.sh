#!/usr/bin/env bash
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Usage: spinext/scripts/make-app.sh
#
# Builds `spinext-timing` (release, --offline) and makes the bundle
# target/timing-app/SpinextTiming.app around the binary: an Info.plist
# with the project's own bundle identifier and the binary as
# Contents/MacOS/spinext-timing. No Game Mode key; nothing is signed
# beyond the signature the linker gives the binary. A bundle already
# there is replaced. (design/009, "The window", "Frontmost".)
#
# The `app` subcommand is started through Launch Services, which makes it
# a foreground app (`man open`; -W waits for it to exit, -n opens a new
# instance):
#
#   open -n -W --stdout LOG --stderr LOG \
#       target/timing-app/SpinextTiming.app --args app --out DIR [options]
#
# `open -W` does not return the app's exit status: the app's own lines in
# LOG, and its row in DIR/runs.tsv, say how it ended.

set -euo pipefail

if [ "$#" -ne 0 ]; then
    echo "usage: $0" >&2
    exit 2
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
cargo build --offline --release -p spinext-timing --bin spinext-timing

APP="$ROOT/target/timing-app/SpinextTiming.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$ROOT/target/release/spinext-timing" "$APP/Contents/MacOS/spinext-timing"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key>
    <string>dev.shapeland.spinext-timing</string>
    <key>CFBundleName</key>
    <string>SpinextTiming</string>
    <key>CFBundleExecutable</key>
    <string>spinext-timing</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>CFBundleShortVersionString</key>
    <string>0.0.1</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
echo "made $APP"
