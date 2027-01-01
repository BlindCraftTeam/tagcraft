#!/bin/sh
# Makes dist/tagcraft-<version>-macos-universal.dmg on a Mac: builds for Apple silicon and
# Intel, joins them into one program, and puts "TagCraft.app" (with the manual and licences in
# its Resources) in a disk image with a link to Applications. Run from the repository root.
# Needs Rust and CMake. The app is not signed.
set -e
ver="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
# The oldest macOS the app runs on; Tesseract and Leptonica are built for it too.
export MACOSX_DEPLOYMENT_TARGET=11.0
rustup target add aarch64-apple-darwin x86_64-apple-darwin
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --target "$t"
done
rm -rf build-mac
app="build-mac/dmg/TagCraft.app"
res="$app/Contents/Resources"
mkdir -p "$app/Contents/MacOS" "$res/docs/images" "$res/licenses" dist
lipo -create -output "$app/Contents/MacOS/tagcraft" \
  target/aarch64-apple-darwin/release/tagcraft \
  target/x86_64-apple-darwin/release/tagcraft
lipo -info "$app/Contents/MacOS/tagcraft"
sed "s/@VERSION@/$ver/g" packaging/macos/Info.plist.in > "$app/Contents/Info.plist"
# the manual (? > User Manual looks in Contents/Resources/docs), feature list and MCP guide
cp docs/MANUAL.md docs/MANUAL.html docs/FEATURES.md docs/MCP.md "$res/docs/"
cp docs/images/*.png "$res/docs/images/"
cp LICENSE "$res/licenses/LICENSE.txt"
cp third_party/tesseract-5.5.4/LICENSE "$res/licenses/tesseract-LICENSE.txt"
cp third_party/leptonica-1.87.0/leptonica-license.txt "$res/licenses/leptonica-LICENSE.txt"
cp assets/icons/LICENSE.txt "$res/licenses/phosphor-LICENSE.txt"
cp assets/fonts/LICENSE.txt "$res/licenses/glyphless-font-LICENSE.txt"
# WordCraft's code and the fonts and data it builds in (Word files; see vendor/README.md)
mkdir -p "$res/licenses/wordcraft"
cp vendor/wordcraft-licenses/*.txt "$res/licenses/wordcraft/"
set_dir=build-mac/AppIcon.iconset
mkdir -p "$set_dir"
for n in 16 32 128 256 512; do
  cp "packaging/icons/tagcraft-$n.png" "$set_dir/icon_${n}x${n}.png"
done
cp packaging/icons/tagcraft-32.png "$set_dir/icon_16x16@2x.png"
cp packaging/icons/tagcraft-64.png "$set_dir/icon_32x32@2x.png"
cp packaging/icons/tagcraft-256.png "$set_dir/icon_128x128@2x.png"
cp packaging/icons/tagcraft-512.png "$set_dir/icon_256x256@2x.png"
iconutil -c icns -o "$res/AppIcon.icns" "$set_dir"
ln -s /Applications build-mac/dmg/Applications
out="dist/tagcraft-${ver}-macos-universal.dmg"
rm -f "$out"
# hdiutil sometimes sizes the image too small from the folder alone ("No space left on device"):
# the folder's size plus a quarter and 20 MB
mb=$(( $(du -sm build-mac/dmg | cut -f1) * 5 / 4 + 20 ))
hdiutil create -volname "TagCraft" -srcfolder build-mac/dmg -size "${mb}m" -format UDZO -ov "$out"
echo "Made $out"
