#!/bin/sh
# Puts TagCraft's program, menu entry, icons, AppStream file, manual and licences under a prefix.
# Used by the Flatpak, Debian, RPM and Arch builds:
#   install-files.sh <program> <prefix> [licence folder name, default tagcraft]
# Run from the repository root.
set -e
program="$1"
prefix="$2"
lic="$prefix/share/licenses/${3:-tagcraft}"
id=io.github.BlindCraftTeam.TagCraft
install -Dm755 "$program" "$prefix/bin/tagcraft"
install -Dm644 "packaging/linux/$id.desktop" "$prefix/share/applications/$id.desktop"
install -Dm644 "packaging/linux/$id.metainfo.xml" "$prefix/share/metainfo/$id.metainfo.xml"
install -Dm644 packaging/tagcraft.svg "$prefix/share/icons/hicolor/scalable/apps/$id.svg"
for n in 16 24 32 48 64 128 256 512; do
  install -Dm644 "packaging/icons/tagcraft-$n.png" "$prefix/share/icons/hicolor/${n}x${n}/apps/$id.png"
done
# the manual (? > User Manual looks in ../share/tagcraft/docs beside the program), feature list
# and MCP guide. Not in share/doc: the program uses the manual, and minimal systems leave
# share/doc out (Ubuntu's minimal installs, dnf's nodocs, Arch's NoExtract).
install -Dm644 -t "$prefix/share/tagcraft/docs" docs/MANUAL.md docs/MANUAL.html docs/FEATURES.md docs/MCP.md
install -Dm644 -t "$prefix/share/tagcraft/docs/images" docs/images/*.png
# TagCraft's licence and the licences of the parts built into it
install -Dm644 LICENSE "$lic/LICENSE"
install -Dm644 third_party/tesseract-5.5.4/LICENSE "$lic/tesseract-LICENSE"
install -Dm644 third_party/leptonica-1.87.0/leptonica-license.txt "$lic/leptonica-LICENSE"
install -Dm644 assets/icons/LICENSE.txt "$lic/phosphor-LICENSE"
install -Dm644 assets/fonts/LICENSE.txt "$lic/glyphless-font-LICENSE"
# WordCraft's code and the fonts and data it builds in (Word files; see vendor/README.md)
install -Dm644 -t "$lic/wordcraft" vendor/wordcraft-licenses/*.txt
