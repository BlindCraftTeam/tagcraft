#!/usr/bin/env python3
"""Compares the ORIGINAL's tool results with TagCraft's on the same test PDFs.
For every .original-run/results/<file>-original.pdf (the original's output, saved by
tools/compare-original.sh) it runs the same tool in TagCraft through its MCP server
(tagcraft --mcp), saves <file>-tagcraft.pdf, and compares `tagcraft --dump` of both outputs.
The original's trial-mode watermark (an artifact painting one extra form) is left out.

    python3 tools/compare-tools.py [name part]
"""
import difflib, glob, json, os, re, subprocess, sys

here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
run = os.path.join(here, ".original-run")
binary = max((p for p in [os.path.join(here, "target/release/tagcraft"), os.path.join(here, "target/debug/tagcraft")] if os.path.exists(p)), key=os.path.getmtime)

TOOLS = [  # (file name part, MCP tool, arguments)
    ("remove-all-containers", "run_tool", {"tool": "remove_all_containers"}),
    ("remove-artifacts", "run_tool", {"tool": "remove_artifacts"}),
    ("artifact-non-tagged", "run_tool", {"tool": "artifact_untagged_content"}),
    ("fix-placement", "run_tool", {"tool": "fix_placement"}),
    ("placement-enum", "run_tool", {"tool": "fix_placement"}),
    ("insert-spaces", "insert_spaces", {}),
    ("insert-spaces-cases", "insert_spaces", {}),
    ("fix-cid-to-gid", "run_tool", {"tool": "fix_cid_to_gid_mapping"}),
    ("toc-links", "link_table_of_contents", {}),
    ("reset-zooms", "run_tool", {"tool": "reset_zooms"}),
]


def mcp(calls):
    msgs = [{"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "compare", "version": "1"}}}]
    for i, (name, args) in enumerate(calls, 1):
        msgs.append({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": name, "arguments": args}})
    out = subprocess.run([binary, "--mcp"], input="\n".join(json.dumps(m) for m in msgs) + "\n", capture_output=True, text=True).stdout
    return [json.loads(l)["result"]["content"][0]["text"] for l in out.splitlines() if '"content"' in l]


def dump(pdf):
    text = subprocess.run([binary, "--dump", pdf], capture_output=True, text=True).stdout
    lines, skip = [], 0
    for l in text.splitlines():
        # the watermark: BMC Artifact / Do Fo<n> (and its form's content) / EMC
        if re.match(r"\s*BMC Artifact$", l) and skip == 0:
            pending = [l]
            skip = 1
            lines.append(("pending", l))
            continue
        lines.append(("line", l))
    # second pass: drop "BMC Artifact, Do Fo.., ..., EMC" groups that paint only the watermark form
    out, i = [], 0
    items = [l for _, l in lines]
    while i < len(items):
        if re.match(r"\s*BMC Artifact$", items[i]) and i + 1 < len(items) and re.match(r"\s*Do Fo\d+$", items[i + 1]):
            j = i + 2
            while j < len(items) and not re.match(r"^\s{2}EMC$", items[j]) and items[j].startswith("    "):
                j += 1
            i = j + 1 if j < len(items) else j
            continue
        if re.match(r"\s*Type1 .*", items[i]) and "AXES" in items[i]:
            i += 1
            continue
        out.append(items[i])
        i += 1
    return out


def main():
    want = sys.argv[1:]
    for orig in sorted(glob.glob(os.path.join(run, "results", "*-original.pdf"))):
        name = os.path.basename(orig)[: -len("-original.pdf")]
        if want and not any(w in name for w in want):
            continue
        tool = next((t for t in TOOLS if t[0] in name), None)
        if not tool:
            continue
        src = os.path.join(run, "test-pdfs", name + ".pdf")
        mine = os.path.join(run, "results", name + "-tagcraft.pdf")
        msgs = mcp([("open_pdf", {"path": src}), (tool[1], tool[2]), ("save_pdf", {"path": mine})])
        a, b = dump(orig), dump(mine)
        if "insert-spaces" in name:
            # Insert Spaces: what each tag's text becomes (how the original rewrites the operators
            # to keep positions differs and doesn't matter)
            a = a[a.index("== strings by mcid"): a.index("== fonts used")] if "== strings by mcid" in a else a
            b = b[b.index("== strings by mcid"): b.index("== fonts used")] if "== strings by mcid" in b else b
        elif "fix-cid" in name:
            # the trial watermark is drawn in Helvetica: not part of the test file
            a = [l for l in a if not (l.strip().startswith("Type1 Helvetica") and l not in b)]
        else:
            # fonts only matter for the font tool (the watermark brings its own font)
            a = a[: a.index("== fonts used")] if "== fonts used" in a else a
            b = b[: b.index("== fonts used")] if "== fonts used" in b else b
        diff = [l for l in difflib.unified_diff(a, b, "original", "tagcraft", lineterm="", n=1)]
        print(("SAME  " if not diff else "DIFF  ") + name + "   (TagCraft: " + (msgs[1] if len(msgs) > 1 else "?") + ")")
        for l in diff[2:]:
            print("      " + l)


main()
