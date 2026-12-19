#!/bin/sh
# Starts an installed TagCraft as an MCP server (no screen needed), opens a scanned page
# (.github/test-files/scanned.pdf), checks TagCraft names it as scanned, reads it with the
# built-in OCR and checks the words came out. This shows the program runs and that Tesseract
# and its English are inside it.
# Usage: mcp-check.sh <command to start TagCraft>   (the PDF can be set with TAGCRAFT_TEST_PDF)
set -e
here="$(cd "$(dirname "$0")" && pwd)"
pdf="${TAGCRAFT_TEST_PDF:-$here/../test-files/scanned.pdf}"
pdf="$(cd "$(dirname "$pdf")" && pwd)/$(basename "$pdf")"
out="$(mktemp)"
call() { printf '{"jsonrpc":"2.0","id":%s,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2" "$3"; }
{
  printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"platform-tests","version":"1"}}}'
  printf '%s\n' '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  call 3 open_pdf "{\"path\":\"$pdf\"}"
  call 4 document_info '{}'
  call 5 ocr '{}'
  call 6 reading_order '{}'
} | "$@" --mcp > "$out"
cat "$out"
fail() { echo "$(date +%H:%M:%S) NOT AS IT SHOULD BE: $1"; rm -f "$out"; exit 1; }
grep -q '"protocolVersion"' "$out" || fail "TagCraft didn't answer"
grep -q '"open_pdf"' "$out" || fail "TagCraft didn't list its tools"
grep -qF 'scanned_pages\":[1]' "$out" || fail "page 1 wasn't named as scanned"
grep -q 'paragraphs were added' "$out" || fail "OCR didn't add the text"
grep -qi 'garden' "$out" || fail "OCR didn't read the words"
echo "$(date +%H:%M:%S) ok: the installed TagCraft started, named the scanned page and read it with OCR"
rm -f "$out"
