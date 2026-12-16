#!/bin/bash
# The ready-to-play build: a packaged OpenMetalCrush (tools/release/package-<platform>.sh, run first) with OpenMTM2's
# free pack and its POD.INI beside the game, so it starts with no Monster Truck Madness 2 installed. The game finds the
# POD.INI beside its executable (or beside the .app on macOS) and mounts what it lists, as with any MTM2 folder.
#
#   tools/release/add-free-pack.sh macos|windows|linux
#
# Writes dist/OpenMetalCrush-<version>-<platform>-freepack.zip (.tar.gz on Linux). Every archive is checked against
# pack.json's size and SHA-1, and POD.INI must list exactly the pack's archives.
#   OMC_FREE_PACK   the free pack's folder (default ../openmtm2.github.io/freepack, https://openmtm2.github.io/freepack/):
#                   pack.json, POD.INI and the PODs. Read only.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

PLATFORM="${1:-}"
NAME=OpenMetalCrush
PACK="${OMC_FREE_PACK:-$ROOT/../openmtm2.github.io/freepack}"
PY="$(command -v python3 || command -v python)"
# Python on Windows ends its lines with CR LF: every answer read from it drops the CRs.
VERSION="$(cargo metadata --no-deps --format-version 1 | "$PY" -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="openmetalcrush"))' | tr -d '\r')"
DIST="$ROOT/dist"
PKG="$ROOT/target/release-package"

case "$PLATFORM" in
  macos) SUFFIX=macos-arm64; FROM="$PKG/macos/$NAME.app" ;;
  windows) SUFFIX=windows-x64; FROM="$PKG/windows/$NAME-$VERSION-windows-x64" ;;
  linux) SUFFIX=linux-x64; FROM="$PKG/linux/$NAME-$VERSION-linux-x64" ;;
  *) echo "usage: $0 macos|windows|linux" >&2; exit 2 ;;
esac
[ -e "$FROM" ] || { echo "$FROM is missing: run tools/release/package-$PLATFORM.sh first" >&2; exit 1; }
[ -f "$PACK/pack.json" ] && [ -f "$PACK/POD.INI" ] || { echo "no free pack at $PACK (pack.json and POD.INI)" >&2; exit 1; }

echo "== $NAME $VERSION for $SUFFIX with the free pack ($PACK)"

# The pack, checked: each archive's size and SHA-1 as pack.json has them, and POD.INI naming the same archives.
PODS="$("$PY" - "$PACK" <<'PY'
import hashlib, json, os, sys
pack = sys.argv[1]
desc = json.load(open(os.path.join(pack, "pack.json")))
names = [f["name"] for f in desc["files"]]
for f in desc["files"]:
    path = os.path.join(pack, f["name"])
    data = open(path, "rb").read()
    if len(data) != f["size"] or hashlib.sha1(data).hexdigest() != f["sha1"]:
        sys.exit(f"{f['name']}: not the archive pack.json describes")
lines = [l.strip() for l in open(os.path.join(pack, "POD.INI"), newline="").read().splitlines() if l.strip()]
if int(lines[0]) != len(lines) - 1 or [l.upper() for l in lines[1:]] != [n.upper() for n in names]:
    sys.exit("POD.INI does not list the pack's archives in pack.json's order")
print("\n".join(names))
PY
)"
PODS="$(printf '%s\n' "$PODS" | tr -d '\r')"
echo "   $(echo "$PODS" | wc -l | tr -d ' ') archives, version $("$PY" -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$PACK/pack.json" | tr -d '\r')"

WORK="$PKG/$PLATFORM-freepack"
STAGE="$WORK/$NAME-$VERSION-$SUFFIX-freepack"
rm -rf "$WORK"
mkdir -p "$STAGE" "$DIST"

if [ "$PLATFORM" = macos ]; then
  # The signed (and, with its secrets, stapled) app as it is: ditto keeps the signature.
  ditto "$FROM" "$STAGE/$NAME.app"
else
  cp -R "$FROM/." "$STAGE/"
fi
cp "$PACK/POD.INI" "$STAGE/POD.INI"
while IFS= read -r pod; do cp "$PACK/$pod" "$STAGE/$pod"; done <<<"$PODS"

case "$PLATFORM" in
  macos) START="Open $NAME.app in this folder." ;;
  windows) START="Start openmetalcrush.exe in this folder." ;;
  linux) START="Run ./openmetalcrush in this folder." ;;
esac
cat > "$STAGE/FREE-PACK.txt" <<TXT
$NAME $VERSION with OpenMTM2's free pack

This folder plays with no Monster Truck Madness 2 installed: it holds the
free pack (OpenMTM2's own tracks, trucks, sounds and music) and a POD.INI
listing it. $START

Keep the game, POD.INI and the PODs together in one folder. More tracks and
trucks: the POD manager's mtm2.com tab, or add a POD's name to POD.INI.
To play your own MTM2 instead, copy the game into your MTM2 folder (the one
holding POD.INI), or pick that folder in Options.

The free pack's credits are in the game's About screen; its sources and the
license of every file: https://openmtm2.github.io/freepack/
TXT
if [ "$PLATFORM" = macos ]; then
  cat >> "$STAGE/FREE-PACK.txt" <<'TXT'

macOS: open the app from this folder, without moving it out. If macOS
refuses to open it, or it starts without finding the free pack, run once in
Terminal: xattr -dr com.apple.quarantine <this folder>
TXT
fi
if [ "$PLATFORM" = windows ]; then
  "$PY" - "$STAGE/FREE-PACK.txt" <<'PY'
import sys
p = sys.argv[1]
t = open(p, newline="").read().replace("\r\n", "\n").replace("\n", "\r\n")
open(p, "w", newline="").write(t)
PY
fi

case "$PLATFORM" in
  macos)
    OUT="$DIST/$NAME-$VERSION-$SUFFIX-freepack.zip"
    rm -f "$OUT"
    ditto -c -k --norsrc --noextattr --noqtn --keepParent "$STAGE" "$OUT"
    ;;
  windows)
    OUT="$DIST/$NAME-$VERSION-$SUFFIX-freepack.zip"
    rm -f "$OUT"
    if command -v zip >/dev/null; then
      (cd "$WORK" && zip -qr -X "$OUT" "$(basename "$STAGE")")
    else
      powershell -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$STAGE")' -DestinationPath '$(cygpath -w "$OUT")'"
    fi
    ;;
  linux)
    OUT="$DIST/$NAME-$VERSION-$SUFFIX-freepack.tar.gz"
    rm -f "$OUT"
    TAR_OPTS=()
    if tar --version 2>/dev/null | grep -q bsdtar; then
      export COPYFILE_DISABLE=1
      TAR_OPTS=(--no-mac-metadata --no-xattrs --uid 0 --gid 0 --uname root --gname root)
    else
      TAR_OPTS=(--owner=0 --group=0 --numeric-owner)
    fi
    (cd "$WORK" && tar "${TAR_OPTS[@]}" -czf "$OUT" "$(basename "$STAGE")")
    ;;
esac
echo "== $OUT ($(du -h "$OUT" | cut -f1))"
