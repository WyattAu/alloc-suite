#!/usr/bin/env python3
"""Append ADR-register rows from commit trailers (ROADMAP §12 upkeep).

Convention: a commit body may carry trailers like

    ADR-Fixes: 0013
    ADR-Note: heads[sid] is the single heap-side head

`adr-register.py` reads the range since the last register update marker
and prints (or --apply appends) the §12 rows. Run from a pre-push hook.
"""
import subprocess
import sys

MARKER = "docs/ROADMAP-5Y.md"


def trailers(since: str) -> list[tuple[str, str, str]]:
    out = subprocess.run(
        ["git", "log", f"{since}..HEAD", "--format=%h%x00%B%x00", "--"],
        capture_output=True, text=True, check=True,
    ).stdout
    parts = out.split("\x00")
    rows = []
    for i in range(0, len(parts) - 1, 2):
        sha = parts[i].strip()
        body = parts[i + 1]
        for line in body.splitlines():
            if line.startswith("ADR-Fixes:"):
                adr = line.split(":", 1)[1].strip()
                note = ""
                for l2 in body.splitlines():
                    if l2.startswith("ADR-Note:"):
                        note = l2.split(":", 1)[1].strip()
                rows.append((adr, note or "see commit " + sha, sha))
    return rows


def main() -> int:
    since = sys.argv[1] if len(sys.argv) > 1 else "HEAD~20"
    apply = "--apply" in sys.argv
    rows = trailers(since)
    if not rows:
        print("adr-register: no ADR-Fixes trailers in range")
        return 0
    for adr, note, sha in rows:
        print(f"| ADR-{adr} | (trailer) | {note} [{sha}] |")
    if apply:
        with open(MARKER) as f:
            text = f.read()
        anchor = "### Next actions"
        i = text.find(anchor)
        if i == -1:
            print("adr-register: anchor '### Next actions' missing", file=sys.stderr)
            return 1
        add = "".join(
            f"| ADR-{a} | (trailer) | {n} [{s}] |\n" for a, n, s in rows
        )
        text = text[:i] + add + "\n" + text[i:]
        with open(MARKER, "w") as f:
            f.write(text)
        print(f"adr-register: appended {len(rows)} row(s) to {MARKER}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
