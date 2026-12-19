#!/bin/sh
# Makes dist/tagcraft-<version>-1.x86_64.rpm from target/release/tagcraft.
# Run from the repository root after cargo build --release, on the oldest system the package
# should run on (the release workflow uses Rocky Linux 9, glibc 2.34).
set -e
ver="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
top="$PWD/build-rpm"
rm -rf "$top"
mkdir -p "$top/SPECS" dist
sed -e "s/@VERSION@/$ver/" packaging/rpm/tagcraft.spec.in > "$top/SPECS/tagcraft.spec"
rpmbuild -bb --define "_topdir $top" --define "_srcroot $PWD" "$top/SPECS/tagcraft.spec"
cp "$top"/RPMS/x86_64/tagcraft-"$ver"-1*.x86_64.rpm dist/
echo "Made $(ls dist/tagcraft-"$ver"-1*.x86_64.rpm)"
