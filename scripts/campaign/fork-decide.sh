#!/usr/bin/env python3
"""fork-decide.sh backend: paired analysis of the fork window.

Per workload, ratio = min(st rounds) / min(mi rounds); geomean over
workloads; bootstrap 95% CI over the 3 paired samples. Decision per
docs/ANALYSIS-SPEC.md.
"""
import glob
import math
import random
import sys


def load(path):
    out = {}
    for ln in open(path):
        p = ln.split()
        if len(p) >= 3 and p[0] != "suite_peak_rss_kb":
            try:
                out[p[0]] = float(p[2])
            except ValueError:
                pass
    return out


def main():
    d = sys.argv[1] if len(sys.argv) > 1 else "results/v12/fork"
    sts = sorted(glob.glob(f"{d}/st-r*.iai"))
    mis = sorted(glob.glob(f"{d}/mi-r*.iai"))
    if len(sts) != 3 or len(mis) != 3:
        print(f"need 3 st + 3 mi round files, got {len(sts)}/{len(mis)}", file=sys.stderr)
        return 2
    st = [load(p) for p in sts]
    mi = [load(p) for p in mis]
    workloads = sorted(set.intersection(*(set(s) for s in st + mi)))
    if not workloads:
        print("no common workloads", file=sys.stderr)
        return 2
    # per-round paired ratios, then per-workload min ratio
    ratios = []
    for w in workloads:
        per_round = [s[w] / m[w] for s, m in zip(st, mi)]
        ratios.append(min(per_round))
    logs = [math.log(r) for r in ratios]
    geo = math.exp(sum(logs) / len(logs))
    rng = random.Random(1)
    boots = sorted(
        math.exp(sum(rng.choice(logs) for _ in logs) / len(logs))
        for _ in range(10_000)
    )
    lo, hi = boots[250], boots[9750]
    print("| workload | alloc-st | mimalloc | ratio |")
    print("|---|---|---|---|")
    for w in workloads:
        print(f"| {w} | {st[0][w]:.0f} | {mi[0].get(w, 0):.0f} | {st[0][w]/mi[0][w]:.2f}x |")
    print(f"\ngeomean R = {geo:.2f}x  bootstrap 95% CI = [{lo:.2f}x, {hi:.2f}x]")
    if geo <= 1.30 and hi <= 1.45:
        print("DECISION: CONTINUE — kill criterion passes")
        return 0
    if geo > 1.30 and lo > 1.15:
        print("DECISION: PIVOT — ADR-0016 fires")
        return 10
    print("DECISION: STRADDLE")
    return 11


if __name__ == "__main__":
    sys.exit(main())
