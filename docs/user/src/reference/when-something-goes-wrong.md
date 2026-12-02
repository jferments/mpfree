<!--
status: changing
covers: rust/mpfree-status/src/kinds.rs rust/mpfree-app/src/status_screen.rs rust/mpfree-ui/src/status_page.rs rust/mpfree-stream/src/status.rs
checked: 2026-11-22 e7409223
-->

# When something goes wrong

MPFree keeps an eye on itself while you play. When something goes wrong, or is close to it, the **status chip** at the top right of the screen changes colour, and the **System status** page says what happened, what it means for your music and what to try. Nothing ever covers the screen while you play.

## The status chip

The status chip is the chip at the right end of the top bar, beside the folder. It always shows how much of the processor the sound uses and how much memory is in use, **CPU 24 %  RAM 38 %**, and it always keeps the same size, so the chips beside it never move.

| Colour | Means |
|---|---|
| **Green** | Everything is working. |
| **Yellow** | MPFree gave something up to keep playing, is near a limit, or something you use isn't working. Nothing is lost. |
| **Red** | You heard a fault, some work may not be saved, or part of MPFree isn't answering. |

A number past its line takes the colour too: RAM turns yellow over 70 % and red over 85 %, and CPU turns yellow while the sound is near its limit and red while the sound is dropping out. A plain number on a coloured chip means the colour comes from a problem on the System status page.

When a problem is over but you haven't looked at it yet, the chip keeps its colour as an outline (a ring) instead of a fill. Opening System status clears the ring.

The chip never shows the words of a problem. Tap it to see them.

## The System status page

Tap the status chip, or pick **System status** in Prefs, to open the page over the one you are on. Tap the chip again, press **MENU** or tap a tab to close it.

{{shot: system-status | System status: the sound dropped out three times just now (red), Juno-X isn't plugged in (yellow), and some voices were faded out 30 seconds ago.}}

- **The top line** says the worst problem happening now, in its colour, or **Everything is working**, with how many problems there are now and earlier. On its right are the CPU and RAM meters and, once MPFree has looked at the stick it records to, the stick's meter with how much space is free (yellow while the stick is nearly full), and the **Temp** meter with the MPC's temperature, filled towards the temperature at which it turns itself off (yellow while it is running hot).
- **The systems** are always listed on the left, all nine: Sound, Memory, Storage, Pads and buttons, MIDI and sync, Project, Screen, Plugins and The MPC. Each has a dot in its colour, a few plain words ("41 % used · 1.1 GB free", "Juno-X: not plugged in") and a count of its problems. The page opens on the worst one.
- **The picked system's problems** are on the right, worst and newest first. A problem happening now shows in full: what happened, what to try and, where MPFree can do it for you, a button. One that is over folds to a line with when it happened; tap it to open it. Each kind of problem has one card, with how many times and when ("3 times · last 12 s ago · first 4 min ago").
- **The tracks using the most**: under Sound's cards, after the sound's share of the CPU, the five tracks that took the most of it in the last moment, most first ("Track 3 · Drums: 12 %"). A track's share counts everything it plays: its kit's sounds, its own synth or plugin, its pads' synths and the effects on its channel and its pads' channels. A kit that no track plays, only the pads, is listed as "Kit 2 · pads only", and the effects on its own kit strip count to it. When the sound is near its limit or drops out, this says which track to play less of, or which effect to turn off. A track that played nothing isn't listed. The numbers are a close guess, measured every few moments: the pads' share is split between the kits by how much each kit is playing.
- **By part**: under the tracks, where the same share goes by part of MPFree: the pads, synths, the looper and line input, clips and the arp, mixing, and MPFree's own work (the screen, MIDI and the lights). They add up to about the sound's share. With no track listed (nothing playing), these come straight after the sound's share.
- **Audio MPFree made**: under Memory's numbers, the memory set aside for the audio MPFree makes from your recordings: the copies a clip or region on **Stretch** plays at the song's tempo ([audio tracks](../making-music/audio-tracks.md)), the sampler's **Warps**, and the looper's copies of loops playing at another tempo than they were recorded at ([looping](../making-music/looping.md)). The card says how much they use of the room they may have ("85 MB of 210 MB"), a bar of each one's share, a line for each with how many there are ("12 copies · 3 playing", "9 regions", "2 loops · 1 playing"), and what is being made now and whose ("2 jobs: Vocal, 1 pad", or "a loop"). Memory's line on the left adds "copies 85 MB" once there are some. **Clear copies** throws away every copy that isn't playing or about to play (a region at or just ahead of the playhead, a clip you cued, a pad its kit plays, a loop you hear); a muted loop's copy is made again when you hear it. Each is made again when it's next needed, no recording is lost, and it isn't an UNDO step; the line at the bottom of the screen says how many went. Use it after trying a song at several tempos, when copies for tempos you left still hold memory.
- **Storage's numbers**: under Storage's cards, where takes record; **Recording room**, how long the tracks armed now can record on that drive, and how many seconds each could record into memory if the drive stopped taking them; **Using the card now**, the tracks recording on the SD card or playing a take from a file on it; then the drive's free space and size. If the SD card came out mid-take, they also say which tracks have a take waiting for its part from it.
- **Now | This session**, at the top right, shows only what is happening now, or everything since MPFree started.
- **Save a report**, at the bottom right, saves a plain text file about this session on the stick: every problem with when and how often, the page's numbers, which MPFree and which MPC, and the last status lines. The line at the bottom of the screen says where it went (`files/reports/`, named by the date and time). Send it with a bug report. It never holds serial numbers, network addresses, or the names of your projects, samples, tracks or takes (the tracks using the most are listed by number, "track 3"); a MIDI device keeps its name, since that is often the point.

Tap a system to pick it. The data wheel, or **–** and **+**, step through the systems, and pressing the wheel opens the next folded card. A card's button only ever does what it says.

{{shot: system-status-good | System status with nothing wrong.}}

{{shot: system-status-memory | Memory picked: the audio MPFree made, 85 MB of its room, the audio tracks' tempo copies, the sampler's Warps, and what is being made now, with Clear copies.}}

## On the hint line

When a red problem starts, its title shows briefly on the hint line at the bottom of the screen, in red: "The sound dropped out. Tap the status chip to see why." The same problem shows there again only after a minute, so it never fills the hint line while you play. After a crash the hint line says, in red, which project wasn't opened instead. Yellow problems never go on the hint line.

{{shot: status-red-hint | The sound dropped out: the status chip turns red and the hint line says so for a few seconds.}}

## What each problem means

Each problem below starts with its colour. A **Note** is listed on the System status page so you know it happened, but it never changes the chip's colour.

### The sound dropped out

**Red.** MPFree couldn't finish the sound in time, so you heard a short gap. **Try:** play fewer sounds at once, or turn off an effect you don't need.

It also shows when the MPC's sound stopped for a moment by itself. That happens for about half a second each time MPFree closes the SD card, with **Eject card** or **Check card**, so eject the card when a gap won't matter.

### Part of the sound was skipped

**Red.** One of the MPC's cores was late with its part of the sound, so that part was left out for a moment. **Try:** play fewer sounds at once, or turn off an effect you don't need.

### Some notes didn't play

**Red.** More notes came in at once than the sound could take, so some of them didn't play. **Try:** play fewer notes at once, or slow down a busy arp or Note Repeat.

### A note may be stuck on

**Red.** The end of a note got lost, so a sound may keep playing after you let go. **Try:** press **Silence all notes** on its card (the same as pressing **STOP** twice). If it happens again, it is a bug: please report it.

### Some voices were faded out

**Yellow.** The sound was close to running late, so MPFree faded out a few quiet voices to keep playing. **Try:** play fewer voices at once, or give the pads a shorter release.

### Grains thinned

**Yellow.** The grain pads wanted more grains at once than the sampler plays, so the oldest held pads thinned or went quiet. **Try:** hold fewer grain pads at once, or shorten their grains.

### The sound is near its limit

**Yellow.** The MPC has little time to spare making the sound. If it gets any busier you may hear gaps. **Try:** play fewer sounds at once, or turn off an effect you don't need.

### The MPC ran out of memory

**Red.** Memory ran out, so the MPC stopped part of MPFree to free some: a plugin, or MPFree itself, which then started again safely. A sound it was making stopped. **Try:** save your project, then remove samples, kits and plugins you don't use. MPFree reads this from the MPC's own log, so when MPFree had to start again, it still says why.

### Memory is running low

**Yellow.** Little memory is left for sounds, so the next sample or kit may not load. **Try:** remove samples you don't use, or save and start a smaller project.

### Something didn't load: not enough memory

**Yellow.** A sample or kit was too big for the memory left, so it wasn't loaded. **Try:** remove samples you don't use, then load it again.

### MPFree can't write to the stick

**Red.** The stick's space for your music is gone or can only be read, so nothing new can be saved or recorded. **Try:** turn the MPC off, check the stick is in firmly, and turn it on again. If it happens again, the stick may be failing.

### MPFree can't write to the SD card

**Red.** The SD card that audio track takes record onto stopped taking them (it came out, or the system closed it), so takes since then are only in memory. **Try:** save the project now: it goes to the stick with every take. Then put the card back in.

### Recording stopped when the SD card came out

**Red.** The SD card came out while audio track takes were recording on it, and the USB stick couldn't take them over: it was full or out too. What was recorded is kept: each take's first part is still on the card. **Try:** put the card back in, or make room on the stick, then record again.

### A recording isn't being saved

**Red.** The stick isn't taking a take: it may be full, out or failing. The take is kept in memory and MPFree keeps trying, but if the power goes now, everything since it was last saved is lost. **Try:** keep the MPC on, and check the stick is in and has room. The take is saved as soon as the stick works again.

### A recording stopped by itself

**Red.** The stick fell so far behind that the memory kept for a take filled up, so recording stopped there. Everything recorded up to then is kept. **Try:** record fewer tracks at once, or use a faster stick. Check the stick is in and has room.

### The SD card came out while it was playing

**Red.** Sounds were playing from the SD card when it came out, so they stopped. **Try:** put the card back in, then start them again.

### Part of a sound went quiet

**Red.** The stick or SD card didn't keep up with a sound playing from it, so part of the sound played as silence. **Try:** play fewer audio tracks or long samples at once. If it keeps happening, try a faster stick or card.

### The stick had a read or write error

**Red.** The MPC couldn't read or write part of the stick, so something being saved, recorded or played from it may be missing. **Try:** save again and check it opens. If it keeps happening, copy your music off the stick and use another one.

### The stick's files have an error

**Red.** The MPC found a mistake in how the stick keeps its files, so a file on it may be damaged or missing. **Try:** save your project under a new name, then copy your music off the stick on a computer and check the stick there.

### The SD card had read and write errors

**Red.** The MPC couldn't read or write part of the SD card while it was open, so something on it may be missing. MPFree opens the card read only from then on: it reads it, but records takes and saves projects on the USB stick until the card is checked. System status's **Storage** says so ("Takes recorded on: USB stick, until the card is checked"). **Try:** save the project to the USB stick, then check the card: **Check card** on Storage (or at the SD card in the browser) looks at it without changing anything, and a card that checks clean is used for saving again. See [Checking and repairing the card](../making-music/saving.md#checking-and-repairing-the-card). Errors logged as a card comes out, or as MPFree closes it, aren't counted.

### The SD card's files have an error

**Red.** The MPC found a mistake in how the SD card keeps its files while it was open, so a file on it may be damaged or missing. As with read and write errors, MPFree opens the card read only until it is checked. **Try:** save the project to the USB stick, then check the card with **Check card**; if the check finds problems, **Repair…** offers the MPC's own repair.

### Saving didn't work

**Red.** MPFree couldn't write to the stick, so your latest changes aren't saved. **Try:** check the stick is in and has room, then save again.

### A recording may stop soon

**Yellow.** The stick is falling behind, and the memory kept for a take is nearly full. If it fills, recording stops there and what was recorded is kept. **Try:** stop any recording you don't need, or record fewer tracks at once.

### A recording is slow to save

**Yellow.** The stick is slow, so the newest part of a take has waited longer than usual to be saved. Saving still works; only a power cut now would lose that part. **Try:** record fewer tracks at once, or use a faster stick.

### Too much is playing from the stick or card

**Yellow.** More is playing from the stick or SD card than MPFree can safely read ahead, so a slow moment there could make a sound go quiet. **Try:** play fewer audio tracks or long samples at once.

### The SD card came out

**Yellow.** The SD card came out while audio track takes were recording on it. What each take saved there is still on the card, and recording carries on on the USB stick, so nothing is lost. **Try:** put the same card back in: MPFree joins each take's two parts into one take on the USB stick, and nothing is written to the card for it (the card's spare copy of each first part is removed from its hidden work folder later, once the card is open for recording). Until then, each take plays silence where its first part is. System status's **Storage** lists the takes waiting for their part.

### The stick is nearly full

**Yellow.** Less than 1 GB, or less than 10 minutes of recording, is left on the stick. **Try:** remove takes, samples or projects you don't need, or copy them to a computer.

### The SD card is nearly full

**Yellow.** Less than 1 GB, or less than 10 minutes of recording, is left on the SD card that takes record onto. **Try:** remove takes you don't need from the card's **MPFree** folder, or put in a card with more room.

### More tracks are armed than the SD card kept up with

**Yellow.** Takes record on the SD card, and more tracks are armed than the card kept up with when it was tested (System status's **Storage** says how many it kept up with). With more, a take may fall behind and stop. It goes once fewer are armed. **Try:** arm fewer tracks, or eject the card so takes record on the USB stick. See [Testing the card](../making-music/saving.md#testing-the-card).

### A take didn't read back as it was recorded

**Yellow.** MPFree read a finished take back from the stick, and part of it isn't what was recorded. The take is kept so you can listen and decide. **Try:** listen to the take and record it again if it sounds wrong. If it happens again, the stick may be failing.

### A take was finished after a power cut

**Note.** A take was cut off when the power went or MPFree stopped, so MPFree finished it at this start, up to the last moment it had saved. **Try:** listen to its end: if the power went while it was recording, the last few seconds may be missing.

### The pads aren't making sound

**Red.** MPFree's sound stopped answering, so the pads and buttons can't play anything. **Try:** wait a few seconds. If it doesn't come back, restart MPFree.

### The pads started without Akai's setup

**Yellow.** The MPC's pads didn't answer MPFree's setup in time when it started, so MPFree plays without it. The pads and buttons still play. **Try:** keep playing. If a pad, button or knob doesn't answer, restart MPFree.

### The touchscreen stopped answering

**Yellow.** MPFree stopped getting touches from the screen. The pads, buttons, knobs and wheel still work. **Try:** use the buttons and the wheel for now. Restarting MPFree brings touch back.

### A MIDI device isn't plugged in

**Yellow.** The project uses a MIDI device that isn't connected, so nothing is sent to it or heard from it. Its card and its system's line name the device. **Try:** plug it in, or pick another port where the project uses it. The problem ends by itself once the device is back.

### The clock MPFree follows stopped

**Yellow.** The device MPFree takes its tempo from (**Tempo from**, in the mixer's I/O view under **Sync**) stopped sending its clock while it played, so MPFree plays on by itself at the last tempo. **Try:** check that the device is still playing and its cable is in, or set **Tempo from** to **MPFree**. The problem ends by itself when the clock comes back or the device sends Stop. See [Staying in time with other gear](../making-music/midi-and-cv.md#staying-in-time-with-other-gear).

### The project opened with parts missing

**Yellow.** Some samples or parts couldn't be found, so they were left out. It saves as a new project, so the original stays as it was. **Try:** press **Show what's missing**, which opens the browser with the missing parts named on its status line, then find or replace them.

### MPFree restarted after a crash

**Red.** MPFree stopped unexpectedly and started again with a new project, so a project that crashes it can't do it again at every start. The hint line says so in red for a few seconds, naming the project that wasn't opened and, if you had unsaved work, where it was put. **Try:** press **Open the last project** to carry on. If you haven't changed the new project, it opens straight away; if you have, the browser opens, so you can save your changes before opening it. If it crashes again, please report it.

### The screen is drawing without the GPU

**Yellow.** The graphics chip didn't start, so the screen is drawn the slow way and may feel less smooth. **Try:** restart MPFree. If it keeps happening, please report it.

### A theme file was left out

**Yellow.** One of the theme files in the themes folder couldn't be used, so **Prefs > Appearance** doesn't offer it. **Try:** open **Prefs > Appearance** to see which file and why, then fix it or take it out of the folder. See [Making your own theme](making-a-theme.md).

### A theme file has mistakes

**Yellow.** Some lines of a theme file couldn't be used, so those colours come from the theme it starts from. **Try:** pick that theme in **Prefs > Appearance** to see the lines, then fix them in the file.

### Your theme couldn't be used

**Yellow.** The theme you picked couldn't be found or read when MPFree started, so the Default theme is showing. **Try:** pick a theme again in **Prefs > Appearance**.

### Some pop-up colours were changed so they read

**Yellow.** The theme's colours didn't read over a plugin's own screen, so MPFree changed the colours of its pop-ups there. **Try:** pick another theme, or give this one more difference between its words and its panels.

### A plugin stopped

**Red.** A plugin crashed, so its sound stopped for a moment. MPFree starts it again where it was. After four crashes in a minute it stays off: an effect then lets the sound through, and an instrument is silent. **Try:** save your project. If it keeps happening, take the plugin out and add it again, or use another one. See [Plugins](../making-music/effects.md#plugins) for how plugins run apart from the rest of MPFree.

### The MPC is running hot

**Yellow.** The MPC is hotter than it gets even with all its cores busy, so it may slow its processor to cool down, and then the sound has less room before it runs late. **Try:** keep it out of the sun and away from heat, with room around it, and play fewer effects and instruments at once until it cools. The **Temp** meter at the top of System status shows how hot it is; the problem ends once it has cooled a few degrees.

### The MPC slowed its processor

**Yellow.** The MPC turned its processor's top speed down, usually to cool down, so the sound has less room before it runs late. **Try:** let it cool: keep it out of the sun and away from heat, and play fewer effects and instruments at once for now. It ends by itself when the speed comes back. **The MPC**'s numbers on System status say how far the top speed came down.

### The sound is running on fewer cores

**Yellow.** MPFree couldn't give the sound all the cores it asked for, so it has less room before it runs late. **Try:** restart MPFree. If it keeps happening, please report it.
