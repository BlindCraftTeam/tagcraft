#!/bin/sh
# Runs the project's own Rust toolchain (installed in .toolchain/) on the host system,
# because the Craft Anything sandbox has no linker.
here="$(cd "$(dirname "$0")" && pwd)"
tc="$here/.toolchain"
if [ -x /usr/bin/flatpak-spawn ] && [ -n "$FLATPAK_ID" ]; then
  exec flatpak-spawn --host --directory="$here" env RUSTUP_HOME="$tc/rustup" CARGO_HOME="$tc/cargo" "$tc/cargo/bin/cargo" "$@"
else
  cd "$here" && RUSTUP_HOME="$tc/rustup" CARGO_HOME="$tc/cargo" exec "$tc/cargo/bin/cargo" "$@"
fi
