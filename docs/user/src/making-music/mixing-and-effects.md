<!--
status: changing
covers: rust/mpfree-fx/src/mixer.rs rust/mpfree-fx/src/master.rs rust/mpfree-mixer-ui rust/mpfree-app/src/mixing.rs rust/mpfree-app/src/takes.rs
checked: 2026-11-19 ea21a9b1
-->

# Mixing

Every sound in MPFree, from the pads, the synth, the loop, the audio tracks and the line input, meets in one **mixer**. There you balance levels, place sounds left and right, send them to shared effects such as a delay, and group them. The effects themselves, and how to add them, are in [Effects](effects.md).

## Opening the mixer

Tap the **Mix** tab, or press **TRACK MIX**. TRACK MIX opens it on the tracks' faders, and pressed again it takes you back to the page you were on; **SHIFT + TRACK MIX** opens it straight on the pads. The Mix tab opens the mixer as you left it. The music carries on whatever page you are on.

The tab has four looks of the same strips, switched with **Faders | Sends | Effects | EQ** at the top right: **Faders**, the strips side by side with their levels, **Sends**, every strip's pan, sends and output as a row (see [Pan, sends and outputs: Sends](#pan-sends-and-outputs-sends)), **Effects**, every strip's chain of effects at once (see [Every chain at once: Effects](#every-chain-at-once-effects)), and **EQ**, every strip's EQ curve (see [Every EQ at once: EQ](#every-eq-at-once-eq)). The tab opens on the look you used last; TRACK MIX always opens it on Faders.

{{shot: mixer | The mixer, shown here with example tracks from the preview: each strip's effects and its sends, pan and output at the top, then the fader and meter and big M and S. The master is on the right, with Master safety.}}

Along the top are the mixer's five views:

| View | Shows |
|---|---|
| **Tracks** | One strip per instrument: **Drums** (the kit on the pads, and track 1's strip) and **Synth**, then a strip for each audio track, named after the track with a wave mark and its input by the name (see [Recording audio tracks](audio-tracks.md#timing-memory-and-the-mixer)), and under them what the track plays now in its colour (**▶ loop · row 2** and the loop's name, or **▶ take · row 3** and the clip's): the loops play through their track's strip, so its M and S are the only mute and solo a loop has, and there is no Loop strip, and one for each other track that has its own instrument, named for the instrument and its track (**FM · Track 2**, **Poly · Track 3** ...), shown only while it has one (see [A synth for each track](synths.md#a-synth-for-each-track)). A track has one strip whatever it plays: track 1's is **Drums**, so when you give track 1 its own instrument it plays there, and the strip is called **Poly · Track 1** (or whichever instrument it is) while it does. Kit 1's pads still play through it too, from whichever track plays them. A kit other than kit 1 plays into the strip of the first track that plays it, so it shows there too (see [A kit for each track](pads.md#a-kit-for-each-track)). A kit no track plays, that you hear on the pads or from a keyboard, gets a strip of its own named for the kit (**Kit 7**), after the others, and keeps what you set there. |
| **Pads** | A strip for each of kit 1's pads A1 to A16, so you can set the kick's level or put an effect on just the snare, then one for each other pad that has effects of its own, named by its pad and kit ("B5 · Kit 2"; see [Effects on one pad](shaping-a-pad.md#effects-on-one-pad-or-on-the-whole-kit)). |
| **Inputs** | The line input. |
| **Submixes** | Eight submixes for grouping, then the four send returns A to D. |
| **I/O** | Where everything goes, as a list: see [The I/O view](#the-io-view). |

{{shot: mixer-instruments | The Tracks view with tracks 1 and 2 playing their own instruments: track 1's Poly plays in the first strip, called Poly · Track 1 while it does, and track 2's FM has its own strip, FM · Track 2, after Synth and Loop.}}

**Projects saved before track 1 played through Drums** open as they sounded. If track 1 had its own instrument in such a project, or you changed anything on its own strip (its fader, an effect, a send), track 1 keeps that strip, called **Track 1 (old)** (with its instrument's name first while it has one, **Poly · Track 1 (old)**), and the log says so when the project opens. It stays that way when you save the project again. Recorded knob moves on tracks 2 and up keep moving the strip they moved before (Synth, Loop or Audio). A step lock on track 2 and up that turned an effect on one of those strips is dropped, since it can only reach the track's own effects now, and the log says how many.

The **< >** buttons page through the strips when there are more than fit.

## A channel strip

From top to bottom, each strip has:

- **FX**: how many effects the sound goes through and their names (up to eight, in order; **none** if it has none). Tap it for the Effects look with the strip picked, where you add, open and move its effects (see [Every chain at once: Effects](#every-chain-at-once-effects)). While a strip freezes or prints, this box says so and how far it has got.
- **Sends, pan and output**: the sends that are on (a send that comes before the fader in yellow, **No sends** on a strip without them), where it sits between left and right, and **→** where it goes. A line input's says its source and how you monitor it instead of its pan. Tap it for the Sends look, where you change them (see [Pan, sends and outputs: Sends](#pan-sends-and-outputs-sends)).
- **The fader** (from silent up to +6 dB) and the **meter** beside it, with its **level** under it. Tap the level to type one on the number pad (**-80** is silent); nothing changes until you press **Enter**.
- **M** (mute) and **S** (solo), each the strip's full width. On a track's strip (**Drums** for track 1, and each track's own strip) they are the track's mute and solo, the same ones as TRACK MUTE's pads and the Clips grid's track heads, so muting a track anywhere lights all three. Drums' M mutes track 1; kit 1's pads played from another track still sound through it. On every other strip (a pad, a kit's own strip, **Synth**, an input, a submix or a return) they are the strip's own: solo keeps the strip and everything it feeds or is fed by, so soloing the snare's pad still lets you hear it through the Drums track. A line input has **Arm** under them.

Drag a fader with your finger, and tap M or S to change them: a tap acts when you lift your finger, so a finger that slides off leaves them as they were. A track's M or S with **SHIFT** held waits for the launch line, as TRACK MUTE's pads do. To put a fader back to 0 dB, tap it so the wheel's outline is on it, then press **SHIFT + push**. With the mixer open, **UNDO** takes back the last change to a strip (one drag of a fader is one UNDO) and **SHIFT + UNDO** puts it back. A track's M and S are mutes like TRACK MUTE's, so UNDO leaves them.

The master's strip has its effects, **Master safety** and its fader; under them, how much the limiter takes off, and its pan and output.

**Projects saved with a track's strip muted** (before M and S were the track's) open with the track muted or soloed instead, and the log says which.

### The strips in Perform

{{shot: mixer-perform | The mixer in Perform: each strip is its pan, its fader and big MUTE and SOLO buttons. The bass's mute waits for the bar, hatched; the master keeps Master safety.}}

In **Perform** (the **MAKE** or **PERFORM** chip on the top bar, or **SHIFT + MAIN**; see [Make and Perform](playing-live.md#make-and-perform)), each strip is only what you play live: its **pan**, its **fader** and big **MUTE** and **SOLO** buttons, which take your touch the moment you make it. A track's MUTE and SOLO wait for the launch line, as TRACK MUTE's pads do in Perform: the button is hatched in the colour it will turn, with what waits and how soon ("mutes in 3 beats"), until the line comes. Tap it again before then to call it off, or hold **SHIFT** to make it happen at once. Other strips' MUTE and SOLO act at once. The effects, sends and output go, so nothing you change by accident while playing can reshape the mix; switch back to **Make** to change them. A tap on a pan leaves it where it is: drag it. The master keeps its pan, Master safety and fader.

With **Text size** at **Standard** ([Prefs › Touch and text](../reference/prefs.md#touch-and-text)), the strips' names, levels, **MUTE** and **SOLO** are bigger in Perform, at 20 px; a long name steps down a size to fit its strip. With **Control size** at **Large**, Perform shows six strips a page instead of eight, wider, with **MUTE** and **SOLO** 104 px tall; the page's arrows show the rest.

## Pan, sends and outputs: Sends

{{shot: mixer-sends | The Sends look: each track as a row with its pan, sends A to D (each with its pre button) and its output, and the master's row at the bottom.}}

On **Sends** each strip of the view is a row: its name, its **pan**, its four sends **A to D** and its **output**.

- **Pan**: drag it left or right. A tap leaves it where it is, so it never jumps to your finger.
- **A send**: how much of the sound goes to that send return. A return holds a shared effect, so several strips can use one reverb or delay. The strip's own sound still goes on to the master, and the return adds the effect alongside it, so a delay or reverb you add to a return starts fully wet (see [Choosing an effect](effects.md#choosing-an-effect)). Drag its bar from where your finger lands; **pre** beside it lights when the send comes before the fader, so the fader doesn't change how much goes to the return.
- **The output**: tap it to pick where the strip goes. A pad goes to its track; a track to the master or a submix; a submix to the master or a higher-numbered submix.
- **Tap a strip's name** to select it, as on Faders.

The wheel and **SHIFT + push** work on a pan or a send as on a fader: **SHIFT + push** puts a pan in the middle or a send off. Tracks, Pads, Inputs and Submixes work on Sends as on Faders, and **< >** page through the rows.

## Every chain at once: Effects

{{shot: mixer-effects | The Effects look: each track's effects as a row of eight slots, in the order the sound goes through them, + FX in the first free slot, and the master's row at the bottom.}}

On **Effects** each strip of the view is a row: its name and how many of its eight slots are used, then its effects from left to right, in the order the sound goes through them. The master's row is always at the bottom.

- **+ FX** sits in each strip's first free slot. Tap it to pick an effect; it goes in that slot and opens in the chain editor.
- **Tap an effect** to pick it (it is outlined): the four Q-Links and the data wheel then turn its first four knobs, as in the chain editor, while the strips stay in view. Tap it again to open it in the chain editor.
- **Drag an effect along its row** to move it earlier or later in the chain.
- A green dot means an effect is on; a blue one that it listens to another track (**SC from** says which, see [the sidechain](effects.md#listening-to-another-track-the-sidechain)); a red one with **Pick a track** that it is set to listen and no track is picked; a grey one that it is bypassed (**Off**). Tap the **SC from** or **Pick a track** line to open the effect with its sidechain list up.
- **Tap a strip's name** to select it, as on Faders. Picking a strip or switching back to Faders gives the Q-Links back to the selected strip's level, pan and sends.

Tracks, Pads, Inputs and Submixes work on Effects as on Faders, and **< >** page through the rows.

## Every EQ at once: EQ

{{shot: mixer-eq | The EQ look: the kick's, bass's and lead's EQs and the master's as curves, a dot for each band, where each EQ sits on the right, and + EQ on the tracks without one. The bass is the strip picked for the Q-Links.}}

On **EQ** each strip of the view is a row again: its name, its EQ drawn as a curve (a dot for each band, in the band's colour), and where the EQ sits in the chain with its cuts. It shows the strip's first EQ effect; the Channel strip's EQ stage isn't shown here.

- **+ EQ** shows on a strip without an EQ. Tap it to add one at the end of the strip's chain; its curve appears in the row.
- **Tap a curve** to pick that EQ (it is outlined), and the band under your finger if you tapped a dot: the Q-Links then turn that band's frequency, gain and Q and the EQ's output. Tap it again to open the EQ in the chain editor.
- **Drag a dot** to move its band: sideways for its frequency, up and down for its gain (a cut's dot only moves sideways). One drag is one **UNDO**.
- **Tap a strip's name** to select it and give the Q-Links back to its level, pan and sends.

## The I/O view

**I/O** shows the project's routing in one place instead of strip by strip. The master stays on the right; down the left is a list of sections, and the section you pick fills the rest.

To open it, tap the **Mix** tab and then **I/O** among the mixer's views. Press **TRACK MIX** or pick a tab to close the mixer. While the tempo follows a clock from another device, the top bar shows a tempo chip such as **120.0 from MIDI In** with a green dot; tapping it opens this view too, at **Sync** once that section is there.

{{shot: mixer-io | The I/O view's Audio section, with example strips from the preview: each strip's output, and the inputs' source and monitoring. The tempo chip at the top follows a clock on MIDI In.}}

- **Audio** has a row for every strip that has an output: the inputs, the tracks, the pad channels and the submixes, each with where it goes. An input's row also has its **Source** and **Monitor**.
- Tap a row to select that strip (the Q-Links follow it). Tap its output to open the same picker as on the strip. Tap an input's Source or Monitor to step through the choices.
- Turn the **data wheel** to move the selection up and down the list, and press **-** or **+** to step the selected row's output.
- An output of **None (silent)** shows in amber, so a strip that goes nowhere is easy to spot.

Under Audio come more sections, for the gear around the MPC (see [Playing other gear](midi-and-cv.md)):

- **MIDI** lists the ports plugged in, each with what its **Input** does and its **Thru** (the output its messages go straight on to, if any), then **Tracks out**: where each track plays (**Plays on**, the port and the channel together, or **Inside MPFree**) and the **Program** it sends.
- **Routing** shows where each port's, the pads' and each track's MIDI goes, on one grid, sends a channel of a port to a track of its own (see [Playing several tracks from your keyboards](midi-and-cv.md#playing-several-tracks-from-your-keyboards)), and sends a port straight out of another (see [Thru](midi-and-cv.md#thru-a-keyboard-straight-to-a-synth)).
- **Learn** lists every control learned with MIDI Learn: what it moves, where it stands, its range, how it takes over, and whether it is kept with the song or for every project (see [The Learn section](midi-and-cv.md#the-learn-section)).
- **Controller** makes the pads and Q-Links play your gear instead of MPFree: the port and channel, what the pads send and the CC each Q-Link sends (see [Controller mode](midi-and-cv.md#controller-mode-the-pads-and-q-links-play-your-gear)).
- **Sync** sets **Tempo from** (MPFree itself or a port's clock), what following does with start, stop and the position, the clock arriving now, and which ports send **Clock out**.
- **CV** has a row for each of the eight CV/gate outputs: its **Job**, the **Track** it follows and its setting, with the volts it gives now.
- **Monitor** shows every MIDI message in and out as it happens (see [Seeing what comes in and goes out](midi-and-cv.md#seeing-what-comes-in-and-goes-out)).

A setting for a device that isn't plugged in, or for a part of MPFree that doesn't work yet, says so on its own row, and is kept. The MIDI, Routing, Learn, Sync and CV settings are saved with the project (a port's input, ignores and delay, controls learned for every project and controller mode's settings stay with your rig instead), and so is the rest of the mixer: levels, pans, sends, mutes and every effect with its settings (see [Saving your work](saving.md#projects)). The line input's source, monitoring and arming are not part of a project, so opening one never turns the input on.

## Using the Q-Links in the mixer

Tap a strip's name to select it. The four Q-Links then turn its **Volume**, **Pan**, **Send A** and **Send B** (on Effects, until you pick an effect). Until you tap the strips, the data wheel turns the selected strip's volume too; after a tap it moves the outline from control to control, and a push on a fader, a pan or a send lets the wheel turn it (see [The wheel's outline](../getting-started/the-screen.md#the-wheels-outline)). **SHIFT + push** puts the outlined fader back to 0 dB, a pan to the middle or a send off, and **SHIFT + – / +** step it in small steps. The I/O view keeps its wheel for its list.

## Freezing and printing a strip

Tap the selected strip's name again to open its menu:

- **Freeze** records the strip's next pass through its effects and plays that recording in their place. The effects rest, and so does a track's own instrument, which frees the processor for more tracks and effects. The fader, pan, sends, mute and solo still work.
- **Thaw** brings the live effects (and instrument) back.
- **Print to a new sample** records the next pass with its effects and lets their tail ring out, then saves it as a WAV in **Samples › Prints** in the browser (for example **Synth 2026-11-14 06.12.wav**), ready to load on a pad.
- **Cancel** stops a freeze or print under way. Nothing changes.

Both record in real time while the song plays, so the strip shows **Freezing** or **Printing** with how far it has got. A freeze waits for its loop to play through once first, so the reverb and echoes from the end of the loop are already ringing at its start; freezing a 4-bar loop at 120 BPM takes 8 to 16 seconds. A print starts at the loop's next start. Stopping the song or changing the tempo during the recording stops it, and the strip says why.

**What a strip records.** A take is one pass of a loop:

- A track with its own instrument records the clip playing on that track.
- **Drums** records track 1 and the tracks that play kit 1; **Synth** and the pad strips record what the tracks that play on the pads play. Each takes the longest clip there. To freeze, every other clip playing there must fit into that one a whole number of times, so a 1-bar and a 4-bar clip freeze as 4 bars, but a 3-bar and a 4-bar clip don't freeze.
- The audio tracks' strips follow no clip, so they can't be frozen, only printed. A print of them, of a submix, a return, the line input or the master records the longest clip playing on any track.
- A clip that plays its steps in another order (its **Direction**, see [Clip settings](clips.md#clip-settings)) records all of its order: a reversed clip one pass, a **Ping pong** clip every pass until it comes round the same. A clip in **Random** order never repeats, so it can't be frozen, only printed (one pass).
- A take is at most 64 seconds long.

**When a frozen strip thaws by itself.** A frozen strip plays the loop it recorded. If what it recorded changes, it thaws and says so: another clip launched or stopped, a note or step edited in the clip, its Direction changed, an effect put in, taken out or switched on or off, or a different instrument on the track. A clip launched again somewhere else just moves the frozen loop with it. Muting a track with its own instrument silences its frozen strip without thawing it. Turning an effect's knobs on a frozen strip changes nothing until you thaw it, and playing the pads live isn't heard through a frozen pad strip.

> [!NOTE]
> Frozen strips aren't saved with the project. Opening a project thaws everything.

## The master and Master safety

The **Master** strip on the right is everything you hear. Its fader is the same level as the master bar on the Play page.

The last thing on the master is **Master safety**, a limiter that keeps the output from going past -0.3 dB, so a loud moment never distorts harshly or hurts your ears. It also catches the peaks a converter rebuilds between samples, which can go over the samples themselves. It shows how many times it has caught a peak. If it is catching all the time, turn something down. Its modes are in [Master safety](effects.md#master-safety).

> [!TIP]
> Distortion you want is fine: put Drive, Crush or Lo-fi on a strip and push it. Master safety only stops the final output from clipping by accident.

## Coming next

- **Automation lanes**: fader and knob moves recorded as smooth lanes. Today a move made while recording goes into the clip as a lock on its step (see [Knob moves while you record](clips.md#knob-moves-while-you-record)), and you can see and change those locks step by step on a lock lane (see [Lock lanes](sequencer.md#lock-lanes)).

> [!MPC]
> The mixer covers the MPC's routing (pad channels, tracks, submixes, four send returns and the master), plus sends before or after the fader and side-chain keys. The other differences: the mixer is a tab, one press of **TRACK MIX** away from any page and one more press back, solo keeps everything the strip feeds, and the master always ends in a safety limiter. The MPC has no freeze: MPFree's Freeze records a loop of the channel and follows the song's tempo. Print is like the MPC's **Bounce to Sample**.
