#!/usr/bin/env bash
# Gives a local build the released app's identity (so it opens the real profile), as
# scripts/release/gpui-archive.sh does, minus every Sparkle key. Then re-signs ad hoc.
set -euo pipefail
app=$1
repo=$(cd "$(dirname "$0")/../.." && pwd)
source "$repo/version.env"
plist="$app/Contents/Info.plist"
for kv in CFBundleIdentifier=com.ardia.browser CFBundleName=Ardia CFBundleDisplayName=Ardia \
  CFBundleShortVersionString="$ARDIA_VERSION" CFBundleVersion="$ARDIA_BUILD" ArdiaMacApp=gpui; do
  plutil -replace "${kv%%=*}" -string "${kv#*=}" "$plist"
done
python3 -I - "$repo/crates/ardia-app/resources/release/Info.plist" "$plist" <<'PY'
import plistlib, sys
source = plistlib.load(open(sys.argv[1], "rb"))
target = plistlib.load(open(sys.argv[2], "rb"))
target.update({k: v for k, v in source.items() if k.startswith(("AC", "NS")) or k == "CFBundleLocalizations"})
target.setdefault("CFBundleURLTypes", []).append({"CFBundleURLName": "Ardia made apps", "CFBundleURLSchemes": ["ardia-app"]})
assert not any(k.startswith("SU") for k in target), "a Sparkle key got in"
plistlib.dump(target, open(sys.argv[2], "wb"))
PY
# The program inside every app made from a website, and the links it sends.
mkdir -p "$app/Contents/Helpers"
xcrun swiftc -O -target arm64-apple-macos14.0 "$repo/scripts/mine/app-launcher.swift" -o "$app/Contents/Helpers/ArdiaAppLauncher"
"$repo/scripts/mine/rust-stamp.sh" > "$app/Contents/Resources/ardia-rust.txt"
"$repo/scripts/mine/dress.sh" "$app"
[[ $(plutil -extract CFBundleIdentifier raw "$plist") == com.ardia.browser ]]
