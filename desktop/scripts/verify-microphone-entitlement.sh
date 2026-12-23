#!/bin/bash
# Check the signed executable, not just the source plist: re-signing can drop it.
set -euo pipefail
app="${1:?Usage: verify-microphone-entitlement.sh /path/to/ShuoType.app}"
entitlements="$(mktemp -t shuotype-microphone-entitlements)"
trap 'rm -f "$entitlements"' EXIT
codesign --verify --deep --strict "$app"
codesign -d --entitlements - --xml "$app/Contents/MacOS/shuotype" > "$entitlements" 2>/dev/null
python3 - "$entitlements" <<'PY'
import plistlib
import sys
try:
    with open(sys.argv[1], 'rb') as f:
        entitlements = plistlib.load(f)
except (plistlib.InvalidFileException, ValueError):
    raise SystemExit('ShuoType has no readable signed entitlements')
if entitlements.get('com.apple.security.device.audio-input') is not True:
    raise SystemExit('ShuoType is missing the signed microphone audio-input entitlement')
PY
echo "Signed microphone entitlement verified: $app"
