#!/bin/sh
# Runs every measurement PDF through the ORIGINAL program under Wine and keeps its results as
# text, for comparison with TagCraft (tools/compare-results.py):
#   .original-run/results/<file>.txt          the original's checker tree (and tag tree)
#   .original-run/results/<file>-original.pdf the file after the original's tool, for tool tests
#   sh tools/compare-original.sh [name part]   only files whose name holds that text
# Needs tools/run-original.sh --setup and .original-run/program/host.exe (tools/original-host.cs).
here="$(cd "$(dirname "$0")/.." && pwd)"
run="$here/.original-run"
if [ -n "$FLATPAK_ID" ] && command -v flatpak-spawn >/dev/null 2>&1; then
  exec flatpak-spawn --host --directory="$here" sh "$here/tools/compare-original.sh" "$@"
fi
export WINEPREFIX="$run/prefix" WINEDEBUG=-all
mkdir -p "$run/results"
cd "$run/program" || exit 1
for pdf in "$run"/test-pdfs/*.pdf; do
  name="$(basename "$pdf" .pdf)"
  [ -n "$1" ] && case "$name" in *"$1"*) ;; *) continue ;; esac
  out="$run/results/$name.txt"
  saved="$run/results/$name-original.pdf"
  tool=""
  case "$name" in
    *remove-all-containers*) tool="Remove All Containers" ;;
    *remove-artifacts*) tool="Remove Artifacts" ;;
    *artifact-non-tagged*) tool="Artifact non-tagged content" ;;
    *fix-placement*|*placement-enum*) tool="Fix Placement" ;;
    *insert-spaces*) tool="Insert Spaces" ;;
    *fix-cid-to-gid*) tool="Fix CID to GID Mapping" ;;
    *toc-links*) tool="Add Links to Table of Content" ;;
    *reset-zooms*) tool="Reset Zooms" ;;
  esac
  if [ -n "$tool" ]; then
    timeout 900 wine host.exe "$(winepath -w "$out")" "$(winepath -w "$pdf")" check tree "tool:$tool" tree "saveas:$(winepath -w "$saved")" >/dev/null 2>&1
  else
    timeout 600 wine host.exe "$(winepath -w "$out")" "$(winepath -w "$pdf")" check tree >/dev/null 2>&1
  fi
  wineserver -k 2>/dev/null
  echo "$name: $(tail -n 1 "$out" 2>/dev/null)"
done
