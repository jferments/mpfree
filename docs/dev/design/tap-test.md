# The tap test

The tap test measures one person's taps on the MPC One's own panel, so the touch rules in the [layout spec](layout-spec.md) (section 1a: the classes' sizes, the dead gaps, the drag threshold) and the touch audit's model can use a measured finger instead of a guess. It is the touch usability plan's A5, approved as drawn by the owner on 29 Nov 2026 (the design is the touch design set's tab 8, approved 25 Nov). It is a full-screen page in the pad player, beside the [Touch lab](../milestones/m15-touch-lab.md), and part of the device round as the `tap-test` check ([device checks](../hardware/device-checks.md)).

It sets thresholds and compares layouts; it doesn't replace the research figures behind the size rule. Twenty taps without a miss still allow a miss rate of about 15 %, so one person's run can't prove a size is safe. Testing with more musicians is the plan's A12.

## What it asks

Prefs › System › Buttons and touch › **Tap test** opens it, on the card's last row under the Touch lab. The page lists five parts, each with its Start (Redo once it has been run) and its state: the number of taps, Done with its hits, or Stopped at N of M. A part's first screen says what to do. Its Start begins the taps. Its targets come one at a time over the whole screen, and every tap counts where it lands, hit or miss. The part ends with its result in plain words, then Redo, Next part and All parts.

| Part | Name in the log | Taps | What it shows |
| --- | --- | --- | --- |
| Where taps land | `land` | 90: a cross at 9 places (48 px in from the corners and edges, and the middle), 10 times each, shuffled | each region's mean offset from the aim and the spread about it |
| Sizes | `sizes` | 72: the classes' squares (44, 48, 64, 76 and 85 px) 8 times each, and today's shapes (18 × 17, 44 × 36, 48 × 44, 91 × 47, 92 × 64, 92 × 85, 104 × 104, 196 × 44) 4 times each, at random places | hits per size |
| Neighbours | `neighbours` | 40: two 64 px buttons, the lit one to tap, at gaps of 0, 8, 12 and 24 px (8 each, half side by side, half stacked); then MUTE beside SOLO, 4 as Play's loop row has them today (44 × 36, 6 px apart) and 4 at the spec's Normal size and confusable gap (64 px, 12 px apart) | how often the neighbour is pressed at each gap |
| Glance | `glance` | 6: Show puts a status (Recording, Overdub, Cued or Muted) up for half a second at the top bar's right, the middle or the bottom left, then four answers ask what it said | right answers |
| Eyes elsewhere (optional) | `eyes` | 40: the sizes' squares again while the other hand turns a Q-Link | hits per size when the eyes are elsewhere |

Nothing waits on the owner: no countdowns and no time limits. The one timer is the glance part's half second, which is the point of that part. MENU or any page button closes the page; a part under way is summed up as far as it got. Parts done stay listed until MPFree restarts.

While a target shows there are no buttons on screen. The page declares one control, the whole screen, so a tap anywhere is that trial's answer. The first finger down counts and its lift ends the trial. Another finger down at the same time is counted in `extra`, and the next target comes at once. The trials are laid out from a seed (the clock when the part starts, written in its start line), so a run can be laid out again.

## What it writes

The page queues journal lines, which the screen thread prints into the app's log. They are plain ASCII `key=value` pairs, and `mpfree_touch::touchlab::parse_line` reads them back:

- `touch-tap-open: parts=5 px_per_mm=8.49` when the page opens;
- `touch-tap-start: part=sizes trials=72 seed=… screen=1280x800` when a part begins;
- a `touch-tap:` line for every tap: the part, the trial, the layout (`cross`, `isolated`, `dense`, `gapped`, `competing`, `glance`), the target's `w` and `h`, the `gap` and its direction (`dir=h` or `v`), the `aim` (its middle), the press (`down`) and lift (`up`) points, how far the finger `moved` from its press before the lift, `to_ms` (from the target shown to the press) and `held_ms`, where the press and the lift landed (`target`, `neighbour`, `miss`; the lift `cancel` if the reader cancelled the finger), the screen `region` of the aim (`tl` … `br`), and `extra`; a glance answer adds `shown=` and `picked=`;
- a `touch-tap-part:` line when a part ends or stops: `done=N/M`, the presses on the target, on the neighbour and missed, the taps lifted off the target, movement (median, 95th percentile, most), the median hold and reaction, the mean offset and its spread, and `by=` counts per size, gap or region (`key:target:neighbour:taps`);
- `touch-tap-exit` when it closes.

It is read-only for the MPC: the lines go to the app's log in RAM, as the Touch lab's do. Nothing is written to the MPC's own storage.

## The device round and the workstation

The round's app step (`tools/mpc-one/host_app_mpc.py`) reads the app's log over SSH, as for every check. Its session summary lists the tap test's open, part and exit lines. When the session has taps, it writes `<report>-tap-test.tsv` beside its report: one row per `touch-tap:` line, with the log's time and the points split into `_x` and `_y` columns. `tools/mpc-one/results.py` copies a report's `.tsv` with it into the round's zip.

`tools/touch/fit.py` turns that file, the report or any log holding `touch-tap:` lines into the touch model's numbers. Add `--json` to also write them to a file:

- each region's offset and spread from the Where taps land part, and the finger spread (sigma) about each region's own offset, in px and mm (the touch audit's odds have guessed 1.4 to 2 mm);
- hits per size with a 95 % range (Wilson's interval);
- the neighbour pressed per gap, and MUTE beside SOLO;
- movement before the lift, and the smallest drag threshold asked about (12, 20 or 28 px) that 99 % of taps stay under;
- the glance part's right answers.

What the numbers decide afterwards: the touch model's spread (then the audit's odds can become a ratchet), whether the classes stay at 64 and 76 px, the confusable-pair gap (12 px or more), the default drag threshold, and whether Perform's 44 px pan row on the mixer can stay.

## Code

- `rust/mpfree-touch/src/taptest.rs`: the parts, their plans from a seed, the per-trial recorder, judging a tap, the summaries and their lines, with unit tests on recorded taps.
- `rust/mpfree-app/src/taptest_page.rs`: the page (a `TouchPage`, like the Touch lab and Calibrate touch), with tests that run parts end to end. `gui.rs` opens it on `ToUi::TapTest` (Prefs' `Item::TapTest` → `Effect::TapTest`) and draws its sample screens (`taptest`, `taptest-intro`, `taptest-land`, `taptest-sizes`, `taptest-mute-solo`, `taptest-glance`, `taptest-glance-ask`, `taptest-result`), with every part laid out from one seed and the clock stopped. The glance's half second is the page's one timer: while the status shows, the page is `TouchPage::waiting`, so the app ticks it every frame without drawing it again, and draws it once when the answers come (`no_page_redraws_while_idle`).
- `tools/mpc-one/host_app_mpc.py` (`tap_test_rows`, `write_tap_test`), `tools/mpc-one/results.py`, `tools/mpc-one/app_checks.py` (the `tap-test` check), and `tools/touch/fit.py` with `tools/touch/tests/test_fit.py`.
