#!/usr/bin/env python3
"""Tests for sd-card-round.py, the SD card round's two commands. No device: a stand-in program takes every
step's place (MPFREE_ROUND_FAKE) and says what the real one would, the MPC's two SSH ports are sockets on
this computer that open and close as the MPC would (Akai's system on one, the stick's system on the other),
and sudo and ssh are stand-ins on PATH. The results go to a temporary folder.

They check the order of the steps and what each is given, the disk shown and confirmed with y before anything
is written (and every way that stops it: n, no answer, no stick, two sticks, a different disk at the write),
one sudo password after the y, every stop (a stick that isn't MPFree's, partition 4 changed, a boot-critical
hash that changed), the SD card left in the MPC throughout (and repaired there by the SD card test),
resuming with --from, the hands-off round's variables, the clean power-off request, and the zip.
"""
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
TOOLS = os.path.dirname(HERE)
TOOL = os.path.join(TOOLS, "sd-card-round.py")
REPO = os.path.dirname(os.path.dirname(TOOLS))

HASHES = {p: f"{i:x}" * 64 for i, p in enumerate(("mmcblk0p1", "mmcblk0p2", "mmcblk0p3", "mmcblk0p4", "mmcblk0p5",
                                                   "mmcblk0boot0", "mmcblk0boot1", "mmcblk0p6"), start=1)}


def boot_map(hashes=None, card=False):
    hashes = dict(HASHES, **(hashes or {}))
    table = " 179        0    7636800 mmcblk0\n 179        8    2921775 mmcblk0p8\n"
    if card:
        table += " 179       96   62367744 mmcblk1\n 179       97   62351360 mmcblk1p1\n"
    return ("MPFREE BOOT/RECOVERY MAP - READ ONLY\n\n=== Kernel and command line ===\nLinux version 6.18.44\n\n"
            "=== Partition table (sysfs, names and geometry only) ===\n" + table +
            "\n=== Boot-critical partition hashes (read via dd, no output file) ===\n" +
            "".join(f"{p} {h}\n" for p, h in hashes.items()) +
            "\n=== Rockchip loader signatures (first 16 bytes only) ===\n...\n"
            "\nEND MPFREE BOOT/RECOVERY MAP (no writes were requested)\n")


INSPECT = ("partition 1: mpfree-test-root        444 MiB at 1 MiB\n"
           "partition 4: mpfree-test-data      58128 MiB at 1024 MiB\n"
           "made: MPFree stick, made by MPFree USB creator 0.1.0; developer SSH: on (port 2222, key only)\n"
           "partition 4: MPFREE-DATA ext4\nbackup: mpc-one-emmc-20261116T014409Z\n")



def lsblk(*disks):
    return json.dumps({"blockdevices": list(disks)})


def stick_disk(name="sde", serial="0401aaaa", model="USB 3.2.1 FD", size=62026416128):
    parts = [("1", "mpfree-test-root", "", "ext4"), ("2", "mpfree-test-log", "", "ext4"),
             ("3", "mpfree-test-kits", "", "ext4"), ("4", "mpfree-test-data", "MPFREE-DATA", "ext4"),
             ("5", "mpfree-setup", "MPFREE", "vfat")]
    return {"name": name, "type": "disk", "tran": "usb", "size": size, "vendor": "PNY     ", "model": model,
            "serial": serial, "label": None, "partlabel": None, "fstype": None,
            "children": [{"name": f"{name}{n}", "type": "part", "tran": None, "size": 1, "vendor": None,
                          "model": None, "serial": None, "label": label or None, "partlabel": pl, "fstype": fs}
                         for n, pl, label, fs in parts]}


OTHERS = [{"name": "nvme0n1", "type": "disk", "tran": "nvme", "size": 1000204886016, "vendor": None,
           "model": "Samsung SSD 980", "serial": "S1", "label": None, "partlabel": None, "fstype": None,
           "children": [{"name": "nvme0n1p1", "type": "part", "partlabel": "mpfree-test-root"}]},
          {"name": "sdb", "type": "disk", "tran": "usb", "size": 196608, "vendor": "Novation", "model": "Easy Start",
           "serial": "N1", "children": [{"name": "sdb1", "type": "part", "partlabel": None, "label": "NOVATION",
                                         "fstype": "vfat"}]}]
LSBLK = lsblk(OTHERS[0], OTHERS[1], stick_disk())

FAKE = r'''#!/usr/bin/env python3
import json, os, sys
name, cmd = sys.argv[1], sys.argv[2:]
d = os.environ["FAKE_DIR"]
env = {k: v for k, v in os.environ.items()
       if k in ("MPFREE_ROUND", "MPFREE_STREAMTEST_ONLY", "MPC_PORT")
       or (k.startswith("MPFREE_ACCEPT_") and k != "MPFREE_ACCEPT_ROUND")}
with open(os.environ["FAKE_LOG"], "a") as fh:
    fh.write(json.dumps({"name": name, "cmd": cmd, "env": env}) + "\n")
def given(ext):
    p = os.path.join(d, f"{name}.{ext}")
    return open(p).read() if os.path.exists(p) else None
DEFAULTS = %(defaults)s
out = given("out")
sys.stdout.write(DEFAULTS.get(name, "") if out is None else out)
report = given("report")
if report is None and name.startswith("boot-map"):
    report = DEFAULTS["boot-map"]
if report is not None:
    with open(os.path.join(os.environ["MPC_REPORT_DIR"], f"mpc-one-boot-map-{name}.txt"), "w") as fh:
        fh.write(report)
if name.startswith("power-off"):
    with open(os.path.join(d, "power-offs"), "a") as fh:
        fh.write(name + "\n")
    open(os.path.join(d, "power-off.done"), "w").close()
sys.exit(int(given("rc") or 0))
'''

FAKE_SUDO = r'''#!/bin/sh
echo "sudo $*" >> "$FAKE_SUDO_LOG"
'''

FAKE_SSH = r'''#!/usr/bin/env python3
import json, os, sys
with open(os.environ["FAKE_SSH_LOG"], "w") as fh:
    json.dump({"args": sys.argv[1:], "stdin": sys.stdin.read()}, fh)
print("asked the stick's system for a clean power-off")
'''


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Mpc:
    """The MPC's two SSH ports on this computer. Before the stand-in power-off step: Akai's system answers in
    prepare, the stick's system in run. After the first, the stick's system again (switched on with the stick in,
    for the card's check after the shut down); after the second, Akai's system (switched on without the stick).
    With `one_boot` (no card check after), Akai's system after the first."""

    def __init__(self, fake_dir):
        self.fake_dir = fake_dir
        self.akai, self.stick = free_port(), free_port()
        self.mode = "prepare"
        self.mpfree_boots = True
        self.one_boot = False
        # Seconds after the power-off before the owner switches it on into Akai's system (nothing answers).
        self.back_after = 0
        self.sockets = {}
        self.on = True
        self.thread = threading.Thread(target=self.loop, daemon=True)
        self.thread.start()

    def want(self):
        done = os.path.join(self.fake_dir, "power-off.done")
        off = os.path.exists(done)
        if off and time.time() - os.path.getmtime(done) < self.back_after:
            return set()
        offs = 0
        if off:
            with open(os.path.join(self.fake_dir, "power-offs")) as fh:
                offs = len(fh.read().splitlines())
        if self.mode == "prepare" or offs >= (1 if self.one_boot else 2):
            return {self.akai}
        # A stick that doesn't start leaves Akai's system to come up instead.
        return {self.stick} if self.mpfree_boots else {self.akai}

    def loop(self):
        while self.on:
            want = self.want()
            for port in list(self.sockets):
                if port not in want:
                    self.sockets.pop(port).close()
            for port in want - set(self.sockets):
                s = socket.socket()
                s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                s.bind(("127.0.0.1", port))
                s.listen(16)
                s.setblocking(False)
                self.sockets[port] = s
            for s in self.sockets.values():
                try:
                    s.accept()[0].close()
                except OSError:
                    pass
            time.sleep(0.01)
        for s in self.sockets.values():
            s.close()

    def stop(self):
        self.on = False
        self.thread.join()


class RoundTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="mpfree-round-test-")
        t = self.tmp
        self.results, self.work, self.research = (os.path.join(t, n) for n in ("results", "work", "research"))
        self.fake_dir, self.fakebin = os.path.join(t, "fake"), os.path.join(t, "bin")
        for d in (self.work, self.research, self.fake_dir, self.fakebin, os.path.join(self.work, "akai-update-files")):
            os.makedirs(d)
        self.key = os.path.join(t, "mpc_key")
        for path in (self.key, self.key + ".pub"):
            with open(path, "w") as fh:
                fh.write("key\n")
        old, new = (os.path.join(self.work, f"dev-tools-{n}") for n in ("old", "new"))
        os.makedirs(old)
        os.makedirs(new)
        os.utime(old, (1, 1))
        self.dev_tools = new
        self.fake = os.path.join(t, "fake-step")
        defaults = {"local-checks": "LOCAL-CHECKS-OK\n", "stick-before": INSPECT, "stick-after": INSPECT,
                    "disk-look": LSBLK, "disk-again": LSBLK,
                    "write-stick": "done the stick is ready: put it in the MPC\n", "boot-map": boot_map(),
                    "card-after": "the SD card write window at this start, after 6 s: open\nstate=open\n"
                                  "message=The SD card is open for saving.\nfs=exfat\n",
                    "card-repair": "the SD card write window now, after 4 s: open\nstate=open\n"
                                   "CARD-REPAIR: not needed: the window says open (The SD card is open); a card "
                                   "that isn't marked has nothing for Repair to mend\n"}
        self.write(self.fake, FAKE % {"defaults": repr(defaults)}, 0o755)
        self.write(os.path.join(self.fakebin, "sudo"), FAKE_SUDO, 0o755)
        self.write(os.path.join(self.fakebin, "ssh"), FAKE_SSH, 0o755)
        self.mpc = Mpc(self.fake_dir)
        self.env = {"PATH": self.fakebin + os.pathsep + os.environ.get("PATH", "/usr/bin:/bin"), "HOME": t,
                    "MPFREE_ACCEPT_ROUND": "YES", "MPFREE_ROUND_FAKE": self.fake, "FAKE_DIR": self.fake_dir,
                    "FAKE_LOG": os.path.join(t, "steps.log"), "FAKE_SUDO_LOG": os.path.join(t, "sudo.log"),
                    "FAKE_SSH_LOG": os.path.join(t, "ssh.log"), "MPFREE_RESULTS_DIR": self.results,
                    "MPFREE_WORK_DIR": self.work, "MPC_REPORT_DIR": self.research, "MPC_KEY": self.key,
                    "MPC_IP": "127.0.0.1", "MPC_PORT": str(self.mpc.akai), "MPC_TEST_PORT": str(self.mpc.stick),
                    "MPFREE_ROUND_POLL": "0.05", "MPFREE_ROUND_SETTLE": "0", "MPFREE_ROUND_BOOT_WAIT": "5",
                    "MPFREE_ROUND_OFF_WAIT": "5", "MPFREE_ROUND_WINDOW_QUIET": "0"}

    def tearDown(self):
        self.mpc.stop()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def write(self, path, text, mode=0o644):
        with open(path, "w") as fh:
            fh.write(text)
        os.chmod(path, mode)

    def given(self, name, rc=None, out=None, report=None):
        for ext, value in (("rc", rc), ("out", out), ("report", report)):
            if value is not None:
                self.write(os.path.join(self.fake_dir, f"{name}.{ext}"), str(value))

    def tool(self, *args, answer="y\n", **env):
        """The tool, with `answer` typed at its questions (None: no terminal, nothing typed)."""
        return subprocess.run([sys.executable, "-I", TOOL, *args], env=dict(self.env, **env), text=True,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120,
                              **({"stdin": subprocess.DEVNULL} if answer is None else {"input": answer}))

    def sudo_calls(self):
        if not os.path.exists(self.env["FAKE_SUDO_LOG"]):
            return []
        with open(self.env["FAKE_SUDO_LOG"]) as fh:
            return fh.read().splitlines()

    def steps(self):
        path = self.env["FAKE_LOG"]
        if not os.path.exists(path):
            return []
        with open(path) as fh:
            return [json.loads(line) for line in fh]

    def names(self):
        return [s["name"] for s in self.steps()]

    def step(self, name):
        return [s for s in self.steps() if s["name"] == name][-1]

    def current(self, *parts):
        return os.path.join(self.results, "current", *parts)

    def prepared(self, *args):
        res = self.tool("prepare", *args)
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("PREPARE-OK", res.stdout)
        os.remove(self.env["FAKE_LOG"])
        os.remove(self.env["FAKE_SUDO_LOG"])
        self.mpc.mode = "run"
        return res

    # prepare

    def test_prepare_shows_the_disk_asks_y_then_one_password_and_runs_every_step(self):
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(self.names(), ["disk-look", "local-checks", "build-arm", "build-helpers", "build-creator",
                                        "disk-again", "stick-before", "write-stick", "stick-after",
                                        "boot-map-before"])
        self.assertEqual(self.step("disk-look")["cmd"][:3], ["lsblk", "-J", "-b"])
        # The disk shown before the question: its path, make and model, size, and its partitions' names and labels.
        for text in ("The USB creator will write THIS disk", "    path:       /dev/sde",
                     "    device:     PNY USB 3.2.1 FD, 62.0 GB (62026416128 bytes), on USB",
                     "    partition 4: mpfree-test-data   label MPFREE-DATA  ext4",
                     "    partition 5: mpfree-setup       label MPFREE       vfat",
                     "    partition 1: mpfree-test-root   label (none)       ext4",
                     "  Write to /dev/sde (PNY USB 3.2.1 FD, 62.0 GB)? Type y or n:",
                     "  confirmed: /dev/sde (PNY USB 3.2.1 FD, 62.0 GB)",
                     "the disk you confirmed, still the same: /dev/sde"):
            self.assertIn(text, res.stdout)
        # Not the other disks (not on USB, or no MPFree stick).
        self.assertNotIn("nvme0n1", res.stdout)
        self.assertNotIn("Novation", res.stdout)
        # The y first, then the one password, before any step that takes long.
        out = res.stdout
        self.assertLess(out.index("Type y or n:"), out.index("sudo: the stick's steps need it"))
        self.assertLess(out.index("sudo: the stick's steps need it"), out.index("---- local-checks"))
        self.assertEqual(self.sudo_calls(), ["sudo -v"])
        # The local checks: every test file of the round's tools, then the disk test's own.
        checks = self.step("local-checks")["cmd"][2]
        for name in ("test_sd_card_round.py", "test_sd_card_write.py", "test_repair_sd_card.py",
                     "test_host_disktest_mpc.py", "--test disktest_sd_card", "echo LOCAL-CHECKS-OK"):
            self.assertIn(name, checks)
        # The stick: the confirmed path and no other, partition 4 kept, the newest developer tools, the round's key.
        write = self.step("write-stick")["cmd"]
        self.assertEqual(write[:3], ["sudo", "rust/target/release/mpfree-stick", "write"])
        for pair in (["--device", "/dev/sde"], ["--yes-erase", "/dev/sde"], ["--dev-tools", self.dev_tools],
                     ["--ssh-key", self.key + ".pub"], ["--record", os.path.realpath(self.work)]):
            self.assertIn(pair, [write[i:i + 2] for i in range(len(write) - 1)], write)
        self.assertNotIn("mpfree", write[3:write.index("--keep-data")])
        self.assertIn("--keep-data", write)
        self.assertNotIn("--fresh-data", write)
        for name in ("stick-before", "stick-after"):
            self.assertEqual(self.step(name)["cmd"],
                             ["sudo", "rust/target/release/mpfree-stick", "inspect", "--device", "/dev/sde"])
        # No card step on this computer: the card stays in the MPC.
        self.assertNotIn("repair-sd-card", json.dumps(self.steps()))
        # Akai's system: the boot map on its port, with the card in.
        self.assertEqual(self.step("boot-map-before")["cmd"], ["bash", "tools/mpc-one/collect-over-ssh.sh",
                                                               "--boot-map"])
        self.assertEqual(self.step("boot-map-before")["env"], {"MPC_PORT": str(self.mpc.akai)})
        for text in ("partition 4 and its backups: as before", "the SD card in its slot", "PREPARE-OK",
                     "NEXT: run command 2", "The SD card stays in the MPC."):
            self.assertIn(text, res.stdout)
        self.assertNotIn("Take the card out", res.stdout)
        with open(self.current("round-state.txt")) as fh:
            state = fh.read()
        self.assertIn("prepare=ok\n", state)
        self.assertIn("done=boot-map\n", state)
        with open(self.current("round-prepare.txt")) as fh:
            log = fh.read()
        self.assertIn("PREPARE-OK", log)
        self.assertIn("typed: 'y'", log)
        self.assertIn('"name": "sde"', log, "lsblk's words are in the round's log")
        self.assertTrue(any(n.endswith("-boot-map-before--mpc-one-boot-map-boot-map-before.txt")
                            for n in os.listdir(self.current())))

    def test_anything_but_y_writes_nothing_and_asks_no_password(self):
        for answer, words in (("n\n", "typed: 'n'"), ("no\n", "typed: 'no'"), ("sdf\nyes please\nq\n", "Type y or n."),
                              ("", "(no answer"), (None, "(no answer")):
            with self.subTest(answer=answer):
                self.tearDown()
                self.setUp()
                res = self.tool("prepare", answer=answer)
                self.assertEqual(res.returncode, 1, res.stdout)
                self.assertIn(words, res.stdout)
                self.assertIn("STOP: not confirmed: nothing was written", res.stdout)
                self.assertEqual(self.names(), ["disk-look"])
                self.assertEqual(self.sudo_calls(), [])

    def test_y_after_a_wrong_answer_goes_on(self):
        res = self.tool("prepare", answer="sure\nY\n")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(res.stdout.count("Type y or n:"), 2)

    def test_no_stick_or_two_sticks_stop_before_the_question(self):
        two = lsblk(stick_disk(), stick_disk(name="sdf", serial="0401bbbb"))
        for listing, words in ((lsblk(*OTHERS), "no MPFree stick among this computer's USB disks"),
                               (two, "more than one MPFree stick is in this computer (/dev/sde, /dev/sdf)"),
                               ("not json", "lsblk's list of disks could not be read")):
            with self.subTest(words=words):
                self.tearDown()
                self.setUp()
                self.given("disk-look", out=listing)
                res = self.tool("prepare")
                self.assertEqual(res.returncode, 1, res.stdout)
                self.assertIn(words, res.stdout)
                self.assertIn("nothing was written", res.stdout)
                self.assertNotIn("Type y or n", res.stdout)
                self.assertEqual(self.sudo_calls(), [])

    def test_a_different_disk_at_the_write_is_never_written(self):
        for disk in (stick_disk(serial="0401cccc"), stick_disk(name="sdf"), stick_disk(model="Other"),
                     stick_disk(size=31000000000)):
            with self.subTest(disk=disk["name"] + disk["serial"] + disk["model"]):
                self.tearDown()
                self.setUp()
                self.given("disk-again", out=lsblk(disk))
                res = self.tool("prepare")
                self.assertEqual(res.returncode, 1, res.stdout)
                self.assertIn("is not the disk you confirmed", res.stdout)
                self.assertNotIn("stick-before", self.names())
                self.assertNotIn("write-stick", self.names())

    def test_a_stick_that_isnt_an_mpfree_stick_is_never_written(self):
        for out in (INSPECT.replace("developer SSH: on", "developer SSH: off"),
                    INSPECT.replace("MPFREE-DATA ext4", "MYDISK vfat")):
            with self.subTest(out=out[:40]):
                self.given("stick-before", out=out)
                res = self.tool("prepare")
                self.assertEqual(res.returncode, 1, res.stdout)
                self.assertIn("STOP: /dev/sde is not an MPFree stick", res.stdout)
                self.assertNotIn("write-stick", self.names())
                with open(self.current("round-prepare.txt")) as fh:
                    self.assertIn("STOP: /dev/sde is not an MPFree stick", fh.read())

    def test_partition_4_changed_stops_the_round(self):
        self.given("stick-after", out=INSPECT.replace("backup: mpc-one-emmc-20261116T014409Z\n", ""))
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("doesn't show partition 4 and its backups as before", res.stdout)
        self.assertNotIn("boot-map-before", self.names())

    def test_from_needs_the_steps_before_at_this_commit(self):
        res = self.tool("prepare", "--from", "stick")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("--from stick: the steps before it ran at another commit", res.stdout)
        self.assertEqual(self.names(), [])

    def test_a_boot_map_stop_carries_on_from_boot_map_without_a_question_or_a_password(self):
        text = boot_map().replace(f"mmcblk0boot1 {HASHES['mmcblk0boot1']}\n", "mmcblk0boot1: no block device\n")
        self.given("boot-map-before", report=text)
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("the boot map has no hash for mmcblk0boot1; then run prepare --from boot-map", res.stdout)
        os.remove(self.env["FAKE_LOG"])
        os.remove(self.env["FAKE_SUDO_LOG"])
        os.remove(os.path.join(self.fake_dir, "boot-map-before.report"))
        res = self.tool("prepare", "--from", "boot-map", answer=None)
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(self.names(), ["boot-map-before"])
        self.assertEqual(self.sudo_calls(), [])
        self.assertNotIn("Type y or n", res.stdout)

    def test_from_stick_asks_which_disk_again(self):
        self.given("write-stick", rc=1)
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("run prepare --from stick", res.stdout)
        os.remove(self.env["FAKE_LOG"])
        os.remove(os.path.join(self.fake_dir, "write-stick.rc"))
        res = self.tool("prepare", "--from", "stick")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(self.names(), ["disk-look", "disk-again", "stick-before", "write-stick", "stick-after",
                                        "boot-map-before"])
        self.assertIn("Type y or n:", res.stdout)
        # The same results folder: the first attempt's logs stay with this round.
        self.assertTrue(any(n.endswith("-local-checks.log") for n in os.listdir(self.current())))

    def test_a_write_cut_off_part_way_carries_on_from_stick_and_keeps_partition_4(self):
        self.given("write-stick", rc=1)
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("if it was cut off while writing, run prepare --from stick", res.stdout)
        os.remove(self.env["FAKE_LOG"])
        os.remove(os.path.join(self.fake_dir, "write-stick.rc"))
        # The creator's half-written stick: partition 4 alone in the table.
        half = stick_disk()
        half["children"] = [c for c in half["children"] if c["partlabel"] == "mpfree-test-data"]
        self.given("disk-look", out=lsblk(half))
        self.given("disk-again", out=lsblk(half))
        self.given("stick-before", out="partition 4: mpfree-test-data      58128 MiB at 1024 MiB\n"
                                       "not an MPFree stick (no mpfree-test-root partition)\n")
        res = self.tool("prepare", "--from", "stick")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("(partition 4 alone: an earlier write was cut off part way", res.stdout)
        self.assertIn("the look after is checked against the one before the first try", res.stdout)
        self.assertEqual(self.step("write-stick")["cmd"][4:8], ["--device", "/dev/sde", "--yes-erase", "/dev/sde"])
        self.assertIn("partition 4 and its backups: as before", res.stdout)
        # After a write, partition 4 not as before the first try stops it.
        self.given("stick-after", out=INSPECT.replace("backup: mpc-one-emmc-20261116T014409Z\n", ""))
        res = self.tool("prepare", "--from", "stick")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("doesn't show partition 4 and its backups as before", res.stdout)

    def test_partition_4_alone_with_no_look_from_before_is_never_written(self):
        half = stick_disk()
        half["children"] = [c for c in half["children"] if c["partlabel"] == "mpfree-test-data"]
        self.given("disk-look", out=lsblk(half))
        self.given("disk-again", out=lsblk(half))
        self.given("stick-before", out="partition 4: mpfree-test-data      58128 MiB at 1024 MiB\n"
                                       "not an MPFree stick (no mpfree-test-root partition)\n")
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("no look at it from before; nothing was written", res.stdout)
        self.assertNotIn("write-stick", self.names())

    def test_no_card_in_the_mpc_is_said_before_command_2(self):
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("note: no SD card in the MPC's slot. Put it in before command 2", res.stdout)
        self.given("boot-map-before", report=boot_map(card=True))
        res = self.tool("prepare", "--from", "boot-map")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("  the SD card is in the MPC's slot", res.stdout)

    def test_a_failed_build_changes_nothing(self):
        self.given("build-helpers", rc=101)
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("the helpers didn't build", res.stdout)
        self.assertEqual(self.names(), ["disk-look", "local-checks", "build-arm", "build-helpers"])

    def test_earlier_files_go_into_their_own_zip_first(self):
        os.makedirs(self.current())
        self.write(self.current("01-old.log"), "old run\n")
        res = self.tool("prepare")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("Earlier files in the results folder, not this round's", res.stdout)
        zips = [n for n in os.listdir(self.results) if n.endswith(".zip")]
        self.assertEqual(len(zips), 1)
        self.assertNotIn("01-old.log", os.listdir(self.current()))

    def test_needs_the_opt_in_and_no_sudo(self):
        res = self.tool("prepare", MPFREE_ACCEPT_ROUND="")
        self.assertEqual(res.returncode, 1)
        self.assertIn("opt-in required", res.stdout)
        res = self.tool("run", MPFREE_ACCEPT_ROUND="")
        self.assertIn("MPFREE_ACCEPT_ROUND=YES python3 tools/mpc-one/sd-card-round.py run", res.stdout)
        self.assertEqual(self.names(), [])
        self.assertFalse(os.path.exists(self.env["FAKE_SUDO_LOG"]))

    # run

    def test_run_does_every_test_hands_off_and_zips_it_all(self):
        self.prepared()
        # Each shut down takes a moment before the owner switches it on again.
        self.mpc.back_after = 0.5
        res = self.tool("run")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(self.names(), ["card-repair", "sd-card", "card-takes", "card-saves", "card-test",
                                        "stream-read", "stream-recorder", "stream-app", "heat", "card-pull",
                                        "power-off", "card-after", "power-off-again", "boot-map-after"])
        self.assertEqual(self.step("card-repair")["cmd"][1:], [TOOL, "card-repair"])
        sd = self.step("sd-card")
        self.assertEqual(sd["cmd"], ["python3", "tools/mpc-one/host_disktest_mpc.py", "--sd-card", "--repair-card"])
        self.assertEqual(sd["env"], {"MPFREE_ACCEPT_DISKTEST": "YES", "MPFREE_ROUND": "1",
                                     "MPC_PORT": str(self.mpc.akai)})
        self.assertEqual(self.step("stream-read")["env"]["MPFREE_ACCEPT_DISKTEST"], "READ-ONLY")
        self.assertEqual(self.step("stream-app")["cmd"], ["python3", "tools/mpc-one/host_streamtest_mpc.py"])
        self.assertEqual(self.step("stream-app")["env"]["MPFREE_ACCEPT_STREAMTEST"], "YES")
        # The app's card workflows, each a step of its own.
        for name in ("card-takes", "card-saves", "card-test"):
            self.assertEqual(self.step(name)["cmd"], ["python3", "tools/mpc-one/host_streamtest_mpc.py", "--sd-card"])
            self.assertEqual(self.step(name)["env"], {"MPFREE_ACCEPT_STREAMTEST": "YES", "MPFREE_ROUND": "1",
                                                      "MPFREE_STREAMTEST_ONLY": name,
                                                      "MPC_PORT": str(self.mpc.akai)})
        self.assertEqual(self.step("card-pull")["cmd"],
                         ["python3", "tools/mpc-one/host_disktest_mpc.py", "--sd-card-pull"])
        self.assertEqual(self.step("card-pull")["env"]["MPFREE_ACCEPT_DISKTEST"], "READ-ONLY")
        self.assertTrue(all(s["env"].get("MPFREE_ROUND") == "1" for s in self.steps()[1:10]))
        self.assertEqual(self.step("power-off")["cmd"][1:], [TOOL, "power-off"])
        self.assertEqual(self.step("power-off-again")["cmd"][1:], [TOOL, "power-off"])
        self.assertEqual(self.step("card-after")["cmd"][1:], [TOOL, "card-after"])
        for text in ("YOUR TURN: switch the MPC off. Put the MPFree stick in its USB port (the SD card stays in its "
                     "slot)", "the MPC is off",
                     "YOUR TURN, whenever you're back (no hurry: it waits as long as it takes): take the stick out "
                     "of the MPC (the SD card stays in)", "mmcblk0p1     same",
                     "boot map: every boot-critical hash as before", "sd-card: ran", "heat: ran", "ROUND-OK",
                     "card-takes: ran", "card-saves: ran", "card-test: ran", "card pull: ran",
                     "repair in the MPC: not needed: the window says open",
                     "Stay by the MPC for a minute: if Akai's system marked the card, the round asks you for the "
                     "Repair test first",
                     "when it says PULL-NOW, pull the SD card out of the MPC's slot; when it says PULL-BACK, put it "
                     "back in.", "YOUR TURN: switch the MPC on again, the stick still in",
                     "card after shut down: checks clean (the in-use mark clear, fsck.exfat -n clean) after the "
                     "shut down", "UPLOAD THIS ONE FILE"):
            self.assertIn(text, res.stdout)
        self.assertEqual(res.stdout.count("the MPC is off"), 2, res.stdout)
        # The card stays in, except for the one pull while it is read-only.
        self.assertNotIn("PUT THE SD CARD IN", res.stdout)
        self.assertEqual(res.stdout.count("pull the SD card out"), 1, res.stdout)
        self.assertLess(res.stdout.index("== 8. card-pull"), res.stdout.index("pull the SD card out"))
        self.assertLess(res.stdout.index("pull the SD card out"), res.stdout.index("---- card-pull:"))
        # No password in command 2.
        self.assertEqual(self.sudo_calls(), [])
        zips = [n for n in os.listdir(self.results) if n.endswith(".zip")]
        self.assertEqual(len(zips), 1)
        with zipfile.ZipFile(os.path.join(self.results, zips[0])) as zf:
            names = [n.split("/", 1)[1] for n in zf.namelist()]
            for want in ("round-prepare.txt", "round-run.txt", "round-state.txt", "MANIFEST.txt"):
                self.assertIn(want, names)
            for step in ("write-stick", "boot-map-before", "sd-card", "heat", "boot-map-after"):
                self.assertTrue(any(n.endswith(f"-{step}.log") for n in names), step)
            run_text = zf.read(next(n for n in zf.namelist() if n.endswith("round-run.txt"))).decode()
            self.assertIn("ROUND-OK", run_text)

    def test_sd_only_and_a_changed_hash_fail_the_round_but_still_zip(self):
        self.prepared()
        self.given("boot-map-after", report=boot_map({"mmcblk0p2": "f" * 64}))
        self.given("sd-card", rc=1)
        res = self.tool("run", "--sd-only")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertEqual(self.names(), ["card-repair", "sd-card", "card-takes", "card-saves", "card-test",
                                        "card-pull", "power-off", "card-after", "power-off-again", "boot-map-after"])
        for text in ("mmcblk0p2     DIFFERENT", "boot map: CHANGED: mmcblk0p2", "sd-card: exit code 1",
                     "ROUND-NOT-OK", "UPLOAD THIS ONE FILE"):
            self.assertIn(text, res.stdout)

    def test_only_runs_the_checks_picked_and_still_checks_the_card_and_the_boot_map(self):
        self.prepared()
        self.mpc.back_after = 0.5
        res = self.tool("run", "--only", "card-takes,card-saves")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertEqual(self.names(), ["card-repair", "card-takes", "card-saves", "power-off", "card-after",
                                        "power-off-again", "boot-map-after"])
        for text in ("== 3. sd-card: left out (run --only card-saves,card-takes) ==",
                     "== 6. card-test: left out", "== 7. the stick tests: left out", "== 8. card-pull: left out",
                     "card-takes: ran", "card-saves: ran", "boot map: every boot-critical hash as before",
                     "card after shut down: checks clean", "ROUND-OK"):
            self.assertIn(text, res.stdout)
        # Nothing asks for the pull.
        self.assertNotIn("pull the SD card out", res.stdout)

    def test_only_fails_the_round_when_a_check_picked_fails(self):
        self.prepared()
        self.given("card-takes", rc=1)
        res = self.tool("run", "--only", "card-takes")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertEqual(self.names(), ["card-repair", "card-takes", "power-off", "card-after", "power-off-again",
                                        "boot-map-after"])
        for text in ("card-takes: exit code 1", "ROUND-NOT-OK"):
            self.assertIn(text, res.stdout)

    def test_only_takes_known_steps_and_not_with_sd_only(self):
        self.prepared()
        res = self.tool("run", "--only", "card-takes,heat")
        self.assertEqual(res.returncode, 2, res.stdout)
        self.assertIn("heat: pick from sd-card, card-takes, card-saves, card-test, stick, card-pull", res.stdout)
        for args in (["--only", ""], ["--only", "card-takes", "--sd-only"]):
            res = self.tool("run", *args)
            self.assertEqual(res.returncode, 2, res.stdout)
        self.assertEqual(self.names(), [])

    def test_a_failed_sd_card_test_lets_the_windows_close_before_the_stick_tests(self):
        self.prepared()
        self.given("sd-card", rc=1)
        res = self.tool("run")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("letting the SD card's windows close by themselves first", res.stdout)
        self.assertEqual(self.names()[:6], ["card-repair", "sd-card", "card-takes", "card-saves", "card-test",
                                            "stream-read"])

    def test_a_card_not_clean_after_the_shut_down_or_a_failed_card_step_fails_the_round(self):
        for given, said in ((("card-after", "out", "the SD card write window at this start, after 8 s: refused\n"
                                                   "state=refused\nmessage=the card wasn't safely removed last time\n"),
                             "card after shut down: NOT CLEAN or not checked: refused (the card wasn't safely "
                             "removed last time)"),
                            (("card-after", "rc", 1), "card after shut down: not checked: exit code 1"),
                            (("card-takes", "rc", 1), "card-takes: exit code 1"),
                            (("card-saves", "rc", 1), "card-saves: exit code 1"),
                            (("card-test", "rc", 1), "card-test: exit code 1"),
                            (("card-repair", "out", "CARD-REPAIR: NOT CLEAN after Repair the card (marked): the "
                                                    "repair ran, but still: marked; it stays read-only\n"),
                             "repair in the MPC: NOT CLEAN after Repair the card (marked)"),
                            (("card-pull", "rc", 1), "card pull: exit code 1")):
            for f in os.listdir(self.fake_dir):
                if f.startswith(("power-off", "card-")):
                    os.remove(os.path.join(self.fake_dir, f))
            self.mpc.mode = "prepare"
            self.prepared()
            name, ext, value = given
            self.given(name, **{ext: value})
            res = self.tool("run", "--sd-only")
            self.assertEqual(res.returncode, 1, res.stdout)
            self.assertIn(said, res.stdout)
            self.assertIn("ROUND-NOT-OK", res.stdout)
            # The second boot is always shut down cleanly, and the boot map still taken.
            self.assertEqual(self.names()[-2:], ["power-off-again", "boot-map-after"])

    def test_mpfree_not_answering_runs_nothing_on_it_but_takes_the_boot_map(self):
        self.prepared()
        # The stick doesn't start, so Akai's system answers from the start (no clock to race).
        self.mpc.mpfree_boots = False
        res = self.tool("run", MPFREE_ROUND_BOOT_WAIT="0.5")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("MPFree didn't answer: nothing was run on the MPC.", res.stdout)
        self.assertIn("mpfree: did not answer", res.stdout)
        self.assertEqual(self.names(), ["boot-map-after"])

    def test_the_waits_for_the_owners_hands_have_no_time_limit(self):
        # The owner, 24 Nov 20:06Z: "you shouldn't be having things like waiting for me to boot the MPC on a
        # timer. I'll get to that when I come back to the computer."
        self.prepared()
        self.mpc.back_after = 2
        env = dict(self.env, MPFREE_ROUND_REMIND="0.5")
        del env["MPFREE_ROUND_BOOT_WAIT"]
        res = subprocess.run([sys.executable, "-I", TOOL, "run", "--sd-only"], env=env, text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120, input="")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn(f"waiting for MPFree's system on the stick (127.0.0.1 port {self.mpc.stick}), as long as it "
                      "takes...", res.stdout)
        self.assertIn(f"waiting for Akai's system with developer mode on (127.0.0.1 port {self.mpc.akai}), as long "
                      "as it takes...", res.stdout)
        self.assertRegex(res.stdout, r"still waiting \(\d+ s\); is developer mode on \(SHIFT \+ MENU, then "
                                     r"Developer\)\?")
        self.assertNotIn("up to 15 minutes", res.stdout)
        self.assertNotIn("no change within", res.stdout)
        self.assertIn("ROUND-OK", res.stdout)
        # Only the switching off, which the MPC does by itself, has a limit.
        self.assertIn("waiting for the MPC to switch off (127.0.0.1 port", res.stdout)
        self.assertIn("up to 1 minute", res.stdout)

    def test_ctrl_c_while_waiting_for_akais_system_still_packs_the_zip(self):
        self.prepared()
        env = dict(self.env)
        del env["MPFREE_ROUND_BOOT_WAIT"]
        proc = subprocess.Popen([sys.executable, "-I", TOOL, "run", "--sd-only"], env=env, text=True,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        out = []
        for line in proc.stdout:
            out.append(line)
            # The owner doesn't switch it on into Akai's system after the second shut down.
            if line.startswith("---- power-off-again:"):
                self.mpc.back_after = 1000
            if "waiting for Akai's system" in line:
                break
        time.sleep(0.3)
        proc.send_signal(signal.SIGINT)
        rest, _ = proc.communicate(timeout=60)
        text = "".join(out) + rest
        self.assertEqual(proc.returncode, 1, text)
        for want in ("boot map: not taken: stopped with Ctrl-C before the boot map was taken", "sd-card: ran",
                     "ROUND-NOT-OK", "UPLOAD THIS ONE FILE"):
            self.assertIn(want, text)
        self.assertEqual(len([n for n in os.listdir(self.results) if n.endswith(".zip")]), 1)

    def test_the_card_in_the_mpc_for_both_boot_maps_is_as_it_should_be(self):
        self.given("boot-map-before", report=boot_map(card=True))
        self.prepared()
        self.given("boot-map-after", report=boot_map(card=True))
        res = self.tool("run", "--sd-only")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("ROUND-OK", res.stdout)
        self.assertNotIn("note:", res.stdout)

    def test_run_needs_prepare_at_this_commit(self):
        res = self.tool("run")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("command 1 (prepare) hasn't finished", res.stdout)
        self.prepared()
        with open(self.current("round-state.txt"), "a") as fh:
            fh.write("commit=0000000000000000000000000000000000000000\n")
        res = self.tool("run")
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("this clone is at another commit", res.stdout)
        self.assertEqual(self.names(), [])

    # The power-off request.

    def test_power_off_asks_the_sticks_system_over_its_own_ssh(self):
        folder = os.path.join(self.work, "creator-stick-20261124T050000Z")
        os.makedirs(folder)
        self.write(os.path.join(folder, "report.txt"), "report\n")
        self.write(os.path.join(folder, "known_hosts"), "mpfree-kexec-test ssh-ed25519 AAAA\n")
        res = self.tool("power-off")
        self.assertEqual(res.returncode, 0, res.stdout)
        with open(self.env["FAKE_SSH_LOG"]) as fh:
            ssh = json.load(fh)
        args = ssh["args"]
        self.assertIn(["-p", str(self.mpc.stick)], [args[i:i + 2] for i in range(len(args) - 1)])
        for opt in (f"UserKnownHostsFile={folder}/known_hosts", "StrictHostKeyChecking=yes", "BatchMode=yes"):
            self.assertIn(opt, args)
        self.assertEqual(args[-2:], ["root@127.0.0.1", "sh -s"])
        self.assertTrue(ssh["stdin"].startswith("R=''\n"))
        # The script itself, on a stand-in root: one word, written whole, nothing else.
        busybox = shutil.which("busybox") or shutil.which("sh")
        root = os.path.join(self.tmp, "root")
        os.makedirs(os.path.join(root, "run/mpfree-app"))
        script = ssh["stdin"].replace("R=''", f"R='{root}'", 1)
        res = subprocess.run([busybox, "sh"] if busybox.endswith("busybox") else [busybox], input=script, text=True,
                             capture_output=True)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(os.listdir(os.path.join(root, "run/mpfree-app")), ["power-request"])
        with open(os.path.join(root, "run/mpfree-app/power-request")) as fh:
            self.assertEqual(fh.read(), "poweroff\n")
        # Not the stick's system: nothing written.
        shutil.rmtree(os.path.join(root, "run"))
        res = subprocess.run([busybox, "sh"] if busybox.endswith("busybox") else [busybox], input=script, text=True,
                             capture_output=True)
        self.assertEqual(res.returncode, 1)
        self.assertFalse(os.path.exists(os.path.join(root, "run")))

    def test_card_after_reads_the_write_windows_answer_and_never_the_serial(self):
        folder = os.path.join(self.work, "creator-stick-20261124T050000Z")
        os.makedirs(folder)
        self.write(os.path.join(folder, "report.txt"), "report\n")
        self.write(os.path.join(folder, "known_hosts"), "mpfree-kexec-test ssh-ed25519 AAAA\n")
        res = self.tool("card-after")
        self.assertEqual(res.returncode, 0, res.stdout)
        with open(self.env["FAKE_SSH_LOG"]) as fh:
            ssh = json.load(fh)
        self.assertIn(f"UserKnownHostsFile={folder}/known_hosts", ssh["args"])
        busybox = shutil.which("busybox")
        if not busybox:
            self.skipTest("BusyBox not installed")
        root = os.path.join(self.tmp, "root")
        os.makedirs(os.path.join(root, "run/mpfree-setup"))
        status = os.path.join(root, "run/mpfree-setup/sd-card-write-status")
        self.write(status, "state=open\nmessage=The SD card is open for saving.\nask=0123\nserial=5EC01A2B\n"
                           "fs=exfat\nfsck=exfatprogs 1.2.2\n")
        script = ssh["stdin"].replace("R=''", f"R='{root}'", 1)
        self.assertIn("-ge 300 ]", script)
        res = subprocess.run([busybox, "sh"], input=script, text=True, capture_output=True, timeout=30)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(res.stdout.splitlines(), [
            "the SD card write window at this start, after 0 s: open", "state=open",
            "message=The SD card is open for saving.", "fs=exfat", "fsck=exfatprogs 1.2.2"])
        # Still checking when asked: it waits (here cut to 0 s) and says so; nothing is written anywhere.
        self.write(status, "state=checking-card\n")
        res = subprocess.run([busybox, "sh"], input=script.replace("-ge 300 ]", "-ge 0 ]"), text=True,
                             capture_output=True, timeout=30)
        self.assertIn("after 0 s: checking-card", res.stdout)
        self.assertEqual(os.listdir(os.path.join(root, "run")), ["mpfree-setup"])

    # The Repair test (run's card-repair step, its own process).

    def card_repair(self, statuses, answer=None, **env):
        """card-repair against a fake ssh that answers each call with the next of `statuses` (the last again once
        they run out); returns (result, the scripts it sent)."""
        folder = os.path.join(self.work, "creator-stick-20261130T050000Z")
        os.makedirs(folder, exist_ok=True)
        self.write(os.path.join(folder, "report.txt"), "report\n")
        self.write(os.path.join(folder, "known_hosts"), "mpfree-kexec-test ssh-ed25519 AAAA\n")
        seq, log = os.path.join(self.tmp, "ssh-seq.json"), os.path.join(self.tmp, "ssh-calls.json")
        if os.path.exists(log):
            os.remove(log)
        with open(seq, "w") as fh:
            json.dump(statuses, fh)
        self.write(os.path.join(self.fakebin, "ssh"), FAKE_SSH_SEQ, 0o755)
        res = self.tool("card-repair", answer=answer, FAKE_SSH_SEQ=seq, FAKE_SSH_CALLS=log,
                        MPFREE_ROUND_REPAIR_POLL="0.05", **env)
        with open(log) as fh:
            calls = json.load(fh)
        return res, calls

    def test_card_repair_with_a_card_that_isnt_marked_asks_for_nothing(self):
        res, calls = self.card_repair(["the SD card write window now, after 4 s: open\nstate=open\n"
                                       "message=The SD card is open: MPFree writes inside its MPFree folder only.\n"])
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("CARD-REPAIR: not needed: the window says open", res.stdout)
        self.assertNotIn("YOUR TURN", res.stdout)
        self.assertEqual(len(calls), 1)
        self.assertIn("-ge 300 ]", calls[0])
        for status, said in (("the SD card write window now, after 300 s: no answer\n",
                              "CARD-REPAIR: not needed: the window gave no answer"),
                             ("the SD card write window now, after 0 s: none\nstate=none\n"
                              "message=There is no card in the SD slot.\n",
                              "CARD-REPAIR: not needed: the window says none (There is no card in the SD slot.)")):
            res, _ = self.card_repair([status])
            self.assertEqual(res.returncode, 0, res.stdout)
            self.assertIn(said, res.stdout)

    MARKED = ("the SD card write window now, after 0 s: refused\nstate=refused\nreason=marked\n"
              "message=the card wasn't safely removed last time (its in-use mark is set): check it on a computer "
              "first, or ask for a repair in the MPC\n")

    def test_card_repair_waits_for_the_owners_repair_with_no_time_limit(self):
        checked = "the SD card write window now, after 0 s: checked\nstate=checked\nmessage=The card checks clean.\n"
        repaired = ("the SD card write window now, after 0 s: open\nstate=open\nmessage=The SD card is open: MPFree "
                    "writes inside its MPFree folder only.\nrepaired=the card wasn't safely removed last time (its "
                    "in-use mark is set)\nfsck=exfatprogs 1.2.2\n")
        res, calls = self.card_repair([self.MARKED] * 6 + [checked] * 6 + [repaired], answer=None,
                                      MPFREE_ROUND_REMIND="0.2")
        self.assertEqual(res.returncode, 0, res.stdout)
        for want in ("YOUR TURN (the Repair test; no hurry, it waits as long as it takes): MPFree opened the SD card "
                     "read-only:", "the card wasn't safely removed last time (its in-use mark is set)",
                     "On the MPC: press BROWSE and tap SD card", "Tap Check card",
                     "tap Repair..., then Repair the card", "press Enter here",
                     "still waiting for the repair",
                     "CARD-REPAIR: repaired by Repair the card (the card wasn't safely removed last time (its in-use "
                     "mark is set)); the card is open for saving"):
            self.assertIn(want, res.stdout)
        self.assertEqual(len(calls), 13)
        self.assertIn("-ge 300 ]", calls[0])
        self.assertTrue(all("-ge 0 ]" in c for c in calls[1:]))
        # Only reads: no file is written on the stick's system.
        for c in calls:
            self.assertNotRegex(c, r"(^|[^2])>[^&]")

    def test_card_repair_that_leaves_the_card_not_clean_fails_and_enter_leaves_it_to_the_next_step(self):
        still = ("the SD card write window now, after 0 s: refused\nstate=refused\nreason=marked\nmessage=the repair "
                 "ran (fsck.exfat -y exit code 1, see the notes), but still: its in-use mark is set; it stays "
                 "read-only\nrepaired=the card wasn't safely removed last time\n")
        res, _ = self.card_repair([self.MARKED, self.MARKED, still])
        self.assertEqual(res.returncode, 1, res.stdout)
        self.assertIn("CARD-REPAIR: NOT CLEAN after Repair the card (the card wasn't safely removed last time): the "
                      "repair ran", res.stdout)
        # Enter: the repair is left to the SD card test's, as the recording round did.
        res, calls = self.card_repair([self.MARKED], answer="\n")
        self.assertEqual(res.returncode, 0, res.stdout)
        self.assertIn("CARD-REPAIR: left to the next step (Enter)", res.stdout)
        self.assertEqual(len(calls), 1)

    def test_card_now_reads_the_window_and_never_the_serial(self):
        _, calls = self.card_repair(["state=open\n"])
        sh = shutil.which("busybox") or shutil.which("sh")
        root = os.path.join(self.tmp, "root")
        os.makedirs(os.path.join(root, "run/mpfree-setup"))
        status = os.path.join(root, "run/mpfree-setup/sd-card-write-status")
        self.write(status, "state=open\nmessage=The SD card is open.\nask=0123\nserial=5EC01A2B\ncard=mmcblk1\n"
                           "fs=exfat\nrepaired=the card wasn't safely removed last time\nfsck=exfatprogs 1.2.2\n")
        script = calls[0].replace("R=''", f"R='{root}'", 1)
        cmd = [sh, "sh"] if sh.endswith("busybox") else [sh]
        res = subprocess.run(cmd, input=script, text=True, capture_output=True, timeout=30)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(res.stdout.splitlines(), [
            "the SD card write window now, after 0 s: open", "state=open", "message=The SD card is open.",
            "repaired=the card wasn't safely removed last time", "fsck=exfatprogs 1.2.2"])
        self.assertNotIn("5EC01A2B", res.stdout)
        # Still checking: it waits (here cut to 0 s) and says so; nothing is written anywhere.
        self.write(status, "state=checking-card\nserial=5EC01A2B\n")
        res = subprocess.run(cmd, input=script.replace("-ge 300 ]", "-ge 0 ]"), text=True, capture_output=True,
                             timeout=30)
        self.assertEqual(res.stdout.splitlines(), ["the SD card write window now, after 0 s: checking-card",
                                                   "state=checking-card"])
        self.assertEqual(os.listdir(os.path.join(root, "run")), ["mpfree-setup"])
        self.assertEqual(os.listdir(os.path.join(root, "run/mpfree-setup")), ["sd-card-write-status"])


FAKE_SSH_SEQ = r'''#!/usr/bin/env python3
import json, os, sys
script = sys.stdin.read()
log = os.environ["FAKE_SSH_CALLS"]
calls = json.load(open(log)) if os.path.exists(log) else []
calls.append(script)
json.dump(calls, open(log, "w"))
seq = json.load(open(os.environ["FAKE_SSH_SEQ"]))
sys.stdout.write(seq[min(len(calls), len(seq)) - 1])
'''


if __name__ == "__main__":
    unittest.main(verbosity=2)
