#!/bin/sh
# Runs the ORIGINAL Windows program (axesPDF 2.5.3, trial mode) under Wine, to compare it with
# TagCraft. Everything lives in app/.original-run/, which is private to this project:
#   program/    the original's program files (taken from its installer)
#   prefix/     a Wine folder of its own, with Microsoft .NET Framework 4.8 (Wine's own .NET
#               stand-in can't run the original's interface toolkit)
#   driver.exe  a small helper (tools/original-driver.cs) that clicks the original's buttons
#               and saves pictures of its window, without touching the rest of the desktop
#   test-pdfs/  TagCraft's measurement PDFs (tagcraft --export-measure-pdfs), with index.md
#   shots/      pictures of the original's checker results
# Your ~/.wine and the system are not touched. Delete app/.original-run to remove it all.
#
#   sh tools/run-original.sh                   start the original
#   sh tools/run-original.sh file.pdf          start it with a PDF (absolute path)
#   sh tools/run-original.sh --setup           make the Wine folder, install .NET 4.8 (once:
#                                              ~200 MB from Microsoft, 15-30 minutes), build driver.exe
#   sh tools/run-original.sh --check file.pdf out.png
#                                              open the PDF, run the checker, open "1 Perceivable",
#                                              save a picture of the window, close
#   sh tools/run-original.sh --test-pdfs       (re)write the measurement PDFs
set -e
here="$(cd "$(dirname "$0")/.." && pwd)"
run="$here/.original-run"
if [ -n "$FLATPAK_ID" ] && command -v flatpak-spawn >/dev/null 2>&1; then
  exec flatpak-spawn --host --directory="$here" sh "$here/tools/run-original.sh" "$@"
fi
export WINEPREFIX="$run/prefix"
export WINEDEBUG="${WINEDEBUG:--all}"
case "$1" in
  --setup)
    [ -f "$run/program/axesPDF.exe" ] || { echo "Put the original's program files in $run/program first."; exit 1; }
    wineboot -i
    [ -f "$WINEPREFIX/drive_c/windows/dotnet48.installed.workaround" ] || winetricks -q --unattended dotnet48
    wine 'C:\windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe' /nologo /out:"$(winepath -w "$run/driver.exe")" \
      /r:System.Drawing.dll /r:System.Windows.Forms.dll "$(winepath -w "$here/tools/original-driver.cs")"
    echo "Wine folder ready: $WINEPREFIX"
    ;;
  --check)
    exec sh "$here/tools/original-session.sh" "$2" "$3" "click:Refresh,wait:30,at:1081x337,wait:3" 3
    ;;
  --test-pdfs)
    bin="$here/target/release/tagcraft"
    [ -x "$bin" ] || bin="$here/target/debug/tagcraft"
    "$bin" --export-measure-pdfs "$run/test-pdfs"
    ;;
  *)
    [ -f "$run/program/axesPDF.exe" ] || { echo "The original's program files aren't in $run/program."; exit 1; }
    cd "$run/program"
    if [ -n "$1" ]; then
      exec wine axesPDF.exe "$(winepath -w "$1")"
    fi
    exec wine axesPDF.exe
    ;;
esac
