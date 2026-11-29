<!--
status: changing
covers: rust/mpfree-store rust/mpfree-library rust/mpfree-browser-ui rust/mpfree-app/src/app/saved.rs rust/mpfree-app/src/project.rs rust/mpfree-app/src/app/arp/part.rs
checked: 2026-11-22 f8d9d6fe
-->

# Saving your work

MPFree keeps everything you save on its own USB stick, and can keep projects, sounds and takes on the SD card too, in the card's own **MPFree** folder. The MPC's internal storage is never written, and nothing else on the card changes, so the factory software and your MPC projects are exactly as you left them.

To save the song you're working on, press **SHIFT + BROWSE** on any page. The rest of this chapter says what is kept where, and how to open, name and go back to your projects.

## Your song, and your setup

MPFree keeps two kinds of things, and keeps them apart:

- **The song's**, in its project: everything that makes the music sound the way it does. They change when you open another project, and go back to their defaults with New project.
- **Yours**, in Prefs: how you like to play, your MPC and what is plugged into it. They stay the same whichever project is open, and New project leaves them alone.

A good test: if you sent the project to a friend with another MPC, would they want it? Then it is the song's. If it is about your hands, your MPC or your desk, it is yours.

## What MPFree keeps for you

These are saved on the stick as soon as you change them, and are back the next time MPFree starts, whatever project you open:

| What | Where you set it |
|---|---|
| Your Prefs: pad velocity curve, how Latch keeps pads and whether the sustain pedal latches, Quick advance, the audio buffer, the loop memory, developer tools, the theme, what opens at start, how exports play, screen pad velocity | [Prefs](../reference/prefs.md) |
| The metronome on or off, and its level | **SHIFT + PLAY START**, or the Play page's options (**MENU**) |
| The Looper's level, and the line input's latency once you have set it by hand | The Looper tab's options (see [Recording loops](looping.md)) |
| Whether the Sequencer's Steps view shows the timing strip | The Sequencer's or the Play page's options (**MENU**) |
| The buttons MPFree has learned | Prefs > Map controls, or the button guide |
| Each MIDI port's input (Plays tracks, Learn only or Both), what it ignores, its gear's delay, its clock's nudge and its device profile | The mixer's I/O view, MIDI section and the port's page (see [MIDI, sync and CV](midi-and-cv.md)) |
| Arpeggiator patterns you save, and your own scales | The pattern workspace's **Save** (see [Note Repeat, Latch and the arpeggiator](note-repeat-and-arp.md#the-pattern-workspace)) |
| Recent and Favourites in the browser | The browser |

Two things are never kept, for safety: the line input is off every time MPFree starts (so a noisy input you forgot about is never suddenly loud, and the Looper records the pads until you turn it on), and the **Level** (the master volume) never comes from a project.

Saving is safe to interrupt. Each file is written whole to the side and only then swapped in, so if the power goes off in the middle of a save, the previous version is still there.

## Projects

A **project** is one song: everything you need to pick it up again where you left it.

| Kept in a project |
|---|
| The tempo and the swing |
| The clips and the song on Arrange, with their scenes |
| The kits, with every sound on their pads and each pad's settings |
| The synth sounds, and the Synth tab's options: the engine on the pads, the scale and its root, each pad bank's layout, In key rows, and the song's tuning with its root and A4, and each instrument's own |
| Each track's own instrument (Poly, FM, a plugin synth...), with its sound or the plugin's settings |
| Which kit, or the synth, each other track plays |
| Each track's arpeggiator: its mode, rate (the rate Note Repeat plays at too), order, octaves, gate, swing, scale and the other options, and its pattern with your edits |
| The mixer: each strip's level, pan, sends and mutes, the effects and their settings (plugins' too), and the macros |
| The Looper's loops, with each layer's mix |
| The audio tracks on the Song view: every take, the regions comped from them, and each track's input, monitor, level, pan, mute and solo |
| The MIDI, sync and CV setup: what each track plays on, where the tempo comes from, clock out, the CV outputs and the controls you learned |

Latch isn't kept: it is how you play, not part of the song, so every arp lets go when a project opens. The pads stay on the bank and octave you were playing.

The **Level** (the master volume) is never taken from a project: it stays where you set it, so opening a project can't suddenly be loud.

### Saving

Press **SHIFT + BROWSE** on any page to save. The loops and the audio tracks keep playing while they are saved; if a loop or an audio track is recording, the save waits until it stops. The first save needs no typing: the project is named after the date and time (Project 2026-11-13 21.04), and you can rename it in the browser later. With an SD card in that MPFree can save to, it goes on the card ([Projects on the card](#projects-on-the-card)). After that, SHIFT + BROWSE saves over the same project, unless the project opened with something left out (see [Opening a project](#opening-a-project)). Right after you open a project, a save waits until its kits, loops and audio tracks have come in.

In the browser's **Projects** place you also have:

- **Save**, the same as SHIFT + BROWSE;
- **Save as**, which asks for a name and saves the work as a new project (with the SD card in, it asks which drive too: see [Projects on the card](#projects-on-the-card));
- **Export**, which makes a mixdown, stems and a MIDI file of the song (see [Exporting your music](exporting.md)).

Each project also carries a hidden id that stays with it when you rename it, so a set list will find the song wherever it is. **Save as** gives the new project an id of its own. If you copy a project's folder on a computer, the copy still carries the original's id at first; the first time you save the copy, MPFree tells them apart and says so: *Saved Night drive copy. It was a copy of Night drive, so from now on it counts as a song of its own*. The original keeps its id.

A save is all or nothing. The project's new files are written to the side first and only then swapped in, so if the power goes off during a save, the project opens as it was at the save before. A save that can't finish (a full stick, say) says so and leaves the last save as it was.

Each save also carries a check of its own files. If a project's last save doesn't check when you open it (an SD card pulled, or the power cut, while it was being written), MPFree doesn't open it: the save before opens instead, and a sheet says so, with when each was made. **OK** closes the sheet; **Earlier saves** lists the project's saves, the one that didn't check first. Nothing is deleted, and your next save carries on from the save that opened, keeping the one that didn't check as an earlier save. To open the last save as it is anyway, pick it in Earlier saves: the status line says some of it may be missing or wrong.

For a project on the SD card, MPFree also keeps a copy of each save's small files (not its sounds) on the USB stick. If the save on the card doesn't check, that copy opens when it is newer than the card's earlier saves, and the sheet says it came from the USB stick; your next save puts it back on the card.

The last ten saves of each project are kept. Pick a project and press **Earlier saves** to see them by when they were saved, and open one to go back. Saving it then makes it the newest, and nothing is lost.

Audio track takes you no longer use, in the song or in any of those ten earlier saves, go to the **Trash** when you save, so they stop taking room in the project, and the status line says how many (*Saved Night drive, and moved 2 takes it no longer uses to the Trash*). A take you erased stays as long as Undo or an earlier save can bring it back. Put one back from the Trash if you want it; emptying the Trash frees the space.

### Autosave

While you have changes you haven't saved, MPFree saves them every 2 minutes into a project of its own, **Autosave** in the Projects place, even while it plays. It never saves over your project: your project changes only when you save it, and your work still counts as unsaved. Autosave keeps only its latest copy, with no earlier saves, and nothing on the screen changes when it saves. If you have a project of your own called Autosave, it uses Autosave 2 instead.

A short press of the power button asks whether to save before the MPC switches off (see [Switching off and restarting](../getting-started/before-you-start.md#switching-off-and-restarting)). If MPFree stops while you have unsaved changes (a crash, or the MPC switched off by holding the power button), the next start keeps what autosave had as a project of its own, named after when it was autosaved (Unsaved 2026-11-14 21.04), and for a few seconds the hint line at the bottom of the screen says where it is (the Events log keeps it). Open it from **BROWSE** like any project: it opens as unsaved work, and **SHIFT + BROWSE** saves it as a new project. Delete it in the browser once you don't need it. The changes from the last 2 minutes or so before the stop may be missing, so save often all the same.

### Opening a project

Press **BROWSE**, pick **Projects** on the left, pick a project and push the data wheel (or tap it again). Playback stops, and the project's clips, kits, synth sounds, tracks' instruments and mixer come in together. A plugin the project used that isn't in `files/plugins/` on this stick is left out, and the Events log names its file so you can put it back: a missing plugin effect leaves its strip without it, and a track whose plugin synth is missing plays the kit. The loops you had fade out, and the project's loops come in a moment later, in their cells on its audio tracks, waiting for a launch as the clips do. A project saved before loops had cells opens with each loop finding a cell as a newly recorded loop does, on an audio track (see [Loops on audio tracks](looping.md#loops-on-audio-tracks)). A project saved with **Loop tracks** (an older MPFree's columns for loops) can't be opened here: the screen says so, and nothing else changes. The same goes for the audio tracks: a recording ends, and the project's takes come in a moment later. If the project's takes don't all fit in **Audio track memory** ([Prefs](../reference/prefs.md)), the Events log says which were left out. Once all of it is in, the Events log says how long the open took and where the time went, and how much memory MPFree uses now: for example *Night Market opened in 2.41 s: read in 0.05 s, built in 0.62 s (2 plugins started in 0.40 s), in the audio loop at 0.67 s, kits at 2.36 s; 42 sound files (38.1 MB) read in 0.90 s; memory 212 MB in use (peak 236 MB), 1480 MB free*. A song that opens slowly shows which part to look at: a plugin, a big kit, or the stick.

**A project that can't open whole asks first.** Before anything changes, MPFree checks that every file the project needs is there and unharmed, and that it can make everything in it. If not, the project you have open stays as it is and the browser asks, for example *Night drive can't open whole: a file it needs is missing. Open what reads?* **Cancel** changes nothing. **Open what reads** opens everything else; what was left out is listed in the Events log, and saving then goes into a new project beside it (below). When the project is opened at start (Prefs > At start), nobody is asked: it doesn't open, and the screen says why. A project saved by an older MPFree, and not saved since, isn't checked first (its files have no list yet): the browser says so, and saving it once makes the list. Two things can only be found as the project opens, because they depend on how much memory is free: takes that don't fit in Audio track memory and kit sounds the sampler has no room for. Those are said as it opens, and the save goes beside it too.

**A project that opened with something left out is never saved over.** If anything of the project couldn't come in (a plugin that isn't on this stick, a sound, take or loop whose file is missing, a take that doesn't fit in Audio track memory), saving over it would leave that out, and only an earlier save would still have it. So **SHIFT + BROWSE** (or Save, or saving before switching off) saves your work into a new project beside it, named like it with a number (Night drive 2), and says why, for example *Saving as Night drive 2: Night drive opened without the effect clap:org.example.reverb on Master, so it stays as it was*. Night drive keeps everything it had, ready for when the plugin or file is back; you go on working in Night drive 2, and later saves go there. To save over the original anyway, use **Save as** and type its name (Save as offers the new name first).

If MPFree can't read the whole project (it was saved by a newer version of MPFree, or one of its files is damaged), it doesn't open it at all: the project you had open stays exactly as it was, still saved where it was, and the screen says why, for example *Didn't open Song: it was saved by a newer MPFree (project format 5; this one opens up to 4). Update MPFree to open it. The project you had open is unchanged*. MPFree is early in its development, so it doesn't open projects saved by an older MPFree either, and doesn't convert them: *Didn't open Song: it was saved by an older MPFree, which this one doesn't open (project format 3; this one opens 4). The project you had open is unchanged*. Once a project has an audio track in its track list, or a [free loop](looping.md#free-loops), an older MPFree won't open it. If you open projects one after another faster than MPFree can put them in (a few milliseconds apart), the third waits: *the last two projects are still going in; try again in a moment*.

### Starting a new project

**New project**, at the bottom of the browser's left column under Trash (it is there whichever place the browser shows), starts again from nothing: an empty song with 8 tracks, every track on the kit, no loops, no audio tracks, the factory kits, every arp at its default, the MIDI, sync and CV settings at their defaults, the synth sounds and mixer as they are when MPFree starts, and the synth pads chromatic in C, tuned to A4 = 440 Hz. Your Prefs and the other things MPFree keeps for you stay as they are. Nothing is saved until you save, and the first save names a new project.

If you have changed anything since you last saved or opened, opening a project or New project asks first, so you never lose work by accident. Playing the pads, changing page or the Level doesn't count as a change.

### At start

MPFree opens the project you last saved or opened: once the sound is going, it opens as if you had opened it from the browser. If it has been deleted since, the Events log says so and you start with a new, empty project. To always start with a new project instead, set **At start** in [Prefs](../reference/prefs.md) to **New project**.

**After a crash**, MPFree starts again by itself a few seconds later, and this time it opens nothing: the new, empty project stays even if At start says **Last project**, and for a few seconds the hint line at the bottom of the screen says which project wasn't opened, and where your unsaved work is if autosave had any (the Events log keeps it). Open it from **BROWSE** when you're ready. This way a project that makes MPFree crash as it opens can't do it again at every start. Switching the MPC off and on starts as usual.

## The browser

{{shot: browser | The browser in Projects, with Night drive picked: its tempo and when it was saved on the right, with Earlier saves.}}

**BROWSE** opens the browser over the page you are on, and pressing it again goes back to that page. The folder at the right end of the top bar does the same, and the Pads tab's **Browse for** opens it to find a sound for the pad picked. It is a full file manager for MPFree's stick:

- **Places** on the left: Projects, Sets, Samples, Kits, Instruments, Patterns and Recordings, plus Recent, Favourites, the Trash, Factory (read-only kits) and the **SD card** in the MPC's slot (MPFree changes only its own folder there: see [The SD card](#the-sd-card)). **Sets** holds your set lists (see [Set lists](set-lists.md)). **Plugins** finds and installs MPC plugins (see [Getting plugins](plugins.md)).
- **The list** in the middle, folders first, in natural order (Kick 2 before Kick 10), with filters for audio, projects and kits. Each row has a **star** at its right end: tap it to add the item to Favourites, and again to take it out.
- **The selected item** on the right: a sound's length and waveform, a project's tempo and when it was saved, and buttons to Load (for a sound, **Load on A5**: the pad picked), Next pad hit, Audition, Rename, Copy, Cut and Delete. Under a sound, the kit's pads show what each pad holds; a finger on one picks it and plays it (see [Finding sounds](pads.md#finding-sounds-browse-for)).

**Opening things.** Tap a folder to open it. Tap anything else to pick it (a sound plays once), and tap it again to open it (a project) or load it (a sound, a kit, a preset, a MIDI file). Pushing the data wheel does the same as that second tap.

**MIDI files.** A `.mid` file loads as clips, from the armed track on: see [Bringing in a MIDI file](clips.md#bringing-in-a-midi-file). The MIDI file an export makes (in Recordings) loads back the same way.

**Kits.** A kit is kept as a folder with its sounds and a `kit.txt` file listing every pad and its settings, so it reads on any computer. Kits show with a green icon wherever they are. Loading one (its button names the selected track: **Load on Drums**) puts it in place of the kit the pads play (or in a new kit for the selected track, when other tracks play that kit); **New track with this kit** puts it on a new track of its own instead. **+** opens it to show its sounds. **Save kit** at the top of the **Kits** place saves the kit the pads play there, named after it. MPFree's own drum kits and its free kits of recorded drums ([Sampling](sampling.md)) are in **Kits > MPFree**.

A folder with thousands of sounds lists straight away; the sizes fill in a moment later.

Moving onto a sound plays it once, so you can audition as you scroll. Delete always asks first and moves things to the Trash, which you empty yourself (that asks again).

**Load on A5** puts a sound on the pad picked, named on the button: hit another pad and the button follows it. **Next pad hit** puts it on the next pad you hit. WAV, AIFF and FLAC files load, mono or stereo, at 8 to 192 kHz, whatever their name says. A file that was cut short, by a recorder that lost power say, loads the part it has. A FLAC file with a damaged part doesn't load at all, rather than play it as noise. A pad you exported from the Sample tab loads with its settings: load its sound, and the settings file beside it brings back its trim, loop, layers and slices (see [Library: saving the pad and its slices](sampling.md#library-saving-the-pad-and-its-slices)).

The data wheel moves through the list and its push opens or loads; the other buttons are in [Buttons and controls](../reference/controls.md#the-browser).

### The SD card

{{shot: browser-sd-card | The SD card place: an exFAT card's folders and a sound, read only, with Copy to put it in the library.}}

**SD card** in the places shows the card in the MPC's slot. MPFree changes only one folder on it, its own **MPFree** folder, so everything else on the card (your MPC software's projects, sample packs) stays exactly as it is. (Audio track takes can record on the card too, in that folder: see [Recording on the card](#recording-on-the-card).) Tap **SD card** and it opens in a few seconds; the top of the list says what the card is, such as **SD card · exFAT, 63.9 GB · saves go in MPFree**. MPFree reads FAT32 and exFAT cards. A card it can't save to (a FAT32 card, one with its lock switch on, or one that wasn't safely removed last time) opens **read only**, and the top of the list says so: then nothing on it changes at all.

Sounds on the card play, load and go on pads as anywhere else. To keep one in your library, pick it, tap **Copy**, then go to a place such as Samples and tap **Paste**. Rows on the card have no star.

**In the card's MPFree folder.** Open **MPFree** on the card and it works like a place of your library: **Paste** puts what you copied or cut there (from your library or from elsewhere on the card), **New folder** makes a folder, and a sound or folder there has **Rename**, **Copy**, **Cut** and **Delete**. The line under the list says where a paste went, such as **Pasted “Kick 03.wav” into the card's MPFree / Samples**. The card has no Trash, so **Delete** (or **ERASE**) there asks first and then deletes for good: copy a thing to your library first if you want to keep it on the USB stick. Cut and Paste between the card and the stick copies the thing whole, then removes the original (into the Trash, from the stick), so a power cut in the middle leaves it in one place or both, never neither. The **MPFree** folder itself stays as it is.

{{shot: browser-sd-card-saving | The card's MPFree folder, open for saving: Paste and New folder at the top, and a sound copied from the card's Breaks folder pasted into MPFree / Samples.}}

**Elsewhere on the card**, the top of the list says **look, load, copy**: **Rename**, **Cut** and **Delete** show faint, and a tap on one says that only the card's MPFree folder can be changed. Copy a thing to put it in your library or in MPFree.

If the card wasn't put away cleanly last time, it still opens to read, but MPFree won't record or save on it until it's checked: see [Checking and repairing the card](#checking-and-repairing-the-card). The card keeps that mark until a check and repair clears it, so it may be from long ago.

With no card in the slot, the place says so: put one in and tap **SD card** again. The card is put away 30 seconds after you close the browser, and opens again when you come back to it.

#### Projects on the card

With an SD card in that MPFree can save to, projects go to the card: the first save of a new project (**SHIFT + BROWSE**) puts it in the card's **MPFree / Projects**, and the status line says **Saved … on the SD card**. **Save as** asks where under the name, with each drive's free room: **Save to** the **SD card** (picked first) or the **USB stick**. The whole project goes to the drive you pick, its sounds and takes too, so that drive alone can open it, and the last key says where (**Save on the SD card**). Press **BROWSE** to cancel.

{{shot: browser-save-as-card | Save as with the SD card in: the name, then Save to, the SD card picked over the USB stick, each with its room, and Save on the SD card.}}

While the card is in, **Projects** lists the projects on it beside the stick's: they are in the card's **MPFree / Projects** folder, each says **SD card** beside it, and the stick's say **USB stick**. A line under the list says so. Push the data wheel on one and it opens as a project on the stick does; **SHIFT + BROWSE** then saves it back where it came from, whole on the card, with its sounds, its takes and its last ten saves.

{{shot: browser-projects-card | Projects with the SD card in: the stick's projects and Tape loops from the card, with the line under the list saying where the card's projects are.}}

A project on the card has **Earlier saves**, **Rename**, **Copy to the stick** (a copy of it, whole, in the stick's Projects) and **Delete**. The card has no Trash, so Delete asks first and then deletes it for good: copy it to the stick first if you want to keep it. On a card that opened read only, its projects still list and open, with **Earlier saves** and **Copy to the stick**, and nothing on the card changes.

If you save a project that is on the card while the card is out, or open read only, MPFree asks first: **“Night drive” is on the SD card, which is out**. **Cancel** saves nothing: put the same card back in and save again. **Save on the USB stick** saves it in the stick's Projects instead, and from then on that is the project you work on; the card's copy stays as it was. A take whose file is on the card can't be copied while the card is out, so the sheet says how many there are: on the stick they're silent until the same card is back, and the next save copies them in. If MPFree is turned off before then, the stick's copy opens without those takes, and the card's copy still has them. Turn the wheel (or press **-** or **+**) to pick a button, push it to choose, or press **BROWSE** to cancel.

#### Recording on the card

With an exFAT card in the slot that checks clean, audio track takes record on the card instead of on the stick, so a long session has the card's room. MPFree opens the card for this by itself a few seconds after it starts (or when you open **SD card** in the browser), and keeps it open while takes are on it. It writes only inside the card's own **MPFree** folder: each take goes into `MPFree/.work/audiotracks` as you record, and takes left there by a run that was cut off (the power went off) are put in the card's `MPFree/Recordings` the next time. A project keeps its own copy of every take, on the drive it is saved to: a new project saves to the card too (see [Projects on the card](#projects-on-the-card)), and a project on the stick saves there with its takes copied in. A FAT32 card, or one that wasn't put away cleanly last time, stays read only, and takes record on the stick as before (until [Check card and a repair](#checking-and-repairing-the-card) clear it). **System status** > **Storage** says where takes record now, and how long you can record at the tracks armed.

If the card comes out while a take records on it, the take carries on recording on the USB stick, and System status says **The SD card came out**. What the take recorded before is still on the card, and plays as silence until the card is back. Put the same card back in and MPFree joins the take's two parts into one take on the USB stick, without writing anything to the card; then save the project to keep it whole. The card's copy of the first part isn't needed after that, so MPFree removes it from the card's hidden work folder once the card is open for recording again (a card that came out while it was in use opens read only until it is checked, and nothing on it changes meanwhile). It never shows up in the card's **Recordings** as a second, cut-off take. To take the card out on purpose, use **Eject card**.

#### Checking and repairing the card

Akai's system marks the card "in use" whenever it has had it, and so does a card that came out while it was open or when the power went. MPFree opens a marked card read only: you can look, load and copy from it, but takes record on the USB stick and nothing is saved on it. At the top of **SD card**, a line under the list says why, and **Check card** is beside **Eject card**. With nothing picked, the right-hand column says what kept it read only and when it was last checked.

{{shot: browser-sd-card-check | A card that wasn't put away cleanly: read only, the line under the list saying why, Check card beside Eject card, and the card's own column.}}

Tap **Check card**. MPFree closes the card, reads it all the way through without changing anything (about a minute, longer for a very full card), and opens it again; the place says **SD card · checking** meanwhile. A sheet then says what the check found: whether the card's folders and files check clean (and how many files it counted), and whether its "not put away cleanly" mark is still set. If there is nothing to mend, there is no sheet: the card opens for saving and the line under the list says so.

{{shot: browser-sd-card-checked | What Check card found: the card's files check clean, its mark is still set, and Repair… or Not now.}}

**Not now** keeps the card read only (press **BROWSE** for the same). **Repair…** asks once more, and says what a repair does first: it uses the MPC's own card repair, which rewrites the card's records to match what is really on it and clears the mark. It can change files anywhere on the card, not only in MPFree's folder: a file whose record is wrong may come out shorter, or be moved to a folder of found pieces. If anything on the card matters to you, copy it to a computer first. The sheet starts on **Cancel**; **Repair the card** runs the repair. It takes a minute or two: leave the card in and the MPC on until it says it's done. Then the card is checked again and opens for saving, and the line under the list says **The SD card is repaired and checks clean**. If the repair can't leave it clean, the card stays read only and the line says why: check it on a computer then (on Windows, the drive's Properties > Tools > Check; on a Mac, Disk Utility > First Aid). On both sheets, turn the wheel (or press **-** or **+**) to pick a button and push it to choose, or tap one.

If the MPC couldn't read or write part of the card while it was open, **System status** says **The SD card had read and write errors** (red, under **Storage**), and MPFree opens the card read only again until it is checked: takes record on the USB stick, the line under the list says why, and **Check card** is beside **Eject card**. Storage has **Check card** too, beside **Eject card**, whenever the card is open: it opens the browser at **SD card** and checks it there. A card that checks clean is used for saving again. Errors the MPC logs as a card comes out, or as MPFree closes it, aren't counted, and putting in another card starts afresh.

#### Testing the card

Cards differ a lot in how fast they write, and a slow one can fall behind when many tracks record at once. While the card is open for saving, **System status** > **Storage** has **Test SD card** beside **Check card** and **Eject card**. It measures what this card can take, on the card itself: MPFree writes about 600 MB in a folder of its own inside the card's **MPFree** folder (`MPFree/.work/card-test`) for about 3 minutes, then deletes it. It doesn't run while something records on the card or plays from it; stop that first. While it runs, takes record on the USB stick, Storage says **Testing the SD card** with about how long is left, and **Stop the test** ends it early (what it wrote is deleted then too). Ejecting or checking the card stops it as well.

When it's done, Storage shows **What this SD card can take**, with when it was tested:

- **Recording and playing at once**: the most tracks it kept up with recording while as many played (it tries 2, 4, 8 and 16);
- **Writing, with a save each second**: how fast it writes, and its slowest save (1 in 100);
- **Reading**: how fast it reads;
- **Saving small files**: how many of a project's small files it saves a second.

MPFree keeps this for that card, on the stick, and shows it whenever the same card is open; **Test SD card again** measures it afresh. Arm more tracks to record on the card than it kept up with, and Storage says **More tracks are armed than the SD card kept up with** before you record.

#### Taking the card out

To take the card out while MPFree is running, tap **Eject card**: it is under the list while the card is open, and on **System status** when you pick **Storage**. If nothing is using the card, it closes at once and the place says **The SD card can be taken out now**. If a take is recording on the card, or an audio track is playing a take from a file on it, a sheet lists them first: a take recording carries on on the USB stick, and a take playing goes quiet until the card is back. Tap **Eject** (**Move recording to the stick and eject** while a take records there) to go on, or **Cancel** (or press **BROWSE**) to leave the card in. If MPFree is still reading a file on the card 15 seconds later, the card stays in and the hint line says so; try again in a moment. To use the card again without taking it out, tap **Use the card again**.

### Pickers

Where you need one kind of file, a narrower **picker** shows the same browser with only what fits. A picker only loads; renaming and deleting are in the full browser.

The Pads tab's **Browse for** opens the full browser, not a picker: see [Sampling](pads.md#finding-sounds-browse-for). Tapping the preset's name on the Synth tab opens a preset picker, where each turn of the wheel plays the next preset: see [Trying and saving presets](synths.md#trying-and-saving-presets).

### Your own synth presets

Synth presets you save (**Save preset** in the preset picker) go in **Instruments**, in a folder for each synth, and show up under **Yours** when you open that synth's presets. Loading one from **Instruments** in the full browser puts it on the Synth tab's sound, if it was made on the same synth. XY pad layouts you save (**Save to browser** in a layout's Setup) go in **Instruments › XY pad**; loading one puts it in the song as one of [your XY layouts](xy-layouts.md#using-a-layout-in-another-song).

## Getting files on and off the stick

Later versions will share MPFree's library over the network cable and by USB, so you can copy samples in and projects out from a computer. Until then, the files are on a Linux-format part of the stick that Windows and macOS can't open without extra software.

Pictures of the screen go there too: hold all four **PAD BANK** buttons together and MPFree saves what the screen shows in `files/screens/`, named by the date and time. So do reports from **System status**'s **Save a report** button, in `files/reports/` ([When something goes wrong](../reference/when-something-goes-wrong.md#the-system-status-page)).

> [!MPC]
> On the MPC, projects are saved to the internal drive, an SD card or a USB drive. MPFree saves to its own stick, or to its own folder on the SD card, keeps every sample inside the project folder, and keeps the last ten versions of each project. MPFree doesn't open MPC projects (`.xpj`): bring your kits and patterns across as [Moving your beats from the MPC](moving-from-the-mpc.md) says.
