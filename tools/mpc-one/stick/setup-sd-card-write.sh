R=''
# MPFree and the SD card, step S2a of the SD card plan (docs/dev/hardware/sd-card-and-internal-drive.md):
# open the card in the MPC's SD slot for writing INSIDE ITS MPFree FOLDER ONLY, then close it cleanly.
# STATE-CHANGING ON THE CARD: its MPFree folder (made if missing), and the in-use mark exFAT keeps while the
# card is open for writing, cleared again by the clean unmount at the close. Nothing else on the card, except
# with a repair asked for (below): then also the card's filesystem records that fsck.exfat -y mends.
# (The R='' line is an empty root prefix; only tests change it.)
#
# Run as root, once per opening, when asked: /run/mpfree-app/sd-card-write.request holds a word (the disk
# test and the pad player's saves and recordings ask), and a second line `repair` when the owner asked for a
# repair (the disk test's --repair-card, for the SD card round, and the pad player's Repair the card, which
# asks the owner first every time, the SD card plan's screen 8c; never on its own), or `check` for a check
# only (the pad player's Check card, screen 8a): steps 1 to 4, then it says what it found (state checked) and
# closes, the card never made writable. Never at the same time as the read-only window (setup-sd-card.sh):
# each refuses while any mmcblk device is there.
#   1. checks, the read-only window's: the startup switch-off finished, no eMMC or SD card block device, both
#      controllers unbound, the backup not running, the internal drive not open, nothing mounted at the
#      card's places; and the system has fsck.exfat;
#   2. opens the card read-only first, exactly as the read-only window does: a udev rule in /run marks each
#      mmcblk disk read-only as it appears, only the SD card controller (ff0c0000) is bound, every mmcblk
#      device must be the card's (under the SD controller, no boot or RPMB area), ro and force_ro 1, one
#      partition or none;
#   3. reads its first sector, once, into RAM: it must be exFAT (FAT's rename can cross-link two files when a
#      card is pulled at the wrong moment, so FAT stays read-only until the pull test shows a safe way), the
#      kernel must have exfat, and the in-use mark (VolumeFlags bit 1) and the disk-error bit (bit 2) must be
#      clear. Without a repair asked for, a marked card is refused (and step 4 is not run);
#   4. checks its filesystem read-only: fsck.exfat -n on the disk the kernel still holds read-only (no
#      program can open it for writing), its version noted; without a repair asked for, anything but a clean
#      answer refuses. The card's write and discard counters and the kernel's refused writes must not have
#      moved;
#   4b. only with a repair asked for, and only if step 3 found a bit set or step 4 found problems: the
#      repair, in the MPC. force_ro 0 on the card's disk alone (refused if its lock switch is on),
#      fsck.exfat -y (it mends what it found and clears the mark), force_ro 1, then the first sector read
#      again (both bits must be clear) and fsck.exfat -n again (clean). Anything else refuses, and the card
#      stays read-only: nothing more is written to it;
#   5. makes the card's disk writable: force_ro 0 on that disk alone (ro must follow; if it stays 1, the
#      card's lock switch is on, and it is refused), mounts it rw,nosuid,nodev,noexec,noatime,dirsync,
#      errors=remount-ro (files root's and the pad player's group's) at a private place, makes its MPFree
#      folder if missing, makes that mount read-only, binds it at /run/mpfree-sd (the whole card,
#      READ-ONLY), takes the private mount away, and only then binds /run/mpfree-sd/MPFree onto itself and
#      makes that alone writable. So nothing on the system, root included, can write outside MPFree/, and
#      the copies the shared /run hands to other mount namespaces are read-only too;
#   6. waits, once a second, until asked to close (sd-card-write.close), the asker's counter in
#      sd-card-write.alive stands still for QUIET seconds, the card is taken out, or the system stops this.
#      It fails and closes if the eMMC controller is bound, a device that is not the card's appears, or the
#      filesystem stops writing (errors=remount-ro after an error);
#   7. closes: sync, both mounts unmounted (LETGO seconds for files to be let go, then whatever still holds a
#      file or folder inside the card is stopped, as a shutdown would; if even that leaves it mounted, the
#      MPC shuts down cleanly, which unmounts it). Then the disk read-only again, the first sector read again
#      (the mark must be clear: a clean unmount clears it), fsck.exfat -n again, the sectors written noted,
#      then the read-only window's close (unbind, no device left, the rule, links and mount points gone). A
#      controller that won't let go turns the MPC off, as the read-only window does.
#      A card taken out, while open or during that wait, is different (S2b's B2c): nothing can be written
#      to it or closed cleanly any more, so its mounts are taken away at once (lazily, as the read-only
#      window does) and nothing is stopped: a program still holding a file there (the pad player,
#      recording) gets errors on it and lets go itself. Then the read-only window's close.
# The only writes outside /run (RAM, the kernel log, the controller's sysfs bind and unbind files and the
# card's force_ro files): the card's MPFree folder, which only the asker writes in, the folder itself if it
# was missing, and the exFAT in-use mark the kernel sets while the card is open and clears at the unmount.
# Every program of Akai's system it runs is in NEEDS (fsck.exfat is checked when asked, so a system without
# it still makes a stick: the card then stays read-only).
# Progress and the result: /run/mpfree-setup/sd-card-write-status (key=value lines), read by the asker:
# state (checking, opening, checking-card, repairing, open, closing, closed, checked, none, refused, failed),
# message, ask (the request's word), while open card, fs, sectors, mount, write and fsck, once closed written
# (MiB), and repaired (what the repair mended) from the repair on; refused for the mark or for the check's
# problems, reason (marked or problems: what Check card and Repair the card can mend); once checked marked
# and diskerror (yes or no: the in-use mark and the disk-error bit), problems (fsck.exfat -n's exit code, 0
# clean), files (the files it counted, when it says) and fsck (its version).
# Notes: /run/mpfree-setup/sd-card-write-log.txt and the kernel log.
[ -n "$R" ] || PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
SD=ff0c0000
EMMC=ff0f0000
S="$R/run/mpfree-setup"
ASK="$R/run/mpfree-app"
MNT=/run/mpfree-sd
MPF=/run/mpfree-sd/MPFree
PRIV=/run/mpfree-sd-write
RULE="$R/run/udev/rules.d/00-mpfree-sd-ro.rules"
APP_GID=960
# Seconds: for a card to answer after the bind, for files on the card to be let go at the close, and for the
# asker's counter to stand still before the window closes (a card open for writing is marked in use, so not
# for long).
APPEAR=10
LETGO=10
QUIET=30
ALIVE="$ASK/sd-card-write.alive"
NEEDS='cat cut dd dmesg grep mkdir mount mv od readlink rm rmdir sleep sync systemctl tr udevadm umount'
opened=''
gone=''
mounted=''
card=''
dev=''
fs=''
sectors=''
serial=''
name=''
devdir=''
version=''
written=''

repaired=''
marked=''
diskerror=''
problems=''
files=''
fsck_rc=''
reason=''

mkdir -p "$S"
# The asker's word for this opening (hex digits from the request's first line), given back in every status,
# and a repair if its second line asks for one.
ask=''
how=''
if [ -f "$ASK/sd-card-write.request" ]; then
  { IFS= read -r ask; IFS= read -r how; } < "$ASK/sd-card-write.request" 2>/dev/null
fi
ask=$(printf '%s' "$ask" | tr -cd '0-9a-f' | cut -c1-32)
repair=''
[ "$how" = repair ] && repair=yes
check=''
[ "$how" = check ] && check=yes
rm -f "$ASK/sd-card-write.request" "$ASK/sd-card-write.close" "$ALIVE"
status() {   # state message
  { echo "state=$1"; echo "message=$2"; echo "ask=$ask"
    if [ "$1" = open ]; then
      echo "card=$card"; echo "fs=$fs"; echo "sectors=$sectors"; echo "mount=$MNT"; echo "write=$MPF"
      if [ -n "$serial" ]; then echo "serial=$serial"; fi
      echo "fsck=$version"
    fi
    if [ "$1" = checked ]; then
      echo "marked=$marked"; echo "diskerror=$diskerror"; echo "problems=$problems"; echo "files=$files"
      echo "fsck=$version"
    fi
    if [ -n "$written" ]; then echo "written=$written"; fi
    if [ -n "$repaired" ]; then echo "repaired=$repaired"; fi
    if [ -n "$reason" ]; then echo "reason=$reason"; fi
  } > "$S/sd-card-write-status.new" && mv "$S/sd-card-write-status.new" "$S/sd-card-write-status"
}
say() { { echo "mpfree-sd-card-write: $*" > "$R/dev/kmsg"; } 2>/dev/null; echo "$*" >> "$S/sd-card-write-log.txt"; }
devices() { for b in "$R"/sys/block/mmcblk*; do [ -e "$b" ] && echo "${b##*/}"; done; }
setro() {   # every mmcblk disk, read-only (its partitions with it)
  for b in $(devices); do
    [ -e "$R/sys/block/$b/force_ro" ] && echo 1 > "$R/sys/block/$b/force_ro" 2>/dev/null
  done
}
refused() { dmesg 2>/dev/null | grep -c 'read-only block-device mmcblk'; }
counters() {   # writes and discards of the card and its partitions (block layer stat fields 5-7 and 12-14)
  for s in "$R/sys/block/$card/stat" "$R"/sys/block/"$card"/"$card"p*/stat; do
    [ -e "$s" ] || continue
    # shellcheck disable=SC2046 # word splitting collapses sysfs padding on purpose
    set -- $(cat "$s")
    d=${s%/stat}
    echo "${d##*/} ${5:-} ${6:-} ${7:-} ${12:-} ${13:-} ${14:-}"
  done
}
sectors_written() {   # the card's disk's sectors written so far (stat field 7)
  # shellcheck disable=SC2046
  set -- $(cat "$R/sys/block/$card/stat" 2>/dev/null)
  echo "${7:-0}"
}
on() { grep -q "^[^ ]* $1 " "$R/proc/mounts" 2>/dev/null; }   # something is mounted at $1
card_mounted() { [ -n "$dev" ] && grep -q "^/dev/$dev " "$R/proc/mounts" 2>/dev/null; }
holders() {   # the processes with a file, folder or root inside the card's places
  for p in "$R"/proc/[0-9]*; do
    [ -d "$p" ] || continue
    for l in "$p/cwd" "$p/root" "$p"/fd/*; do
      case "$(readlink "$l" 2>/dev/null)" in
        "$MNT"|"$MNT"/*|"$PRIV"|"$PRIV"/*) echo "${p##*/}"; break ;;
      esac
    done
  done
}
unmount_one() {   # $1: wait up to $2 seconds for a plain unmount
  n=0
  while on "$1"; do
    umount "$R$1" 2>/dev/null && break
    [ "$n" -ge "$2" ] && return 1
    sleep 1; n=$((n + 1))
  done
  return 0
}
gone_now() {   # the card was taken out, seen now or before; from then on its mounts only go lazily
  [ -n "$gone" ] && return 0
  [ -e "$R/sys/block/$card" ] && return 1
  say "the card was taken out while it was being closed"
  gone=yes
}
let_go() {
  # The card was taken out: take its mounts away now, whatever still holds a file there, and stop
  # nothing (never the pad player, never a shutdown). Their files are gone from every path at once;
  # what holds one gets errors and lets go. A mount that stays is said; the next window won't open while
  # anything is mounted at the card's places. No sync: nothing reaches a card that's gone.
  for m in "$MPF" "$MNT" "$PRIV"; do
    on "$m" || continue
    if umount -l "$R$m" 2>/dev/null; then
      say "unmounted $m lazily: the card was taken out"
    else
      say "could not unmount $m after the card was taken out"
    fi
  done
  mounted=''
}
unmount() {
  [ -n "$mounted" ] || return 0
  gone_now && { let_go; return 0; }
  sync
  ok=yes
  for m in "$MPF" "$MNT" "$PRIV"; do
    on "$m" || continue
    unmount_one "$m" "$LETGO" && continue
    gone_now && { let_go; return 0; }
    for p in $(holders); do
      say "stopping process $p ($(cat "$R/proc/$p/comm" 2>/dev/null)): it still held a file on the card"
      kill -TERM "$p" 2>/dev/null
    done
    unmount_one "$m" 5 && continue
    gone_now && { let_go; return 0; }
    for p in $(holders); do kill -KILL "$p" 2>/dev/null; done
    unmount_one "$m" 5 || ok=''
  done
  if [ -z "$ok" ] || card_mounted; then
    gone_now && { let_go; return 0; }
    say "STOP: the card could not be unmounted; shutting down cleanly, which unmounts it"
    status failed "The SD card could not be closed, so the MPC shuts down to close it cleanly."
    sync
    systemctl poweroff || poweroff
    exit 2
  fi
  mounted=''
}
close_window() {
  trap '' TERM INT
  unmount
  rm -f "$ALIVE" "$S/sd-card-write-sector"
  [ -n "$opened" ] || return 0
  setro
  [ -e "$devdir/driver" ] && echo "$name" > "$devdir/driver/unbind" 2>/dev/null
  n=0
  while [ -n "$(devices)" ] || [ -e "$devdir/driver" ]; do
    if [ "$n" -ge 10 ]; then
      say "STOP: the SD card controller did not let go; powering off (MPFree never runs with it reachable)"
      status failed "The SD card could not be switched off again, so the MPC turns off. Take the stick out to start Akai's system."
      sync
      systemctl poweroff || poweroff -f
      exit 2
    fi
    sleep 1; n=$((n + 1))
  done
  for l in "$R"/dev/disk/by-*/*; do
    case "$(readlink "$l" 2>/dev/null)" in *mmcblk*) rm -f "$l" ;; esac
  done
  rm -f "$RULE"
  udevadm control --reload > /dev/null 2>&1
  for m in "$MPF" "$MNT" "$PRIV"; do
    [ -d "$R$m" ] && ! on "$m" && rmdir "$R$m" 2>/dev/null
  done
  opened=''
  say "window closed: no SD card block device is left"
}
fail() {
  trap - TERM INT
  say "STOP: $1"
  close_window
  status failed "$1"
  exit 1
}
refuse() {   # the card can't be opened for writing; nothing was written to it
  trap - TERM INT
  say "refused: $1"
  close_window
  status refused "$1"
  exit 3
}
stopped() {
  trap - TERM INT
  say "stopped by the system"
  close_window
  status closed "Closed: the system stopped it."
  exit 0
}
only_the_card() {
  for b in $(devices); do
    l=$(readlink "$R/sys/block/$b" 2>/dev/null)
    # Gone between the listing and the look: the card going out, never a stranger (the loop sees it next).
    [ -n "$l" ] || [ -e "$R/sys/block/$b" ] || [ -L "$R/sys/block/$b" ] || continue
    case "$l" in
      */"$name"/*) ;;
      *) fail "a block device that is not the SD card's appeared: $b" ;;
    esac
    case "$b" in *boot*|*rpmb*) fail "an eMMC area appeared under the SD controller: $b" ;; esac
  done
  for d in "$R"/sys/bus/platform/devices/"$EMMC".*; do
    [ -e "$d/driver" ] && fail "the eMMC controller ${d##*/} is switched on"
  done
  return 0
}
SECTOR="$S/sd-card-write-sector"
byte() {   # the byte at offset $1 of the sector's copy, in octal (Akai's BusyBox has no od -t)
  dd if="$SECTOR" bs=1 skip="$1" count=1 2>/dev/null | od -b | { read -r _ b _; echo "${b:-0}"; }
}
volume_serial() {   # exFAT's volume serial number (bytes 100-103, little-endian) as 8 hex digits, as a
  # computer shows it: with MPFree/'s marker file it tells this card from another (the SD card plan's B2c)
  v=''
  for o in 103 102 101 100; do v="$v$(printf '%02X' "$((0$(byte "$o")))")"; done
  echo "$v"
}
fsck_card() {   # fsck.exfat -n on the card's filesystem; its words go to the notes, its exit code to fsck_rc
  echo "--- fsck.exfat -n /dev/$dev ($1)" >> "$S/sd-card-write-log.txt"
  fsck.exfat -n "$R/dev/$dev" > "$S/sd-card-write-fsck.txt" 2>&1 < /dev/null
  fsck_rc=$?
  cat "$S/sd-card-write-fsck.txt" >> "$S/sd-card-write-log.txt"
  return "$fsck_rc"
}
counted() {   # the files the last check counted ("... files 4490"), digits only; empty if it didn't say
  grep -o 'files [0-9]*' "$S/sd-card-write-fsck.txt" 2>/dev/null | { n=''; while read -r l; do n=$l; done; echo "$n"; } |
    tr -cd '0-9'
}
marks() {   # what the sector's copy says is wrong: the in-use mark, the disk-error bit; empty if neither
  m=''
  case "$(byte 106)" in *[2367]) m="the card wasn't safely removed last time (its exFAT is marked in use)" ;; esac
  case "$(byte 106)" in *[4567]) m="${m:+$m; }the card's exFAT says a disk error was seen" ;; esac
  echo "$m"
}

trap stopped TERM INT
: >> "$S/sd-card-write-log.txt"
missing=''
for p in $NEEDS; do command -v "$p" > /dev/null 2>&1 || missing="$missing $p"; done
[ -z "$missing" ] || fail "this system lacks programs the SD card needs:$missing"
status checking "Checking"
say "started at $(cut -d' ' -f1 "$R/proc/uptime") s"

# 1. Checks, before the window opens.
command -v fsck.exfat > /dev/null 2>&1 || refuse "this system has no fsck.exfat, so the card can't be checked before writing"
grep -q "no eMMC or SD card block device is left" "$R/run/mpfree-internal-off.txt" 2>/dev/null ||
  fail "the startup switch-off of the internal storage did not finish"
[ -z "$(devices)" ] || fail "an eMMC or SD card block device is already there ($(devices | tr '\n' ' '))"
for d in "$R"/sys/bus/platform/devices/"$SD".*; do
  [ -e "$d" ] || continue
  [ -z "$devdir" ] || fail "more than one SD card controller at $SD"
  devdir=$d
done
[ -n "$devdir" ] || fail "no SD card controller at $SD"
name=${devdir##*/}
[ ! -e "$devdir/driver" ] || fail "the SD card controller $name is switched on already"
for d in "$R"/sys/bus/platform/devices/"$EMMC".*; do
  [ -e "$d/driver" ] && fail "the eMMC controller ${d##*/} is switched on"
done
grep -q '^state=running$' "$S/status" 2>/dev/null && fail "the first-start backup is running"
grep -q '^state=open$' "$S/status" 2>/dev/null && fail "the MPC's internal drive is open for Akai's kits and samples"
for m in "$MNT" "$MPF" "$PRIV"; do
  on "$m" && fail "something is mounted at $m already"
done

# 2. Open read-only, as the read-only window does.
mkdir -p "${RULE%/*}"
echo 'SUBSYSTEM=="block", KERNEL=="mmcblk*", ENV{DEVTYPE}=="disk", ACTION=="add", ATTR{force_ro}="1"' > "$RULE" ||
  fail "could not write the read-only udev rule in /run"
udevadm control --reload > /dev/null 2>&1
refused_before=$(refused)
say "opening the card read-only first: binding $name"
status opening "Switching on the SD card, read-only first"
opened=yes
echo "$name" > "$R/sys/bus/platform/drivers_probe" 2>/dev/null || fail "could not switch the SD card controller on"
n=0
while :; do
  setro
  only_the_card
  card=$(devices)
  [ -n "$card" ] && break
  [ "$n" -ge "$APPEAR" ] && break
  sleep 1; n=$((n + 1))
done
[ -e "$devdir/driver" ] || fail "the SD card controller did not switch on"
if [ -z "$card" ]; then
  say "no card answered within $APPEAR s"
  close_window
  status none "There is no card in the SD slot."
  exit 0
fi
only_the_card
case "$card" in *[!a-z0-9]*) fail "more than one disk appeared under the SD controller: $(echo $card)" ;; esac
sleep 1
setro
only_the_card
[ -e "$R/sys/block/$card" ] || fail "the card went away as it was opened"
[ "$(cat "$R/sys/block/$card/ro")" = 1 ] || fail "$card is not read-only"
[ "$(cat "$R/sys/block/$card/force_ro" 2>/dev/null)" = 1 ] || fail "$card's force_ro is not 1"
parts=''
for p in "$R/sys/block/$card/$card"p*; do
  [ -e "$p" ] || continue
  [ "$(cat "$p/ro")" = 1 ] || fail "${p##*/} is not read-only"
  parts="$parts ${p##*/}"
done
grep -q "^/dev/$card" "$R/proc/mounts" && fail "something mounted the card"
sectors=$(cat "$R/sys/block/$card/size")
set -- $parts
case $# in
  0) dev=$card ;;
  1) dev=$1 ;;
  *) refuse "the card has $# partitions; MPFree saves to a card with one, as a camera, a computer or Akai's system formats it" ;;
esac
[ -e "$R/dev/$dev" ] && [ ! -L "$R/dev/$dev" ] || fail "the card's device ($dev) is missing"

# 3. The first sector: exFAT, with its mark clear.
dd if="$R/dev/$dev" bs=512 count=1 2>/dev/null > "$SECTOR" || fail "the card's first sector could not be read"
case "$(tr -c 'A-Z0-9' '.' < "$SECTOR" | cut -c4-11)" in
  EXFAT...) fs=exfat ;;
  *) refuse "the card is not exFAT: MPFree saves only to exFAT for now (FAT and others stay read-only)" ;;
esac
grep -q "[[:space:]]exfat\$" "$R/proc/filesystems" 2>/dev/null ||
  refuse "this kernel has no exfat filesystem loaded (the stick must load it before the switch)"
serial=$(volume_serial)
need=$(marks)
case "$(byte 106)" in *[2367]) marked=yes ;; *) marked=no ;; esac
case "$(byte 106)" in *[4567]) diskerror=yes ;; *) diskerror=no ;; esac
if [ -n "$need" ]; then
  if [ -z "$repair$check" ]; then
    reason=marked
    refuse "$need: check it on a computer first, or ask for a repair in the MPC"
  fi
  say "found: $need (a ${check:+check}${repair:+repair} was asked for)"
fi
counters > "$S/sd-card-write-counters-before.txt"

# 4. Its filesystem, checked read-only.
status checking-card "Checking the card (read-only)"
version=$(fsck.exfat -V 2>&1 < /dev/null | grep -i 'version\|exfatfsck' | tr -cd 'A-Za-z0-9 .:_-' | cut -c1-80)
say "fsck.exfat: ${version:-no version given}"
if fsck_card "before writing"; then
  say "the card checks clean (fsck.exfat -n)"
elif [ -n "$repair" ]; then
  need="${need:+$need; }its check found problems (fsck.exfat -n)"
  say "found: its check found problems (fsck.exfat -n, see the notes; a repair was asked for)"
elif [ -n "$check" ]; then
  say "found: its check found problems (fsck.exfat -n exit code $fsck_rc, see the notes; a check was asked for)"
else
  reason=problems
  refuse "the card's check found problems (fsck.exfat -n, see the notes): check it on a computer first, or ask for a repair in the MPC"
fi
setro
[ "$(cat "$R/sys/block/$card/ro")" = 1 ] || fail "$card stopped being read-only during the check"
counters > "$S/sd-card-write-counters-now.txt"
[ "$(cat "$S/sd-card-write-counters-before.txt")" = "$(cat "$S/sd-card-write-counters-now.txt")" ] ||
  fail "the card's write or discard counters moved during the read-only check"
[ "$(refused)" -le "$refused_before" ] || fail "something wrote to the read-only card during the check (the kernel's log says so)"
[ -e "$R/sys/block/$card" ] || refuse "the card was taken out during the check"

# 4c. Only a check asked for (Check card): what it found, then closed; the card is never made writable.
if [ -n "$check" ]; then
  problems=$fsck_rc
  files=$(counted)
  close_window
  if [ "$problems" = 0 ]; then
    say "checked, as asked: the card checks clean${need:+, but $need}"
    status checked "The card checks clean${need:+, but $need}."
  else
    say "checked, as asked: its check found problems (fsck.exfat -n exit code $problems)${need:+; and $need}"
    status checked "Its check found problems (fsck.exfat -n exit code $problems, see the notes)${need:+; and $need}."
  fi
  exit 0
fi

# The card's disk alone writable (after the read-only check only), or refused if its lock switch is on.
writable() {
  say "making $card writable"
  echo 0 > "$R/sys/block/$card/force_ro" 2>/dev/null || fail "could not make $card writable"
  sleep 1
  if [ "$(cat "$R/sys/block/$card/ro")" != 0 ]; then
    refuse "the card stays read-only: its lock switch is on (slide it up, away from LOCK)"
  fi
  for p in $parts; do
    [ "$(cat "$R/sys/block/$card/$p/ro")" = 0 ] || fail "$p stayed read-only after its disk was made writable"
  done
  only_the_card
}

# 4b. The repair, only when asked for and needed: fsck.exfat -y, then everything checked again read-only.
if [ -n "$need" ]; then
  status repairing "Repairing the card (fsck.exfat -y), as asked: $need"
  say "repairing the card, as asked: $need"
  repaired="$need"
  writable
  echo "--- fsck.exfat -y /dev/$dev (the repair)" >> "$S/sd-card-write-log.txt"
  fsck.exfat -y "$R/dev/$dev" >> "$S/sd-card-write-log.txt" 2>&1 < /dev/null
  rc=$?
  say "fsck.exfat -y: exit code $rc"
  setro
  [ -e "$R/sys/block/$card" ] || refuse "the card was taken out during the repair: check it before the next save"
  [ "$(cat "$R/sys/block/$card/ro")" = 1 ] || fail "$card could not be made read-only again after the repair"
  dd if="$R/dev/$dev" bs=512 count=1 2>/dev/null > "$SECTOR" ||
    refuse "the repair ran, but the card's first sector could not be read again; it stays read-only"
  left=$(marks)
  [ -z "$left" ] ||
    refuse "the repair ran (fsck.exfat -y exit code $rc, see the notes), but still: $left; it stays read-only"
  fsck_card "after the repair" ||
    refuse "the repair ran (fsck.exfat -y exit code $rc), but the card's check after it found problems (fsck.exfat -n, see the notes); it stays read-only"
  say "repaired: the mark is clear and the card checks clean"
fi

# 5. Writable: that disk alone, mounted privately, then shown as the whole card read-only and MPFree/
# writable.
writable
written_before=$(sectors_written)
mkdir -p -m 700 "$R$PRIV" && mkdir -p "$R$MNT" || fail "could not make the card's places in /run"
mounted=yes
mount -t exfat -o "rw,nosuid,nodev,noexec,noatime,dirsync,uid=0,gid=$APP_GID,fmask=0117,dmask=0007,iocharset=utf8,errors=remount-ro" \
  "$R/dev/$dev" "$R$PRIV" 2>> "$S/sd-card-write-log.txt" || fail "the card could not be mounted for writing"
grep -q "^/dev/$dev $PRIV exfat rw," "$R/proc/mounts" || fail "the card is not mounted writable at $PRIV"
if [ ! -d "$R$PRIV/MPFree" ]; then
  [ -e "$R$PRIV/MPFree" ] && fail "the card has a file called MPFree where MPFree's folder goes"
  mkdir "$R$PRIV/MPFree" || fail "could not make the MPFree folder on the card"
  say "made the MPFree folder on the card"
fi
# /run is a shared mount (systemd makes every mount shared), so each mount below is copied to the other
# mount namespaces (a service's own, made with PrivateMounts and the like), and a bind of a shared mount is a
# peer of it. Hence the order: the private mount is made read-only before the card is bound at $MNT, so
# every copy of $MNT is read-only from the start (a later remount changes this mount alone, never its
# copies), and it goes before anything is mounted inside $MNT, which would otherwise be copied inside the
# private mount too and hold it ("target is busy"). Every mount stays shared, so each unmount reaches the
# copies as well.
mount -o remount,bind,ro,nosuid,nodev,noexec,noatime "$R$PRIV" 2>> "$S/sd-card-write-log.txt" ||
  fail "could not make the card read-only at its private place before showing it"
mount --bind "$R$PRIV" "$R$MNT" 2>> "$S/sd-card-write-log.txt" &&
  mount -o remount,bind,ro,nosuid,nodev,noexec,noatime "$R$MNT" 2>> "$S/sd-card-write-log.txt" ||
  fail "could not show the card read-only at $MNT"
umount "$R$PRIV" 2>> "$S/sd-card-write-log.txt" || fail "could not take away the card's private mount"
rmdir "$R$PRIV" 2>/dev/null
mount --bind "$R$MPF" "$R$MPF" 2>> "$S/sd-card-write-log.txt" &&
  mount -o remount,bind,rw,nosuid,nodev,noexec,noatime "$R$MPF" 2>> "$S/sd-card-write-log.txt" ||
  fail "could not show the card's MPFree folder writable at $MPF"
grep -q "^/dev/$dev $MNT exfat ro," "$R/proc/mounts" || fail "the card is not read-only at $MNT"
grep -q "^/dev/$dev $MPF exfat rw," "$R/proc/mounts" || fail "the card's MPFree folder is not writable at $MPF"
[ "$(grep -c "^/dev/$dev " "$R/proc/mounts")" = 2 ] || fail "the card is mounted somewhere else too"
say "window open for writing: $card, $sectors sectors, exFAT on $dev, read-only at $MNT, writable at $MPF"
status open "The SD card is open: MPFree writes inside its MPFree folder only."

# 6. Open until asked to close, the asker stops, the card goes, or the system stops this.
why=''
beat=''
quiet=0
while [ -z "$why" ]; do
  if [ -e "$ASK/sd-card-write.close" ]; then
    rm -f "$ASK/sd-card-write.close"
    why=asked
  elif [ ! -e "$R/sys/block/$card" ]; then
    why=out
  else
    only_the_card
    if ! grep -q "^/dev/$dev $MPF exfat rw," "$R/proc/mounts"; then
      fail "the card's filesystem stopped writing (an error, see the kernel's log): check it on a computer"
    fi
    now=$(cat "$ALIVE" 2>/dev/null)
    if [ "$now" != "$beat" ]; then
      beat=$now
      quiet=0
    else
      quiet=$((quiet + 1))
    fi
    if [ "$quiet" -ge "$QUIET" ]; then
      why=quiet
    else
      sleep 1
    fi
  fi
done

# 7. Closed cleanly, then checked again.
trap '' TERM INT
status closing "Closing the SD card"
if [ "$why" = out ]; then
  say "the card was taken out while it was open for writing"
  gone=yes
  close_window
  status closed "The card was taken out while open for writing: check it on a computer before the next save."
  exit 0
fi
# Each step of the close is said in the kernel log, so its time can be set beside the sound card's (the fourth
# SD card round's re-run heard the sound stop for about 0.6 s at every close).
say "closing: sync, then the unmount"
unmount
say "closing: unmounted; the first sector and fsck.exfat -n next"
if gone_now; then
  close_window
  status closed "The card was taken out while it was being closed: check it on a computer before the next save."
  exit 0
fi
written=$(( ($(sectors_written) - written_before) / 2048 ))
setro
[ "$(cat "$R/sys/block/$card/ro")" = 1 ] || fail "$card could not be made read-only again"
problem=''
dd if="$R/dev/$dev" bs=512 count=1 2>/dev/null > "$SECTOR" || problem="its first sector could not be read again"
if [ -z "$problem" ]; then
  case "$(byte 106)" in
    *[2367]) problem="it is still marked in use after the unmount" ;;
    *[4567]) problem="its exFAT says a disk error was seen" ;;
  esac
fi
if [ -z "$problem" ]; then
  fsck_card "after writing" || problem="its check after writing found problems (fsck.exfat -n, see the notes)"
fi
say "closing: checked; the controller lets go next"
close_window
rm -f "$S/sd-card-write-counters-now.txt"
if [ -n "$problem" ]; then
  say "closed, but $problem"
  status failed "Closed after writing $written MiB, but $problem: check it on a computer."
  exit 1
fi
say "closed cleanly after writing $written MiB: the mark is clear and the card checks clean"
case $why in
  quiet) status closed "Closed: the writer stopped. $written MiB written; the card checks clean." ;;
  *) status closed "Closed cleanly: $written MiB written; the card checks clean." ;;
esac
exit 0
