#!/bin/sh
# Builds TagCraft's Flatpak locally and makes the single-file bundle dist/tagcraft-<version>-linux-x86_64.flatpak.
# Needs (once, as your user, no sudo):
#   flatpak install --user flathub org.flatpak.Builder org.freedesktop.Sdk//26.08 \
#       org.freedesktop.Sdk.Extension.rust-stable//26.08
# Users install the bundle with: flatpak install --user tagcraft-<version>-linux-x86_64.flatpak
# (the runtime comes from Flathub, which the bundle points to).
set -e
here="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$here"
id=io.github.BlindCraftTeam.TagCraft
ver="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
mkdir -p build-flatpak dist
# The Builder app sets XDG_DATA_HOME to its own folder and passes it on to the `flatpak`
# commands it runs on the host, which then can't see the user's installed SDK. Give it the
# real one (flatpak run --env can't: flatpak sets XDG_DATA_HOME after it).
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
# --no-documents-portal: the Builder reads the project folder directly and doesn't need the
# document portal, so a portal that isn't running can't stop the build.
flatpak run --no-documents-portal --command=sh org.flatpak.Builder -c 'XDG_DATA_HOME="$0" exec flatpak-builder "$@"' "$data_home" \
  --user --force-clean --ccache \
  --state-dir=build-flatpak/state --repo=build-flatpak/repo \
  build-flatpak/build "packaging/flatpak/$id.yml"
flatpak build-bundle build-flatpak/repo "dist/tagcraft-$ver-linux-x86_64.flatpak" "$id" \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
echo "Made dist/tagcraft-$ver-linux-x86_64.flatpak"
