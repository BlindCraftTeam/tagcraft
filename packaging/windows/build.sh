#!/bin/sh
# Builds TagCraft for Windows on Linux and makes the release files in dist/:
#   TagCraft-<version>-windows-x64-setup.exe   (NSIS installer)
#   TagCraft-<version>-windows-x64.zip         (portable: unzip and run TagCraft.exe)
# Needs: clang, lld, llvm (llvm-rc), nsis (makensis), zip or 7z, the project's Rust toolchain
# with the x86_64-pc-windows-msvc target and cargo-xwin, which downloads Microsoft's CRT and
# Windows SDK on first use (using it means accepting Microsoft's licence for them).
set -e
here="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$here"
tc="$here/.toolchain"
target=x86_64-pc-windows-msvc
ver="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"

RUSTUP_HOME="$tc/rustup" CARGO_HOME="$tc/cargo" PATH="$tc/cargo/bin:$PATH" \
  cargo xwin build --release --target "$target"

stage="$here/build-windows/TagCraft"
rm -rf "$here/build-windows"
mkdir -p "$stage/docs/images" "$stage/licenses" dist
cp "target/$target/release/tagcraft.exe" "$stage/TagCraft.exe"
cp docs/MANUAL.md docs/MANUAL.html docs/FEATURES.md docs/MCP.md "$stage/docs/"
cp docs/images/*.png "$stage/docs/images/"
# Windows text files: CRLF line ends so Notepad shows them right
crlf() { sed 's/\r\{0,1\}$/\r/' "$1" > "$2"; }
crlf LICENSE "$stage/licenses/LICENSE.txt"
crlf third_party/tesseract-5.5.4/LICENSE "$stage/licenses/tesseract-LICENSE.txt"
crlf third_party/leptonica-1.87.0/leptonica-license.txt "$stage/licenses/leptonica-LICENSE.txt"
crlf assets/icons/LICENSE.txt "$stage/licenses/phosphor-LICENSE.txt"
crlf assets/fonts/LICENSE.txt "$stage/licenses/glyphless-font-LICENSE.txt"
crlf packaging/windows/README.txt "$stage/README.txt"

# portable zip
rm -f "dist/TagCraft-$ver-windows-x64.zip"
(cd "$here/build-windows" && if command -v zip >/dev/null; then zip -qr9 "$here/dist/TagCraft-$ver-windows-x64.zip" TagCraft; else 7z a -tzip -mx=9 -bso0 "$here/dist/TagCraft-$ver-windows-x64.zip" TagCraft; fi)

# installer
makensis -V2 -DVERSION="$ver" -DSTAGE="$stage" -DOUTFILE="$here/dist/TagCraft-$ver-windows-x64-setup.exe" packaging/windows/tagcraft.nsi
echo "Made dist/TagCraft-$ver-windows-x64-setup.exe and dist/TagCraft-$ver-windows-x64.zip"
