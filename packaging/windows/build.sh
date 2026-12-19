#!/bin/sh
# Builds TagCraft for Windows on Linux and makes the release files in dist/ (package.sh):
#   tagcraft-<version>-windows-x86_64-setup.exe   (NSIS installer)
#   tagcraft-<version>-windows-x86_64.zip         (portable: unzip and run TagCraft.exe)
# Needs: clang, lld, llvm (llvm-rc), nsis (makensis), zip or 7z, the project's Rust toolchain
# with the x86_64-pc-windows-msvc target and cargo-xwin, which downloads Microsoft's CRT and
# Windows SDK on first use (using it means accepting Microsoft's licence for them).
# The release workflow builds on Windows itself instead and runs package.sh there.
set -e
here="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$here"
tc="$here/.toolchain"
target=x86_64-pc-windows-msvc

RUSTUP_HOME="$tc/rustup" CARGO_HOME="$tc/cargo" PATH="$tc/cargo/bin:$PATH" \
  cargo xwin build --release --target "$target"

sh packaging/windows/package.sh "target/$target/release/tagcraft.exe"
