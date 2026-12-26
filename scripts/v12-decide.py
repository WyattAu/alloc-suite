#!/usr/bin/env python3
"""v12-decide.py <st.iai> <mi.iai> — the pre-registered kill-criterion call.

Implements docs/ANALYSIS-SPEC.md mechanically: join by workload name,
geomean of per-workload ratios, bootstrap 95% CI over workloads, and the
decision rule:
  R <= 1.30 and CI-upper <= 1.45  -> CONTINUE optimization
  R >  1.30 and CI-lower >  1.15  -> PIVOT (ADR-0016 fires)
  otherwise                       -> STRADDLE (one more window; pivot by default)
Exit code: 0 continue / 10 pivot / 11 straddle.
"""
import math
import random
import sys


def load(path: str) -> dict[str, float]:
    out = {}
    for ln in open(path):
        p = ln.split()
        if len(p) >= 3 and p[0] != "suite_peak_rss_kb":
            try:
                out[p[0]] = float(p[2])
            except ValueError:
                pass
    return out


def main() -> int:
    if len(sys.argv) != 3:
        print("usage: v12-decide.py <st.iai> <mi.iai>", file=sys.stderr)
        return 2
    st, mi = load(sys.argv[1]), load(sys.argv[2])
    common = sorted(set(st) & set(mi))
    if not common:
        print("no common workloads", file=sys.stderr)
        return 2
    ratios = [st[w] / mi[w] for w in common]
    logs = [math.log(r) for r in ratios]
    geo = math.exp(sum(logs) / len(logs))
    rng = random.Random(1)
    boots = sorted(
        math.exp(sum(rng.choice(logs) for _ in logs) / len(logs))
        for _ in range(10_000)
    )
    lo, hi = boots[250], boots[9750]
    print(f"workloads ({len(common)}): " + ", ".join(
        f"{w}={st[w]/mi[w]:.2f}x" for w in common))
    print(f"geomean R={geo:.2f}x  bootstrap95% CI=[{lo:.2f}x, {hi:.2f}x]")
    if geo <= 1.30 and hi <= 1.45:
        print("DECISION: CONTINUE — kill criterion passes (ADR-0013 stands)")
        return 0
    if geo > 1.30 and lo > 1.15:
        print("DECISION: PIVOT — kill criterion fires (ADR-0016)")
        return 10
    print("DECISION: STRADDLE — one more window; pivot by default if it persists")
    return 11


if __name__ == "__main__":
    sys.exit(main())
