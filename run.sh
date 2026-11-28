#!/bin/sh
# Starts TagCraft as you, on your normal desktop (outside the Craft Anything sandbox), so it
# can open and save your own files. Pass a PDF to open it straight away: ./run.sh file.pdf
here="$(cd "$(dirname "$0")" && pwd)"
bin="$here/target/release/tagcraft"
[ -x "$bin" ] || "$here/cargo.sh" build --release --quiet
if [ -n "$FLATPAK_ID" ] && command -v flatpak-spawn >/dev/null 2>&1; then
  exec flatpak-spawn --host "$bin" "$@"
fi
exec "$bin" "$@"
