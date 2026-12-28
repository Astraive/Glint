#!/usr/bin/env bash
# Puts the built programs into Glint.app (REL-005).
#
#   bundle.sh PROGRAMS DOCUMENTS OUTPUT VERSION
#
# PROGRAMS holds glint and glint-daemon, DOCUMENTS the licence texts and the
# SBOM. The bundle is sealed with an ad-hoc signature, which Apple silicon needs
# to run it at all and which Gatekeeper does not accept. With the name of a
# Developer ID certificate in GLINT_SIGN_IDENTITY it is signed for distribution;
# notarization follows in packaging/README.md.
set -euo pipefail

programs=$1 documents=$2 app=$3/Glint.app version=$4
identity=${GLINT_SIGN_IDENTITY:--}
here=$(cd "$(dirname "$0")" && pwd)

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$programs/glint" "$programs/glint-daemon" "$app/Contents/MacOS/"
cp "$here/../../LICENSE" "$documents/THIRD-PARTY.txt" "$documents/glint.cdx.json" "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" "$here/Info.plist" >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

timestamp=--timestamp=none
[ "$identity" = - ] || timestamp=--timestamp
# Inside out: the seal of the bundle covers the program in it.
for part in "$app/Contents/MacOS/glint" "$app"; do
  codesign --force --options runtime "$timestamp" --sign "$identity" "$part"
done
codesign --verify --strict --verbose=2 "$app"
