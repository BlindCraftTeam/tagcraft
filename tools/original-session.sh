#!/bin/sh
# Opens one PDF in the original under Wine, clicks away the trial notice (and Wine's offer to
# download its web-page component), optionally presses keys, saves a picture of the main window
# and closes it again.
#   sh tools/original-session.sh <file.pdf> <out.png> [keys | click:<button>] [seconds to wait]
#   e.g. click:Refresh runs the checker; at:<x>x<y> clicks that point of the window;
#   wait:<seconds> waits, then until the original is idle
# Needs tools/run-original.sh --setup done and .original-run/driver.exe built from
# tools/original-driver.cs. Host only (run it outside the Craft Anything sandbox).
here="$(cd "$(dirname "$0")/.." && pwd)"
run="$here/.original-run"
export WINEPREFIX="$run/prefix" WINEDEBUG=-all
pdf="$1"; out="$2"; keys="$3"; after="${4:-8}"
d() { wine "$run/driver.exe" "$@"; }
cd "$run/program" || exit 1
wine axesPDF.exe "$(winepath -w "$pdf")" >"$run/session.log" 2>&1 &
# click a dialog's button until the dialog is gone (a click can come before it's ready)
dismiss() {
  d wait "$1" "$3" >/dev/null || return 0
  n=0
  while [ $n -lt 15 ] && d list | grep -q "$1"; do d click "$1" "$2" >/dev/null; sleep 2; n=$((n + 1)); done
}
dismiss "Trial Version" "OK" 90
# Wine offers to download Wine Gecko for the original's web view: decline
dismiss "Wine Gecko" "Cancel" 25
# let the original finish "Processing ..." (opening and checking the file)
i=0
while [ $i -lt 60 ] && d list | grep -q "Processing"; do sleep 2; i=$((i + 2)); done
sleep 6
# third argument: actions separated by commas: "click:<button or check box text>" presses it by
# name, anything else is typed; e.g. "click:AI,click:Refresh" unticks AI and runs the checker
busy() { d list | grep -q "Processing" || d children " - axesPDF" | grep -q -i "progress"; }
IFS_OLD="$IFS"; IFS=','
for act in $keys; do
  IFS="$IFS_OLD"
  case "$act" in
    click:*) d click " - axesPDF" "${act#click:}" ;;
    at:*) xy="${act#at:}"; d clickat " - axesPDF" "${xy%%x*}" "${xy#*x}" ;;
    # acc:<x>x<y> opens every row of the control there and writes its rows as text to <out>.txt
    acc:*) xy="${act#acc:}"; d accat " - axesPDF" "${xy%%x*}" "${xy#*x}" expand >"${out%.png}.txt" 2>&1 ;;
    wait:*) sleep "${act#wait:}"; i=0; while [ $i -lt 180 ] && busy; do sleep 3; i=$((i + 3)); done ;;
    *) d keys " - axesPDF" "$act" ;;
  esac
  sleep 2
  IFS=','
done
IFS="$IFS_OLD"
if [ -n "$keys" ]; then
  sleep "$after"
  i=0
  while [ $i -lt 180 ] && busy; do sleep 3; i=$((i + 3)); done
fi
d list
d shot " - axesPDF" "$(winepath -w "$out")"
wineserver -k
