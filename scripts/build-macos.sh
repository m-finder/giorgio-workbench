#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
cargo build --release --locked --bin gw

app="target/release/gw.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/gw "$app/Contents/MacOS/gw"
cp macos/Info.plist "$app/Contents/Info.plist"
cp assets/gw.icns "$app/Contents/Resources/gw.icns"
codesign --force --sign - "$app"
