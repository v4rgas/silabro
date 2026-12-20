#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
app="${1:?Pass the path of a new Silabro.app}"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp macos/Info.plist "$app/Contents/"
cp src/default-prompt.txt src/languages.txt "$app/Contents/Resources/"
xcrun swiftc -swift-version 5 -target "$(uname -m)-apple-macos13.0" -O macos/*.swift -o "$app/Contents/MacOS/Silabro"
codesign --force --sign "${SILABRO_SIGN_IDENTITY:-${YAPPR_SIGN_IDENTITY:--}}" "$app"
codesign --verify --strict "$app"
"$app/Contents/MacOS/Silabro" --self-test
