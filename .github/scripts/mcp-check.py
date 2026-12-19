"""Starts an installed TagCraft as an MCP server with its input and output piped straight to it,
as MCP clients start it, opens a scanned page (.github/test-files/scanned.pdf), checks TagCraft
names it as scanned, reads it with the built-in OCR and checks the words came out. Same checks
as mcp-check.sh, for Windows and macOS.
Usage: python mcp-check.py <program> [more arguments before --mcp]"""
import json
import os
import subprocess
import sys
import time

here = os.path.dirname(os.path.abspath(__file__))
pdf = os.path.abspath(os.environ.get("TAGCRAFT_TEST_PDF") or os.path.join(here, "..", "test-files", "scanned.pdf"))


def call(i, name, args):
    return json.dumps({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": name, "arguments": args}})


ask = "\n".join([
    json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "platform-tests", "version": "1"}}}),
    json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    call(3, "open_pdf", {"path": pdf}),
    call(4, "document_info", {}),
    call(5, "ocr", {}),
    call(6, "reading_order", {}),
]) + "\n"
done = subprocess.run(sys.argv[1:] + ["--mcp"], input=ask, capture_output=True, text=True, timeout=300)
print(done.stdout)
print(done.stderr, file=sys.stderr)
out = done.stdout


def fail(why):
    print(time.strftime("%H:%M:%S"), "NOT AS IT SHOULD BE:", why)
    sys.exit(1)


if '"protocolVersion"' not in out:
    fail("TagCraft didn't answer")
if '"open_pdf"' not in out:
    fail("TagCraft didn't list its tools")
if 'scanned_pages\\":[1]' not in out:
    fail("page 1 wasn't named as scanned")
if "paragraphs were added" not in out:
    fail("OCR didn't add the text")
if "garden" not in out.lower():
    fail("OCR didn't read the words")
print(time.strftime("%H:%M:%S"), "ok: the installed TagCraft started, named the scanned page and read it with OCR")
