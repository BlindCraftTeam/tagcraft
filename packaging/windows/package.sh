#!/bin/sh
# Makes TagCraft's Windows release files in dist/ from a built tagcraft.exe:
#   tagcraft-<version>-windows-x86_64-setup.exe   (NSIS installer)
#   tagcraft-<version>-windows-x86_64.zip         (portable: unzip and run TagCraft.exe)
# Usage: package.sh <path to tagcraft.exe>. Runs on Linux (after build.sh's cross-build) and in
# Git Bash on Windows (the release workflow). Needs makensis and zip or 7z.
set -e
here="$(cd "$(dirname "$0")/../.." && pwd)"
exe="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
cd "$here"
ver="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
name="tagcraft-$ver-windows-x86_64"

stage="$here/build-windows/TagCraft"
rm -rf "$here/build-windows"
mkdir -p "$stage/docs/images" "$stage/licenses" dist
cp "$exe" "$stage/TagCraft.exe"
cp docs/MANUAL.md docs/MANUAL.html docs/FEATURES.md docs/MCP.md "$stage/docs/"
cp docs/images/*.png "$stage/docs/images/"
# Windows text files: CRLF line ends so Notepad shows them right
crlf() { sed 's/\r\{0,1\}$/\r/' "$1" > "$2"; }
crlf LICENSE "$stage/licenses/LICENSE.txt"
crlf third_party/tesseract-5.5.4/LICENSE "$stage/licenses/tesseract-LICENSE.txt"
crlf third_party/leptonica-1.87.0/leptonica-license.txt "$stage/licenses/leptonica-LICENSE.txt"
crlf assets/icons/LICENSE.txt "$stage/licenses/phosphor-LICENSE.txt"
crlf assets/fonts/LICENSE.txt "$stage/licenses/glyphless-font-LICENSE.txt"
# WordCraft's code and the fonts and data it builds in (Word files; see vendor/README.md)
mkdir -p "$stage/licenses/wordcraft"
for f in vendor/wordcraft-licenses/*.txt; do crlf "$f" "$stage/licenses/wordcraft/$(basename "$f")"; done
crlf packaging/windows/README.txt "$stage/README.txt"

# Windows programs (7z, makensis) get Windows paths in Git Bash
winpath() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }

# portable zip
rm -f "dist/$name.zip"
(cd "$here/build-windows" && if command -v zip >/dev/null; then zip -qr9 "$here/dist/$name.zip" TagCraft; else 7z a -tzip -mx=9 -bso0 "$(winpath "$here/dist/$name.zip")" TagCraft; fi)

# installer
nsis="$(command -v makensis || true)"
[ -n "$nsis" ] || nsis="/c/Program Files (x86)/NSIS/makensis.exe"
"$nsis" -V2 -DVERSION="$ver" -DSTAGE="$(winpath "$stage")" -DOUTFILE="$(winpath "$here/dist/$name-setup.exe")" "$(winpath "$here/packaging/windows/tagcraft.nsi")"
echo "Made dist/$name-setup.exe and dist/$name.zip"
