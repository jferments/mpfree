#!/usr/bin/env python3
"""WORKSTATION ONLY: the tap test's taps into the touch model's numbers (the touch plan's A5).

  python3 tools/touch/fit.py FILE [FILE...] [--json OUT.json]

FILE is the tap-test.tsv the device round's app step writes beside its report
(host_app_mpc.py), or any text holding the app's `touch-tap:` lines: the report
itself, a results zip's log, or `journalctl` output. Several files are read as
one run.

It prints, in plain words:

  - where taps land in each of the screen's nine regions (from the "Where taps
    land" part): the mean offset from the aim and the spread about it, in px
    and mm (8.49 px to the mm). The spread is the touch model's finger sigma,
    which the touch audit's odds have guessed at 1.4 to 2 mm until now;
  - how often each size was hit (the sizes and eyes-elsewhere parts), with a
    95 % range: twenty taps without a miss still allow about 15 % misses, so
    one person's run sets thresholds and compares layouts, not the size rule;
  - how often the neighbour was hit at each gap, and MUTE beside SOLO;
  - how far fingers moved before lifting, and the smallest of the drag
    thresholds asked about (12, 20 or 28 px) that 99 % of taps stay under;
  - the glance part's right answers.

--json writes the same numbers for the touch model to read. It reads only the
files it is given and writes only --json's file. It never contacts the MPC.
"""
import argparse
import json
import math
import re
import sys

PX_PER_MM = 8.49
REGIONS = ("tl", "t", "tr", "l", "m", "r", "bl", "b", "br")
REGION_NAMES = {"tl": "top left", "t": "top", "tr": "top right", "l": "left", "m": "middle", "r": "right",
                "bl": "bottom left", "b": "bottom", "br": "bottom right"}
DRAG_THRESHOLDS = (12, 20, 28)
TAP_LINE = re.compile(r"touch-tap: (.*)$")


def read_taps(paths):
    """Every tap in the files, as a dict of strings with the points split into _x and _y."""
    taps = []
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as fh:
            text = fh.read()
        lines = text.splitlines()
        if lines and lines[0].startswith("t\tpart\t"):
            head = lines[0].split("\t")
            for line in lines[1:]:
                if line.strip():
                    taps.append(dict(zip(head, line.split("\t"))))
            continue
        for line in lines:
            m = TAP_LINE.search(line)
            if not m:
                continue
            row = {}
            for pair in m.group(1).split():
                key, sep, value = pair.partition("=")
                if not sep:
                    continue
                if key in ("aim", "down", "up"):
                    x, _, y = value.partition(",")
                    row[f"{key}_x"], row[f"{key}_y"] = x, y
                else:
                    row[key] = value
            taps.append(row)
    return taps


def num(row, key):
    try:
        return float(row.get(key, ""))
    except ValueError:
        return None


def mean_sd(values):
    if not values:
        return 0.0, 0.0
    m = sum(values) / len(values)
    return m, math.sqrt(sum((v - m) ** 2 for v in values) / len(values))


def wilson(hits, n, z=1.96):
    """The 95 % range of a rate from `hits` of `n` (Wilson's interval)."""
    if n == 0:
        return 0.0, 1.0
    p = hits / n
    d = 1 + z * z / n
    mid = (p + z * z / (2 * n)) / d
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return max(0.0, mid - half), min(1.0, mid + half)


def percentile(sorted_values, q):
    if not sorted_values:
        return 0.0
    return sorted_values[min(len(sorted_values) - 1, round((len(sorted_values) - 1) * q))]


def offsets(taps):
    """(dx, dy) of each press from its aim."""
    out = []
    for t in taps:
        dx, dy = num(t, "down_x"), num(t, "down_y")
        ax, ay = num(t, "aim_x"), num(t, "aim_y")
        if None not in (dx, dy, ax, ay):
            out.append((dx - ax, dy - ay))
    return out


def fit(taps):
    """The numbers, as a dict (what --json writes)."""
    land = [t for t in taps if t.get("part") == "land"]
    regions = {}
    for reg in REGIONS:
        offs = offsets([t for t in land if t.get("region") == reg])
        if not offs:
            continue
        (mx, sx), (my, sy) = mean_sd([o[0] for o in offs]), mean_sd([o[1] for o in offs])
        regions[reg] = {"taps": len(offs), "dx_px": round(mx, 2), "dy_px": round(my, 2),
                        "sd_x_px": round(sx, 2), "sd_y_px": round(sy, 2)}
    offs = offsets(land)
    # The spread about each region's own mean: the finger's scatter, not the panel's offsets.
    resid = []
    for reg, r in regions.items():
        for o in offsets([t for t in land if t.get("region") == reg]):
            resid.append((o[0] - r["dx_px"], o[1] - r["dy_px"]))
    sigma = math.sqrt(sum(x * x + y * y for x, y in resid) / (2 * len(resid))) if resid else None
    sizes = {}
    for t in taps:
        if t.get("part") not in ("sizes", "eyes"):
            continue
        key = (t["part"], f"{t.get('w')}x{t.get('h')}")
        s = sizes.setdefault(key, [0, 0])
        s[1] += 1
        s[0] += t.get("press") == "target"
    gaps = {}
    for t in taps:
        if t.get("part") != "neighbours":
            continue
        if t.get("layout") == "competing":
            key = f"MUTE beside SOLO, {t.get('w')} x {t.get('h')}, {t.get('gap')} px apart"
        else:
            key = f"{t.get('gap')} px gap"
        g = gaps.setdefault(key, [0, 0, 0])
        g[2] += 1
        g[0] += t.get("press") == "target"
        g[1] += t.get("press") == "neighbour"
    moved = sorted(v for v in (num(t, "moved") for t in taps) if v is not None)
    p99 = percentile(moved, 0.99)
    drag = next((d for d in DRAG_THRESHOLDS if p99 < d), None)
    glance = [t for t in taps if t.get("part") == "glance"]
    return {
        "taps": len(taps),
        "px_per_mm": PX_PER_MM,
        "land": {"taps": len(land), "regions": regions,
                 "dx_px": round(mean_sd([o[0] for o in offs])[0], 2) if offs else None,
                 "dy_px": round(mean_sd([o[1] for o in offs])[0], 2) if offs else None,
                 "sigma_px": round(sigma, 2) if sigma is not None else None,
                 "sigma_mm": round(sigma / PX_PER_MM, 2) if sigma is not None else None},
        "sizes": [{"part": p, "size": k, "hit": h, "taps": n,
                   "range": [round(x, 3) for x in wilson(h, n)]}
                  for (p, k), (h, n) in sorted(sizes.items(), key=lambda kv: (kv[0][0], area(kv[0][1])))],
        "neighbours": [{"layout": k, "target": a, "neighbour": b, "taps": n,
                        "range": [round(x, 3) for x in wilson(b, n)]} for k, (a, b, n) in gaps.items()],
        "moved": {"taps": len(moved), "p50_px": percentile(moved, 0.5), "p95_px": percentile(moved, 0.95),
                  "p99_px": p99, "max_px": moved[-1] if moved else 0.0, "drag_threshold_px": drag},
        "glance": {"right": sum(1 for t in glance if t.get("press") == "target"), "taps": len(glance)},
    }


def area(key):
    try:
        w, h = (int(v) for v in key.split("x"))
    except ValueError:
        return (0, 0)
    return (w * h, w)


def mm(px):
    return f"{px:.1f} px ({px / PX_PER_MM:.2f} mm)"


def report(f):
    out = [f"{f['taps']} taps read."]
    land = f["land"]
    if land["taps"]:
        out.append("")
        out.append(f"Where taps land ({land['taps']} taps): the press's offset from the aim and its spread")
        for reg in REGIONS:
            r = land["regions"].get(reg)
            if r:
                out.append(f"  {REGION_NAMES[reg]:<13} {r['taps']:>3} taps   offset {r['dx_px']:+.1f}, {r['dy_px']:+.1f} px"
                           f"   spread {r['sd_x_px']:.1f} x {r['sd_y_px']:.1f} px")
        if land["sigma_px"] is not None:
            out.append(f"  Finger spread (the touch model's sigma, about each region's offset): "
                       f"{mm(land['sigma_px'])}; the audit has guessed 1.4 to 2 mm.")
    if f["sizes"]:
        out.append("")
        out.append("Sizes: hit, with the 95 % range of the rate")
        for s in f["sizes"]:
            lo, hi = s["range"]
            out.append(f"  {s['part']:<6} {s['size']:>8}   {s['hit']:>2} of {s['taps']:<2}   {lo:.0%} to {hi:.0%}")
    if f["neighbours"]:
        out.append("")
        out.append("Neighbours: how often the one beside it was pressed")
        for n in f["neighbours"]:
            lo, hi = n["range"]
            out.append(f"  {n['layout']:<40} {n['neighbour']:>2} of {n['taps']:<2}   {lo:.0%} to {hi:.0%}")
    mv = f["moved"]
    if mv["taps"]:
        out.append("")
        out.append(f"Movement before the lift: half under {mv['p50_px']:.1f} px, 95 % under {mv['p95_px']:.1f} px, "
                   f"99 % under {mv['p99_px']:.1f} px, the most {mv['max_px']:.1f} px.")
        if mv["drag_threshold_px"]:
            out.append(f"  The smallest drag threshold asked about that 99 % of taps stay under: "
                       f"{mv['drag_threshold_px']} px.")
        else:
            out.append(f"  More than {DRAG_THRESHOLDS[-1]} px at the 99th: every threshold asked about is too tight.")
    g = f["glance"]
    if g["taps"]:
        out.append("")
        out.append(f"Glance: read right {g['right']} of {g['taps']}.")
    return "\n".join(out)


def main(argv):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("files", nargs="+")
    p.add_argument("--json", help="write the numbers here too")
    args = p.parse_args(argv)
    taps = read_taps(args.files)
    if not taps:
        print("No tap test taps (touch-tap: lines) in those files.")
        return 1
    f = fit(taps)
    print(report(f))
    if args.json:
        with open(args.json, "w") as fh:
            json.dump(f, fh, indent=2)
            fh.write("\n")
        print(f"\nwrote {args.json}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
