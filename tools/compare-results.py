#!/usr/bin/env python3
"""Compares the original's checker results (.original-run/results/<file>.txt, written by
tools/compare-original.sh) with TagCraft's (tagcraft --check-tree) for every measurement PDF,
row by row: a check's count and the findings listed under it. The AI-assisted group, which only
the original has, is left out.

    python3 tools/compare-results.py [name part]       prints the differences
    python3 tools/compare-results.py --json out.json   also writes them as JSON
"""
import collections, glob, json, os, subprocess, sys

here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
run = os.path.join(here, ".original-run")
# the most recently built TagCraft
binary = max((p for p in [os.path.join(here, "target/release/tagcraft"), os.path.join(here, "target/debug/tagcraft")] if os.path.exists(p)), key=os.path.getmtime)


def parse(text):
    """Rows of a checker tree: {path: (count, sorted findings)}."""
    rows, stack, ai = {}, [], False
    for line in text.replace("\r", "").split("\n"):
        if not line.strip() or line.startswith("(not in the original"):
            continue
        depth = (len(line) - len(line.lstrip(" "))) // 2
        body = line.strip()
        if " | " in body and body.rsplit(" | ", 1)[1].isdigit():
            cap, count = body.rsplit(" | ", 1)
            stack = stack[:depth] + [cap]
            ai = stack[0] == "AI-assisted check"
            if not ai:
                rows["/".join(stack)] = [int(count), []]
        elif not ai and stack:
            key = "/".join(stack[:depth])
            if key in rows:
                rows[key][1].append(body)
    return {k: (c, sorted(m)) for k, (c, m) in rows.items()}


def original(name):
    path = os.path.join(run, "results", name + ".txt")
    if not os.path.exists(path):
        return None
    text = open(path, encoding="utf-8", errors="replace").read().replace("\r", "")
    if "== Checker" not in text:
        return None
    part = text.split("== Checker", 1)[1].split("\n== ", 1)[0]
    return parse(part)


def tagcraft(pdf):
    out = subprocess.run([binary, "--check-tree", pdf], capture_output=True, text=True).stdout
    unmapped = [l for l in out.split("\n") if l.startswith("(not in the original")]
    return parse(out), unmapped


def main():
    want = [a for a in sys.argv[1:] if not a.startswith("--") and not a.endswith(".json")]
    report = {}
    same = differ = missing = 0
    for pdf in sorted(glob.glob(os.path.join(run, "test-pdfs", "*.pdf"))):
        name = os.path.basename(pdf)[:-4]
        if want and not any(w in name for w in want):
            continue
        o = original(name)
        if o is None:
            missing += 1
            continue
        t, unmapped = tagcraft(pdf)
        diffs = []
        for k in sorted(set(o) | set(t)):
            a, b = o.get(k), t.get(k)
            if a is None or b is None:
                diffs.append({"row": k, "original": a, "tagcraft": b})
            elif a != b and (a[0] != b[0] or collections.Counter(a[1]) != collections.Counter(b[1])):
                # only leaf rows with findings matter; group sums follow from them
                diffs.append({"row": k, "original": a, "tagcraft": b})
        leafdiffs = [d for d in diffs if (d["original"] or d["tagcraft"]) and ((d["original"] or (0, []))[1] or (d["tagcraft"] or (0, []))[1] or True)]
        report[name] = {"differences": diffs, "unmapped": unmapped}
        if diffs or unmapped:
            differ += 1
            print("==", name)
            for d in diffs:
                if d["row"].count("/") == 0:
                    continue
                print("  ", d["row"], "| original:", d["original"], "| tagcraft:", d["tagcraft"])
            for u in unmapped:
                print("   ", u)
        else:
            same += 1
    print(f"\n{same} files identical, {differ} differ, {missing} without the original's result yet")
    for a in sys.argv[1:]:
        if a.endswith(".json"):
            json.dump({"identical": same, "different": differ, "missing": missing, "files": report}, open(a, "w"), indent=1)


main()
