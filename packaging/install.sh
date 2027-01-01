#!/bin/sh
# Installs TagCraft for the current user (no sudo), so it runs as you with access to your
# own files: the program goes to ~/.local/bin, the menu entry and icon to ~/.local/share.
# It builds the release version first when it is missing or older than the sources.
# Remove again with: sh packaging/install.sh --uninstall
set -e
here="$(cd "$(dirname "$0")/.." && pwd)"
bin="$here/target/release/tagcraft"
dest="$HOME/.local/bin/tagcraft"
apps="$HOME/.local/share/applications"
hicolor="$HOME/.local/share/icons/hicolor"
icons="$hicolor/scalable/apps"
sizes="16 24 32 48 64 128 256 512"

docs="$HOME/.local/share/doc/tagcraft"
# the menu entry's name is the window's app id, so Wayland taskbars show TagCraft's icon
id=io.github.BlindCraftTeam.TagCraft

if [ "$1" = "--uninstall" ]; then
  rm -f "$dest" "$apps/$id.desktop" "$apps/tagcraft.desktop" "$icons"/tagcraft*.svg
  rm -f "$docs/MANUAL.md" "$docs/MANUAL.html" "$docs/FEATURES.md" "$docs/MCP.md" "$docs"/images/*.png
  rmdir "$docs/images" "$docs" 2>/dev/null || true
  for n in $sizes; do rm -f "$hicolor/${n}x${n}/apps"/tagcraft*.png; done
  command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
  echo "TagCraft removed."
  exit 0
fi

# The app was called Tagwright before. --remove-old deletes that install's files.
if [ "$1" = "--remove-old" ]; then
  old_docs="$HOME/.local/share/doc/tagwright"
  rm -f "$HOME/.local/bin/tagwright" "$apps/tagwright.desktop" "$icons"/tagwright*.svg
  for n in $sizes; do rm -f "$hicolor/${n}x${n}/apps"/tagwright*.png; done
  rm -f "$old_docs/MANUAL.md" "$old_docs/MANUAL.html" "$old_docs"/images/*.png
  rmdir "$old_docs/images" "$old_docs" 2>/dev/null || true
  command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
  command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
  echo "The old Tagwright install was removed."
  exit 0
fi

newest_src="$(find "$here/src" "$here/Cargo.toml" -newer "$bin" 2>/dev/null | head -n 1)"
if [ ! -x "$bin" ] || [ -n "$newest_src" ]; then
  echo "Building the release version…"
  "$here/cargo.sh" build --release --quiet
fi

mkdir -p "$HOME/.local/bin" "$apps" "$icons"
install -m 755 "$bin" "$dest"
# The icon's name carries a fingerprint of its design (tagcraft-123456789), so a new design
# gets a new name: desktops cache icons by name and would otherwise keep showing the old one.
icon="tagcraft-$(cksum < "$here/packaging/tagcraft.svg" | cut -d' ' -f1)"
# absolute path, so the menu entry works even when ~/.local/bin isn't on the desktop's PATH
sed -e "s|^Exec=.*|Exec=\"$dest\" %f|" -e "s|^Icon=.*|Icon=$icon|" "$here/packaging/linux/$id.desktop" > "$apps/$id.desktop"
chmod 644 "$apps/$id.desktop"
# the entry's name before TagCraft 0.1.1
rm -f "$apps/tagcraft.desktop"
# hide the menu entry of the app's old name (Tagwright) so the menu shows one app;
# its files stay until: sh packaging/install.sh --remove-old
if [ -f "$apps/tagwright.desktop" ] && ! grep -q '^Hidden=true' "$apps/tagwright.desktop"; then
  printf '[Desktop Entry]\nType=Application\nName=Tagwright\nHidden=true\n' > "$apps/tagwright.desktop"
fi
install -m 644 "$here/packaging/tagcraft.svg" "$icons/$icon.svg"
# PNG icons in every size, drawn by the program itself (same design as the window icon)
"$dest" --write-icons "$here/packaging/icons" >/dev/null
for n in $sizes; do
  mkdir -p "$hicolor/${n}x${n}/apps"
  install -m 644 "$here/packaging/icons/tagcraft-$n.png" "$hicolor/${n}x${n}/apps/$icon.png"
done
touch "$hicolor"
# the Getting Started manual (? > User Manual opens it)
mkdir -p "$docs/images"
install -m 644 "$here/docs/MANUAL.md" "$docs/MANUAL.md"
install -m 644 "$here"/docs/images/*.png "$docs/images/"
install -m 644 "$here/docs/FEATURES.md" "$here/docs/MCP.md" "$docs/"
# one-file web page with every screenshot inside, so it shows its pictures in any program,
# including sandboxed (Flatpak) apps that only get the one file they open
"$dest" --write-manual "$docs/MANUAL.html" "$docs/MANUAL.md" >/dev/null
cp "$docs/MANUAL.html" "$here/docs/MANUAL.html" 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$hicolor" 2>/dev/null || true
# KDE: refresh its list of applications so the menu and taskbar pick up the entry's new icon
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "Installed: $dest"
echo "Manual with screenshots: $docs/MANUAL.html (in the app: ? > User Manual)"
echo "For AI assistants (MCP): $dest --mcp   e.g.  claude mcp add tagcraft -- $dest --mcp   (see $docs/MCP.md)"
echo "Start it from your application menu (TagCraft), right-click a PDF or a Word file > Open With > TagCraft, or run: $dest file.pdf"
