#!/usr/bin/env python3
"""Tests for tools/touch/fit.py: the tap test's taps into the touch model's numbers. No device."""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
TOOL = os.path.join(os.path.dirname(HERE), "fit.py")
sys.path.insert(0, os.path.dirname(HERE))
import fit  # noqa: E402

COLUMNS = ("t", "part", "trial", "layout", "w", "h", "gap", "dir", "aim_x", "aim_y", "down_x", "down_y",
           "up_x", "up_y", "moved", "to_ms", "held_ms", "press", "lift", "region", "extra", "shown", "picked")


def line(part, trial, layout, w, h, gap, aim, down, moved, press, region, extra=""):
    return (f"touch-tap: part={part} trial={trial} layout={layout} w={w} h={h} gap={gap} dir=- "
            f"aim={aim[0]},{aim[1]} down={down[0]},{down[1]} up={down[0]},{down[1]} moved={moved} to_ms=500 "
            f"held_ms=90 press={press} lift={press} region={region} extra=0{extra}")


def sample_lines():
    out = []
    # Where taps land: in the middle 3 px right and alternately 2 px above and below; top left 4 px low.
    for i in range(10):
        out.append(line("land", i + 1, "cross", 44, 44, 0, (640, 400), (643, 402 if i % 2 else 398), 1.0,
                        "target", "m"))
        out.append(line("land", i + 11, "cross", 44, 44, 0, (48, 48), (48, 52), 1.0, "target", "tl"))
    # Sizes: 44 px hit 7 of 8, 64 px 8 of 8; one tap that wandered 15 px.
    for i in range(8):
        out.append(line("sizes", i + 1, "isolated", 44, 44, 0, (300, 300), (300, 300),
                        15.0 if i == 0 else 2.0, "miss" if i == 7 else "target", "l"))
        out.append(line("sizes", i + 9, "isolated", 64, 64, 0, (300, 300), (300, 300), 2.0, "target", "l"))
    # Neighbours: at no gap the neighbour once in 8.
    for i in range(8):
        out.append(line("neighbours", i + 1, "dense", 64, 64, 0, (500, 500), (500, 500), 1.0,
                        "neighbour" if i == 0 else "target", "m"))
    out.append(line("neighbours", 9, "competing", 44, 36, 6, (500, 500), (500, 500), 1.0, "target", "m"))
    out.append(line("glance", 1, "glance", 196, 64, 24, (640, 400), (640, 400), 0.0, "target", "m",
                    " shown=Cued picked=Cued"))
    return out


class FitTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="mpfree-fit-")

    def write(self, name, text):
        path = os.path.join(self.tmp, name)
        with open(path, "w") as fh:
            fh.write(text)
        return path

    def test_a_report_and_its_table_read_the_same(self):
        lines = sample_lines()
        report = self.write("report.txt", "".join(f"      | [  {50 + k:.3f}] {l}\n" for k, l in enumerate(lines)))
        rows = []
        for k, l in enumerate(lines):
            row = {"t": f"{50 + k:.3f}"}
            for pair in l[len("touch-tap: "):].split():
                key, _, value = pair.partition("=")
                if key in ("aim", "down", "up"):
                    row[f"{key}_x"], row[f"{key}_y"] = value.split(",")
                else:
                    row[key] = value
            rows.append("\t".join(row.get(c, "") for c in COLUMNS))
        table = self.write("tap-test.tsv", "\t".join(COLUMNS) + "\n" + "\n".join(rows) + "\n")
        a, b = fit.fit(fit.read_taps([report])), fit.fit(fit.read_taps([table]))
        self.assertEqual(a, b)
        self.assertEqual(a["taps"], len(lines))

    def test_the_numbers(self):
        f = fit.fit(fit.read_taps([self.write("log.txt", "\n".join(sample_lines()) + "\n")]))
        land = f["land"]
        self.assertEqual(land["taps"], 20)
        self.assertEqual(land["regions"]["m"], {"taps": 10, "dx_px": 3.0, "dy_px": 0.0, "sd_x_px": 0.0,
                                                "sd_y_px": 2.0})
        self.assertEqual(land["regions"]["tl"]["dy_px"], 4.0)
        # About each region's own offset: only the middle's 2 px up and down, over x and y.
        self.assertAlmostEqual(land["sigma_px"], round(((10 * 4) / (2 * 20)) ** 0.5, 2))
        self.assertEqual([(s["size"], s["hit"], s["taps"]) for s in f["sizes"]],
                         [("44x44", 7, 8), ("64x64", 8, 8)])
        lo, hi = f["sizes"][1]["range"]
        self.assertEqual(hi, 1.0)
        self.assertLess(lo, 0.7)
        self.assertEqual(f["neighbours"][0], {"layout": "0 px gap", "target": 7, "neighbour": 1, "taps": 8,
                                              "range": f["neighbours"][0]["range"]})
        self.assertEqual(f["neighbours"][1]["layout"], "MUTE beside SOLO, 44 x 36, 6 px apart")
        self.assertEqual(f["moved"]["max_px"], 15.0)
        # One 15 px wander in 46 taps is past the 99th: 12 px is too tight, 20 px is not.
        self.assertEqual(f["moved"]["drag_threshold_px"], 20)
        self.assertEqual(f["glance"], {"right": 1, "taps": 1})

    def test_the_command_prints_and_writes_json(self):
        log = self.write("log.txt", "\n".join(sample_lines()) + "\n")
        out = os.path.join(self.tmp, "model.json")
        res = subprocess.run([sys.executable, "-I", TOOL, log, "--json", out], text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60)
        self.assertEqual(res.returncode, 0, res.stdout)
        for text in ("46 taps read.", "Where taps land (20 taps)", "  middle", "Finger spread",
                     "Sizes: hit, with the 95 % range", "Neighbours:", "Glance: read right 1 of 1."):
            self.assertIn(text, res.stdout)
        with open(out) as fh:
            self.assertEqual(json.load(fh)["taps"], 46)
        res = subprocess.run([sys.executable, "-I", TOOL, self.write("empty.txt", "nothing\n")], text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60)
        self.assertEqual(res.returncode, 1)
        self.assertIn("No tap test taps", res.stdout)

    def test_wilson_ranges(self):
        lo, hi = fit.wilson(20, 20)
        self.assertEqual(hi, 1.0)
        self.assertAlmostEqual(lo, 0.839, places=3)
        self.assertEqual(fit.wilson(0, 0), (0.0, 1.0))


if __name__ == "__main__":
    unittest.main()
