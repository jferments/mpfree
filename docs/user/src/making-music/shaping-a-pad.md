<!--
status: changing
covers: rust/mpfree-sampler/src/model.rs rust/mpfree-sampler-ui/src/play_tab.rs rust/mpfree-sampler-ui/src/sound_panel.rs rust/mpfree-sampler-ui/src/grain_tab.rs rust/mpfree-sampler-ui/src/grain_tool.rs rust/mpfree-sampler-ui/src/keys_widgets.rs rust/mpfree-grain rust/mpfree-app/src/sample_page.rs
checked: 2026-11-23 8c90f8d
-->

# Shaping how a pad plays

Once a sound is on a pad (see [Sampling](sampling.md)), the Pads tab's **Edit pad** page, the Sample page's **Grain** tool, and the effects on the pad's mixer channel, decide what happens when you hit it: how loud and how bright, which other pads it stops or brings in, whether it plays as grains, and which effects it goes through. The Sample page's **Sound** section shows Edit pad's envelope, filter, pitch and movement controls four at a time, beside the wave. The last part of this chapter turns a whole kit into a keyboard instrument.

## Edit pad: layers, envelope and filter

**To open Edit pad,** pick a pad on the [Pads tab](pads.md) and tap **Edit pad**, the last row of the pad's settings ("layers, keys, scenes, slices ›"), or press **PROG EDIT** there. **‹ Pads** at the top right of the page, the Pads tab at the top, or **PROG EDIT** again take you back to the pads. **Hit a pad** to edit that one instead. An Instrument or MIDI out pad, and a pad with no sound, have no layers: their Edit pad row is faint, and a tap on it says why.

{{shot: pads-edit | Edit pad on its Amp section: the volume envelope drawn across the page over the sound, and under it the Level and Envelope knobs beside the scenes. ‹ Pads at the top goes back to the pads.}}

**Edit pad** shapes how the picked pad sounds each time you hit it:

- **Layers:** different sounds for soft and hard hits. Drag a layer's edges to set its velocity range.
- **Envelope:** how the volume rises and falls: **attack**, **hold**, **decay**, **sustain** and **release**. Drag the points on the drawing, or use the Q-Links.
- **Filter:** darken or thin out the sound. Drag across its graph.
- **Movement:** an LFO that wobbles the pitch, filter, level or pan, and a pitch envelope that drops or rises at each hit.

Its settings come in **sections**, a button each across the top of the page, with what is in each one written under its name: **Layers**, **Amp**, **Filter**, **Pitch**, **Mod**, **Movement** and **Pad**, and **Slices** for a sliced pad (see [Sampling](sampling.md)). Tap one and the page shows that section:

- **Its picture, across the page:** the layer map on Layers, Mod and Pad; the volume envelope over the sound on Amp and Pitch; the filter beside its envelope on Filter; the LFO's wave beside the pitch envelope on Movement; and the keyboard on Pitch and Pad while the pad is a keygroup or the pads play notes.
- **Its controls, in the panel under the picture:** knobs (drag up or down), buttons for a choice, ‹ › selectors, − + steppers and switches, in labelled groups as on a hardware sampler. A finger on a control gives it the wheel and **–** / **+**. The scenes sit beside them on every section.
- **Q-Links 1 to 4** turn that section's four main settings. The hint line names them.

| Section | Its controls | Q-Links 1 to 4 |
| --- | --- | --- |
| **Layers** | how a hit picks layers, Vel fade, the picked layer's Sound, Vel low, Vel high, Level, Pan and Tune, and Add layer and Remove layer | the layer's level, pan, tune and lowest velocity |
| **Amp** | the pad's Level and Pan, Attack, Hold, Decay, Sustain and Release | attack, decay, sustain, release |
| **Filter** | the filter's Type and Slope, Cutoff, Resonance, Drive (on the Ladder only), Env depth and the filter envelope: Env attack, Env decay, Env sustain, Env release; **Moves** opens what moves the filter | cutoff, resonance, env depth, env decay (drive on the Ladder) |
| **Pitch** | Tune, Wow & flutter, Vintage, and the keys: Keys, Low key, High key, Root key, Key fade, and Mono, Legato, Glide and Glide on | tune, wow, low key, high key |
| **Mod** | Vel → level, Vel → start, Vel → cutoff, Vel → pitch, Pressure and its Depth | vel → level, vel → start, pressure, depth |
| **Movement** | LFO to, LFO wave, LFO rate, LFO depth, Sync to tempo, Retrigger, Pitch env and Pitch decay | LFO rate, LFO depth, pitch env, pitch decay |
| **Pad** | Polyphony, Mute group, Stops, Also plays, Latch, and the kit's Pads play, Pads from, Levels by and Tuning | voices, mute group, pads play, pads from |

On a Q-Link, SHIFT turns finer. Hold **SHIFT** and touch a knob to give it a knob on your MIDI controller instead (see [MIDI Learn](midi-and-cv.md#midi-learn)). A setting that has nothing to change right now (the filter's while it is off, the keys' while the pad isn't a keygroup) shows its control and its card faint, and a tap on it says why.

On the **Filter** section the drawing shows the filter's own envelope instead of the volume's: how far and how fast the cutoff moves on each hit. **Env depth** says how far, up to 4 octaves up or down; drag the points for its times, or turn their knobs. While Env depth isn't Off, the filter's graph shows where the envelope's peak takes it, dashed, with the band between shaded and the target in Hz ("env +2.0 oct → 4.00 kHz"), and the envelope is labelled down its right edge with the cutoff in Hz at its peak, its sustain and at rest.

{{shot: pads-edit-filter | The Filter section: a 24 dB low pass at 1.26 kHz whose envelope opens it two octaves, shown dashed on the graph and in Hz beside the envelope.}}

A cutoff, resonance or Env depth change reaches a sound that is still playing, gliding there, and so does Drive; the envelope's times and a new filter type play from the next hit. Drive and Env depth take [MIDI Learn](midi-and-cv.md#midi-learn), step locks and the scenes as Cutoff does. The filter comes before the volume envelope and the pad's level and pan, so how hard a sound drives the filter (its Drive, and how loud its resonance gets) doesn't change as the envelope falls, as you hit softer or as you turn the pad down; a Comb comes after them, so it can ring on.

The layers a hit plays together go through one filter, each at its own level, as one sound would: through Drive, two layers growl into each other instead of side by side, and where one layer's sound stops, the filter rings it out smoothly. A layer with a pan or play mode of its own goes through a filter of its own. Turn a layer's level while the pad plays and you hear it at once; a pan change to layers that share the filter is heard from the next hit. When MPFree runs out of voices and has to cut a sound short for a new one, a hit whose layers share a filter is cut as a whole, never one layer of it.

A kit saved before 23 November 2026 opens with a note if its pads use a low pass, high pass, band pass, notch or Ladder: those filters were reworked then, so their pads now play as their settings say and may sound brighter than they did. Check them by ear. A kit saved before the 6 and 8-pole slopes came in opens with a note too if a pad uses a 4-pole band pass: it now peaks as the 2-pole does, so it rings less at high Resonance than it did. And a kit saved before 24 November 2026 opens with a note if a pad uses the Ladder: it was rebuilt then, so it may sound brighter, with a loud sound's resonant peaks a little softer.

### Filter types: low pass to comb

The **Type** selector steps through the types: Off, Low-pass, High-pass, Band-pass, Notch, Peak, Ladder, Vowel and Comb (from Off, a 12 dB low pass). **Slope** beside it sets how steeply the type cuts, in dB an octave, for the types that have more than one; a type change keeps the slope where the new type has it, else the nearest it has. The Ladder (24 dB) and the Peak (12 dB) show theirs as fixed, and the Vowel and the Comb have none.

Tap the Type's name to see all the types at once, over the pictures: each with its curve and what it is for. A tap on one puts it on the pad straight away, so hit the pads while you tap through them; the slopes sit under them as six buttons, those the type lacks greyed. The wheel steps through the types too. **Done**, or the Filter button at the top, closes them.

{{shot: pads-edit-filter-types | The filter types over the Filter section's pictures, a 24 dB low pass picked.}}

- **Low-pass** and **High-pass** at **6**, **12**, **18**, **24**, **36** or **48 dB** an octave: from gentle to a brick wall. 12 dB is the usual synth filter and 24 dB the classic steep one. Low pass darkens, high pass thins. The Cutoff is where the filter starts to bite: with Resonance at 0, a low pass or high pass set to 1 kHz is 3 dB down at 1 kHz at any slope, so the number is what you hear. Resonance adds a peak at the Cutoff, up to a long ring at 100 %, and it peaks as high at every slope: a steeper slope rings longer, not louder. On a 1-pole, Resonance is a boost at the Cutoff, since one pole can't ring. A loud sound's ring is held back near full scale instead of running past it, cleanly, without adding grit or pushing the sound off centre, while a quiet one still rings out in full. The filter envelope and the LFO move the Cutoff smoothly, sample by sample.
- **Band-pass** at 12, 24, 36 or 48 dB: keeps a slice around the cutoff. A steeper slope cuts away the sound either side of it more steeply, while its peak and its ring stay the 12 dB one's.
- **Notch** (12 or 24 dB): the opposite of band pass. It takes out a band around the cutoff and leaves the rest, for a hollow, phasey sound; sweep it with the envelope or the LFO. 24 dB takes out a wider band.
- **Peak**: a boost around the Cutoff, like an EQ band, that leaves the rest of the sound as it is. Resonance is how big the boost is: nothing at 0, about 14 dB at 40 % and 35 dB at 100 %, and narrower as it rises; the Resonance shows it ("40 % · +14.0 dB"). Sweep it with the filter envelope or the LFO for a vocal, wah-like sweep that keeps the lows and the highs. A loud sound's boost is held back as a ring is, but the sound itself passes whole, so a big boost on a loud sound comes out loud: turn the pad down to match.
- **Ladder**: a 24 dB low pass modelled on the classic analog synth's transistor ladder, warm and round. Every stage of it bends on loud sounds, as the circuit's do, so a hot sound thickens and a loud note squeezes the resonant peak. Its Resonance sings: from about 95 % it rings at the cutoff on its own, in tune and at a steady level, however long you hold the note. It takes more processing than the other types: a held Ladder pad costs about as much as five plain pads. **Drive** pushes the sound into the filter harder, from Off up to 24 dB, for grit and growl. It keeps the level of an ordinary sound about the same as you turn it, so turning it up adds bite rather than volume, and it stays clean of the harsh, out-of-tune fizz cheap drives add on high notes. Drive is the Ladder's alone: on another type its knob is faint and says so.
- **Vowel**: two narrow peaks where a voice has them, so the sound "says" a vowel. Its knobs are called **Vowel** and **Sharpness**. Cutoff picks the vowel: from 200 Hz and below it says "oo", then "oh", "ah" and "eh", up to "ee" from 5 kHz, sliding smoothly between them, and the Cutoff's value names the vowel ("1.00 kHz · ah"). Resonance makes the peaks narrower and more nasal. Sweep the Cutoff with the filter envelope or the LFO and a pad talks: "oo-ah" on each hit. It works best on rich sounds (pads, saws, choirs, breaks); a pure tone right on a peak comes out louder.
- **Comb** (its knobs **Pitch** and **Feedback**): the sound plus an echo of itself one cycle of the Cutoff later, over and over, so the pad rings at a pitch: the Cutoff's note, with its overtones. The Cutoff's value names the note ("220 Hz · A3"), so you can tune the ring to your song's key. Resonance is how long it rings: low, a metallic tint; turned right up, a hit rings on like a plucked string for about a second (longer on low notes), even after the sample itself has ended. Sweep the Cutoff with the filter envelope for a zap or a flanged hit. Noise and full sounds keep about their level; a tone right on the comb's note comes out louder. Hitting another pad of the same mute group, or the same pad again at Polyphony 1, stops the ringing.

{{shot: pads-edit-ladder | The Filter section with the Ladder: a 1 kHz cutoff, Resonance at 70 %, so the curve peaks at the cutoff, and 12 dB of Drive.}}

### On, Compare, Copy, Paste and Reset

Over the filter's graph:

- **On** bypasses the filter: the pad plays as if it had none, and every setting waits, so a second tap brings it back exactly as it was (from the next hit). The Filter button at the top says "Bypassed · LP 24". It is saved with the kit.
- **Compare** plays the filter as it was when you opened the Filter section, so you can hear what your changes did; the graph shows your changes dashed. Tap it again to go back to them. Leaving the section keeps your changes, and any change you make while comparing is made on the earlier version, which becomes your changes. Picking another pad while comparing leaves this one as it was; **UNDO** brings your changes back.
- **Copy** keeps the whole filter: type, slope, knobs, its envelope and its moves. **Paste** puts it on the pad you are editing, and **Reset** gives the pad a new pad's filter (Off).

Each is one step for **UNDO**, and the hint line says what it did ("Pasted A5's filter onto A7 · UNDO puts A7's back").

### What moves the filter

The Filter panel's **Moves** button ("3 moves ›", how many are set) opens everything that moves the filter in one place, in place of the pictures and panels:

- **The cutoff's moves**, each with a knob and a bar of how far it can take the cutoff, on one scale of octaves around it: **Envelope** (Env depth), **Velocity** (Vel → cutoff: at 100 % the softest hit is 4 octaves darker; below 0 soft hits are brighter instead), **Key** (Key track: at 100 % a key an octave up doubles the cutoff, keys two octaves either side of the root shown; a hit on the pad itself plays at the root) and **Random** (each hit a little different, up to two octaves either way at 100 %, the same each time the song plays). The **LFO** and **Pressure** rows show what the Movement and Mod sections set, with a button to go there.
- **Resonance**: its **Random**, up to half its range either way on each hit.
- **Envelope**: **Vel → depth** (a soft hit opens the filter less) and **Vel → attack** (a soft hit opens it more slowly, up to a second).

The line at the bottom says where a hit takes the filter now: how far the hardest opens it, and where the softest starts and opens to. Q-Links turn Key track, Velocity, Random and Env depth here. **Done**, or the Filter button at the top, goes back.

{{shot: pads-edit-filter-moves | What moves the filter: the envelope opens a 24 dB low pass two octaves, soft hits are darker, the cutoff follows the keys and wanders a little on each hit.}}

> [!MPC]
> The MPC also has three **Model** filters after vintage synths, three **Vocal** formant filters, the MPC3000's low-pass, and band-stop and band-boost at more slopes. MPFree's low pass and high pass go from 1 to 8 poles as the MPC's do, with a 3-pole between; its band pass goes from 2 to 8 poles, and its **Peak** does the MPC band boost's job. For the rest it has the Ladder, the Vowel and the Comb, and it measures each type in its quality lab against the analog filter it follows.

### Layers: more than one sound on a pad

{{shot: pads-edit-layers | The Layers section: a second layer added for the hard hits, picked, turned down 3 dB and panned left; a hit at 100 lands on it.}}

A pad can hold up to 16 sounds, its **layers**: soft and hard hits of a snare, a kick with a click on top, round robins that take turns.

- **Add layer**, in the Layers section's panel, adds a copy of the picked layer just after it. The copy takes the upper half of its velocities, so a soft hit plays the first and a hard hit the new one. Change its sound with the **Sound** selector: it steps through the kit's sounds, and the new sound plays from start to end, keeping the layer's play mode.
- **Tap a layer** on the map to pick it. The Layers section's controls then set that layer alone: **Sound**, **Vel low** and **Vel high** (the velocities it plays; dragging its edges on the map does the same), and its own **Level**, **Pan** and **Tune**, on top of the pad's. The **Wave** page and its tools (**Trim**, **Slice**, **Warp** and **Grain**) then work on that layer too: its trim, loop, slices, warp and grains.
- **Remove layer** takes the picked layer out. A pad keeps one layer at least.
- The **Layers** buttons say how the layers that match a hit play: all together (**Stacked**), in turn (**Cycle**), or one at random (**Random**).

Each add, remove and change is one step for **UNDO**.

### Pads that stop, play or hold others

{{shot: pads-edit-links | Edit pad's Pad section with Also plays picked: hits on A1 and A3 put them on it, so a hit on A5 plays all three, and A5 latches.}}

Three controls of Edit pad's **Pad** section set how a pad works with the others, and with your hands:

- **Stops:** the pads this one cuts off when you hit it. It works one way: the closed hi-hat stops the open one, and the open one leaves the closed one alone. (A **mute group** cuts both ways.)
- **Also plays:** the pads that play whenever you hit this one, at the same strength, as the MPC's Simultaneous Play does: a kick with its own sub, a stab with a noise burst, a chord from three pads. Each plays as a hit on it would, with its own layers, stops and latch, and lets go when you let go of this pad. The pads it plays don't play their own Also plays pads in turn. While the pads play notes or 16 Levels, Also plays does nothing.
- **Latch:** at **On**, a hit starts the pad and it plays on after you let go; the next hit stops it. A loop keeps looping and plays its tail when it stops, a grain cloud keeps going, a long pad or a drone holds, and your hands are free for the rest. A latched pad stays lit on the MPC.

To fill in **Stops** or **Also plays**, tap its selector, then hit the pads you want: each hit adds a pad, and a second hit takes it out again. Every hit is one step for **UNDO**. Tap another control when you are done, and hits pick the pad to edit again. The arrows and **–** and **+** work too (and the wheel, once you push it): a step up adds the next pad, a step down takes the last one out.

> [!TIP]
> Note Repeat plays a pad again on every step, so a latched pad would turn on and off with each one. Keep Latch for pads you hold, and Note Repeat for pads you roll.

**FULL LEVEL** and Half Level play every hit at full or at half strength, sampled pads included (see [Buttons and controls](../reference/controls.md)).

### Pitched: clean or Vintage

Play a sound higher than it was recorded (**Tune** up, a key above a keygroup's root, pressure on pitch) and its top end moves up past what the MPC can play. On old samplers that part folds back down as harsh, metallic tones that were never in the sound (aliasing): a hi-hat pitched up an octave gains a whine. MPFree filters it out as it plays, so pitched-up hats, breaks and keys stay clean. A sound recorded at a higher rate, such as a 96 kHz file, plays clean too, and so do the grains of a granular pad whose **Pitch** or **Pitch spray** takes them up.

Pitched down, or only a little up, a sound is filled in between its samples. The quick way old samplers did that leaves faint tones near the top that were never in the sound. MPFree fills it in more carefully, so those stay much quieter, and a granular pad's grains (and the **Grains** effect's) are filled in the same careful way. The difference is small: in a blind listening test with drums, synth chords, a keygroup melody and a pitch bend, the two couldn't be told apart.

The **Vintage** switch of the Pitch section turns both off for one pad, its grains included. At **On** the pad plays pitched the way old samplers did, grit and all, for when that is the sound you want. Vintage is saved with the kit.

A clean pad takes a little more of the MPC's power for each pitched sound it plays, and more again past two semitones up; a Vintage one doesn't.

### Movement: an LFO and a pitch envelope

{{shot: pads-edit-movement | The Movement section: a sine LFO on the pitch at 5 Hz, a vibrato, and a pitch envelope that starts an octave up and drops back over 200 ms.}}

The **Movement** section makes a pad move while it plays, the way the LFO and the pitch envelope of a hardware sampler do. Its picture draws two cycles of the LFO's wave beside the pitch envelope, and says what each does. Both start off.

**The LFO** moves one thing over and over:

- **LFO to** picks what: **Pitch** (a vibrato, up to 12 semitones either way), **Cutoff** (a filter wobble, up to 4 octaves either way, on a pad with a filter), **Level** (a tremolo, down to silence at full depth) or **Pan** (from side to side). **Off** stops it.
- **LFO wave** is the same set as a grain pad's LFO: **Sine**, **Triangle**, **Saw up**, **Saw down**, **Square**, **Hold** (a new random value each cycle, held) and **Drift** (a new random value each cycle, glided to).
- **LFO rate** runs from 0.05 to 40 Hz. With **Sync to tempo** on, it is a note length instead, from 4 bars to 1/32, with dotted and triplet values, and follows the project tempo.
- **LFO depth** says how far, up to 100 % either way: a minus depth moves the other way. At 10 % on Pitch the LFO is a gentle vibrato of just over a semitone.
- **Retrigger**, at **On**, starts the wave from the top at each hit, so every hit wobbles alike. At **Off**, every hit joins one wave that runs on between hits, and a synced one keeps to the beat while the transport plays: a filter that opens on every bar, whichever hit lands where.

**The pitch envelope** bends each hit: **Pitch env** sets where it starts, up to 24 semitones up or down, and **Pitch decay** how long it takes to come back to the pad's pitch, from 1 ms to 10 s. A few semitones down over 50 ms gives a kick its punch; an octave up over a second makes a riser out of any sound.

Velocity can move the pitch and the filter too, on the **Mod** section: **Vel → pitch** sets how many semitones lower the softest hit plays than the hardest (a minus value plays soft hits higher), and **Vel → cutoff** how much darker a soft hit is, up to 4 octaves at 100 % (a minus value makes soft hits brighter); it is also on the Filter section's **Moves**, with the filter's other moves.

A pad that keeps its pitch (warped to the tempo, or played as grains) doesn't follow the pitch envelope, Vel → pitch or an LFO on Pitch, and those controls show faint. A change to the LFO reaches a sound that is still playing; the pitch envelope and the velocity settings play from the next hit. Scenes morph the LFO depth and the pitch envelope with the rest.

### Scenes: mangle, morph and go back

{{shot: pads-edit-scenes | The scenes on Edit pad: A and B stored, the crossfader 40 % of the way to B.}}

The **Scenes** group, on the right of the **Play** page's panel on every section, holds two **scenes** of the whole kit, as on the Octatrack:

- **Store A** keeps every pad of the kit as it is now: its sound, trim, level, tune, filter, envelope, everything. **Store B** keeps a second version. Make A, change some pads (tune the snare down, close the hats' filter, push the kick), then make B.
- The **crossfader** (drag it: it follows your finger from where you touch it, and moves once A and B are both stored) morphs the kit from A to B as it plays: each pad's level, pan, tune, filter, envelope times, LFO depth and pitch envelope move between their values in A and in B. Settings that are the same in both scenes stay as they are. Sliding it changes nothing in the kit itself, so you can perform with it freely.
- **Return to A** puts every pad back exactly as A stored it and sets the crossfader to A. Mangle the kit as much as you like, then return. **UNDO** takes the return back.

The scenes are saved with the kit.

## Grain: stretch and smear

{{shot: sample-grain | The Grain tool playing: the grain window on the wave (GRAIN where the grains start, SIZE where each one ends, the spray shaded round it) with a mark for each of the 18 grains playing, the Grain section under it, and Position, Size, Density and Pitch on the Q-Links.}}

**Granular** playback plays the sound as a cloud of tiny overlapping pieces (grains). It can freeze a moment, stretch it into a pad, or scatter it into texture. On the Wave page, tap **Grain** in the tools over the wave: the sound now plays as grains (its **Mode** becomes **Granular**; one undo puts it back, and the Trim tool's **Mode** picks another way to play it). A sound you haven't made grains of before starts at its loudest moment, so the first hit is heard at its full level. On a long recording loaded a moment ago, the grains may start from its beginning for a second or two while the MPC is still measuring it, then move to the loudest moment once it knows (never while the pad is playing, and not if you have moved GRAIN yourself). The wave then shows the **grain window**: the **GRAIN** tab marks where the grains start in the sound (the **position**) and the **SIZE** tab where each one ends (their **size**). Drag GRAIN to move the position, drag SIZE to make the grains longer or shorter, or tap the wave to start the grains there. With GRAIN all the way to the right, the grains play the very end of the sound (reversed grains start from its last moment), and grains sprayed past either end turn back rather than jumping to the other end; with **Scan** moving, the grains go round from the end to the start again. A sound too short to make grains of (a few samples) plays nothing. The Q-Links turn **Position**, **Size**, **Density** and **Pitch**; hold SHIFT and Q-Link 1 turns **Spray** and Q-Link 4 **Pitch spray**. The other tools' marks (Start, End and the loop) stay on the wave as grey lines with no tab: pick **Trim** to move them.

While the pad plays, each grain shows on the wave as a mark where it is reading the sound, taller and brighter as it swells and fading as it dies away, so you can see the cloud scatter as you change it. The note over the Grain section says how many are playing.

Under the wave, the **Grain** section takes the place of the sound's Mode, Gain and Options. The buttons along its top pick what it shows:

- **Grains**: how the grains scatter and sound: **Scan** (moves through the sound on its own), **Spray**, **Size spray**, **Pitch spray**, **Level spray**, **Timing**, **Reverse**, **Pan spray**, **Width**, the cloud's **Level** and **Spray shape** (a button: tap it for **Even** or **Peaked**).
- **Shape**: the **Grain mode**, **Quality** (three buttons: Clean, Tape and Lo-fi), the grains' **Shape**, **Pitch quantise** and **Tempo sync**.
- **Filter**: the filter on each grain (see Filter below).
- **Keys**: what the keys do to a cloud: **Size follows key**, **Scan follows key** and **Glide** (see Playing a cloud from keys below).
- **Mod**: up to four routes that let how hard you hit, how hard you press or which key you play move a grain control (see Velocity, pressure and keys below).
- **LFO** and **Env**: the cloud's own LFO and envelope, which move it as it plays (see Movement below).
- **Presets**: eight starting points, one tap each (see Presets below).

Touch a control and turn the data wheel to change it, or drag a knob up or down; the wheel walks through the controls of the part that is open. Hold **SHIFT** and touch a control with a range, or a Q-Link card, to give it to a knob on your keyboard or controller ([MIDI Learn](midi-and-cv.md#midi-learn)). In a grain mode other than Cloud, each part shows only the controls that mode uses. The **Sound** section beside it keeps the pad's own envelope, filter, pitch and movement, and its **Grain** button shows Position, Size, Density and Grain pitch there too, so you can reach them while another tool is picked. The grains' own filter, LFO, envelope and pitch say **Grain** in their names, so they are never mistaken for the pad's in the Sound section beside them.

The line at the Grain section's top right says how the cloud plays: how many grains are playing, and **thinned to fit 64** when the cloud wants more grains at once than a pad plays: the pad spaces them out to fit and keeps its level. If the texture sounds thinner than you want, shorten the grains or lower the density until it goes. With **Filter**, **Mod**, **LFO**, **Env** or **Presets** open, the line says what that part does now instead. On the wave, the shaded band round GRAIN is where new grains can start: it widens and narrows as **Spray** and anything moving it change, as the pad plays. The playhead on the wave is where the grains are reading, walking through the sound as **Scan** moves it.

**Original: hear the sound without grains.** To compare the cloud with the sound it comes from, tap **Original**, right of the part buttons. It lights amber, the grain window goes faint and the line at the top right says **Original: plays without grains**; hit the pad and it plays the sound plainly, as the **Gate** mode does: from Start while you hold it, looping between its loop points if it has them, with the same tuning, keys, amp envelope, filter and effects. Tap **Original** again for the grains. Turning any grain control, dragging the grain window, picking another pad or layer, or leaving the Grain tool brings the grains back too, so you always hear what you change. Original is only for listening: it isn't saved and it isn't an undo step. The plain sound plays at its own level (the grains' **Level** doesn't apply to it), so the two are close at 0 dB but not exactly matched.

{{shot: sample-grain-original | Original on: the pad plays its sound without grains, so the button is amber, the grain window faint and the line at the top right says so.}}

If the pad stops playing grains (an undo took Granular away, or you picked another **Mode** with the Trim tool), the line at the top right says how it plays now ("Plays as Loop: tap Grain to play it as grains"): tap **Grain** again, or pick a preset. The Sound section's Grain controls are grey until then, and say why when you touch them.

**Grain modes.** **Grain mode** picks what kind of granular sound the pad makes, and starts it from settings that work. **Cloud** scatters grains around the position (a little spray, spread and random timing) and shows every control. **Stretch** plays through the sound at its own speed with smooth, regular grains, so **Scan speed** slows it down or freezes it (0) without changing its pitch, and **Pitch** changes the pitch without changing its speed; only the controls a stretch needs are shown. If the sound has a tempo (detected or typed with the Warp tool), a stretch plays in time: at **Scan speed** 1× it follows the project tempo ("1× · in time"), 0.5× at half the tempo, and it keeps following when the tempo changes. A stretch keeps drums punchy: each hit in the sound (where a drum or a note starts, found the first time the pad plays in Stretch) plays once, at its time and with its own attack, instead of smeared or doubled by the overlapping grains. Slowed down a lot, a drum loop then has short gaps before its hits, as a beat-slicing stretch does. **Repeat** replays the spot under the position every sixteenth note, a sixteenth long, locked to the tempo: a stutter. Its **Density** sets how often (from one a bar to 32 a beat) and **Size** how long each repeat is. **Tone** turns the sound into an oscillator: very short grains of one spot, so close together that their rate is the note you hear. **Density** shows that note (A2, 110 Hz, to start) and steps a semitone at a time, from A0 to B5; **Size** shows how many cycles of the note each grain holds (4 to start: fewer is buzzier, more is smoother); **Position** and **Pitch** pick which part of the sound it reads and how high, which changes its colour, not its note. Played in Keys mode, or with **Tune**, the keys move the note. Picking a mode puts in its own settings, keeping the position and the level; undo brings the old ones back. Projects from before grain modes open as clouds, with their settings as they were.

{{shot: sample-grain-presets | The Presets part: Shimmer fifths put on the pad and lit, its grains an octave up and scattered over fifths.}}

**Presets.** The **Presets** section puts a starting point on the pad in one tap: its grain mode and every grain control, its key and glide settings and its movement. Your sound, where the grains read (**Position**) and the **Level** stay as they are, so a preset works on any sound and keeps its loudness. Picking one also sets the pad's **Mode** to **Granular**. One undo brings back your settings from before; turning the wheel steps through the presets too, and a run of steps is one undo step.
- **Glass pad**: an octave up, long soft grains that open out over two seconds.
- **Frozen choir**: one spot held still, detuned a little and drifting.
- **Tape stretch**: half speed at the sound's own pitch, with a tape's wow; keys move the speed and the pitch together.
- **Stutter 1/16**: short repeats every sixteenth, jumping to a nearby spot each beat.
- **Shimmer fifths**: grains an octave up scattered over fifths and octaves, wide.
- **Grit cloud**: short hard-edged grains, rough in size, level and direction.
- **Swarm**: a dense buzz of small grains all over, wandering.
- **Sub drone**: the sound as a low A (55 Hz) oscillator, its colour slowly moving; keys glide to each note.

The preset that is on stays lit, and the line at the top right says what it does, until you change one of its controls; then nothing is lit, and from there the pad is yours.

**In time with the beat.** **Tempo sync** locks the grains to the project tempo: **Density** starts them on the beat grid (grains per beat, from one a bar to 32 a beat), **Size** makes each one a length in beats (1/64 of a beat to 4 beats), and **Both** does both. Change the tempo and a cloud that is playing follows at once. Turn it **Off** and the density and size come back as they were. Synced grains always land on the grid, whatever **Timing** says. A cloud plays at about the level of its sound however long or dense its grains are, so turning **Size** or **Density** doesn't make it jump, and it sounds the moment you hit the pad, even with long grains (for a slow swell, raise the Play page's **Attack**). Very long grains at a high density would need more grains than a pad plays at once, so the cloud spaces them out evenly instead and keeps its level. **Level** sets how loud the cloud plays (−24 to +12 dB): a sparse cloud, with gaps between its grains, is quieter than its sound.

**Timing.** **Timing** sets how evenly the grains come. At **Regular** they arrive in lockstep, which gives a frozen sound a buzz at the grain rate and makes its level rise and fall as you turn **Density**; that buzz can be what you want for a pitched, mechanical tone. Each step toward **Random** loosens the gaps between grains, so a cloud sounds smoother and its level holds as you turn **Density**, though a single held tone shimmers a little. New grain pads start at 30 % random.

**Variation.** A cloud sounds alive because no two grains are quite alike, and each way they differ has its own row. **Spray** scatters where grains start around the position; **Spray shape** decides how: **Even** spreads them across the whole range, **Peaked** keeps most of them close to the position with a few strays further out, for a focused sound that still moves. **Size spray** makes each grain's length different, at 100 % anywhere from half to twice the **Size**. **Pitch spray** detunes each grain, **Reverse chance** plays some backwards, **Pan spray** places each one across the stereo field, and **Timing** (below) loosens when they come. **Level spray** makes some grains quieter than others, at 100 % anywhere down to 24 dB less, so a few stand out from the cloud; the cloud as a whole keeps its level. All of them start at 0 (Even for Spray shape), so older projects sound as they did.

**Shape.** **Shape** sets how each grain fades in and out, from hard-edged to plucked, in one turn. At **0 %** (Square) a grain starts and stops almost at once, a buzzy, clicky cloud; toward **40 %** the fades lengthen to a **Triangle**; at **60 %** (Hann, where new grain pads start) the grain swells and fades smoothly, the softest blend; at **80 %** (Swell) it rises slowly and stops short, like a sound played backwards; at **100 %** (Pluck) it starts at once and dies away, so each grain is a little hit. Between 80 % and 100 % the swell turns into the pluck, passing a smooth fade on the way. The cloud keeps its level whatever the shape. Turning **Shape** changes the grains that start after it: the ones already playing finish with the shape they started with, so a sweep never clicks. A pad from an older project shows its window by its old name (Tukey, Trapezoid, Percussive) until you turn **Shape**.

**Playing a cloud from keys.** In Keys mode, or with **Tune**, a key above the root raises the grains' pitch (on a Tone pad, its note). **Size follows key** also makes the grains that much shorter, so the whole sound moves up as a sampled sound would, its grain texture too; **Scan follows key** makes the scan that much faster, as a tape played faster, so a stretch or a scanning cloud moves through the sound quicker on higher keys. Both start **Off**. **Glide** slides to each new key over its time (Off, or 10 ms to 5 s): on a mono pad (**Polyphony** 1 on the Play page), a key played while another is held moves the cloud that is playing there, without starting it again, and letting go of the first key keeps it playing; with more voices, each new note starts from the last one and slides to its own.

{{shot: sample-grain-mod | The Mod part: velocity lengthens the grains, pressure thins them out and higher keys scan faster; route 1 is outlined, so its From and To pickers show Velocity and Size.}}

**Velocity, pressure and keys.** The **Mod** part lets the way you play move the cloud. Each grain layer has four routes, each from **Velocity** (how hard you hit), **Pressure** (how hard you press once the pad is down) or **Key** (how far the key is from the pad's root note) to one grain control: Position, Spray, Size, Density, Pitch, Pitch spray, Scan, Reverse, Stereo, Level, Timing, Size spray, Level spray, Cutoff, Resonance, Filter spray, the LFO's Rate and Depth, or the envelope's Depth, Attack, Decay and Sustain. Each route has a knob, named by what it routes (**Vel → size**): its depth, from −100 % to +100 %. Touch a route's knob to outline it; the **From** and **To** pickers beside the knobs then set that route. At full velocity or full pressure a route moves its control by its depth times the control's whole range, as far along as its knob would turn (+40 % on Size: the hardest hits play grains 40 % of the Size knob's travel longer); a softer hit moves it less, and a minus depth moves it the other way. A **Key** route moves its control by its depth for each octave from the root, up on higher keys and down on lower ones (**+25 %/oct**). Velocity and key routes set the cloud as each hit starts; a pressure route follows your finger as the pad plays, and lets go back to the control's own setting. Routes start from wherever the control is, after a recorded lock or a learned knob has moved it. A route whose **From** is **Off**, where new pads start, does nothing, and its knob is grey. Routes are each layer's own; the Play page's **Pressure** row still moves the whole pad, every layer. A project with routes opens only in an MPFree that has them, so it never plays without them by mistake.

{{shot: sample-grain-filter | The Filter part: a resonant band pass on each grain, its cutoff sprayed so each grain has its own colour.}}

**Filter.** Each grain can go through a filter of its own, set when it starts. **Pass** picks **Low pass** (darker), **Band pass** (a narrower slice of the sound) or **High pass** (thinner, glassier); **Off**, where new pads start, leaves the grains as they are. **Grain cutoff** sets where it bites, from 20 Hz to 20 kHz, a sixth of an octave a step, and **Grain res** (resonance) how much it rings there: a little gives a low pass a vocal edge, a lot makes each grain whistle at the cutoff, and it never runs away. **Filter spray** gives each grain a cutoff of its own, up to three octaves either side, so a cloud sounds like many sounds at once; a Stretch pad doesn't show it, so its grains stay alike. Turn **Grain LFO to** Cutoff for a sweep each grain catches as it starts. Changing grain mode keeps the filter. The Grains effect has the same filter on its Texture page.

{{shot: sample-grain-shape | The Shape part: the pad plays as grains, a Cloud, with Quality on Tape.}}

**Quality.** **Quality**, on the Shape part, colours the whole cloud on its way out. **Clean**, where every pad starts, leaves it as it is. **Tape** plays it as if off a tape: its pitch wavers a little (a slow wow of about five cents and a faster flutter), loud peaks round off softly, and the very top is a touch duller. **Lo-fi** is cold and digital: the sound runs at about a quarter of the sample rate and 8 bits, so the highs fold back into hard, metallic tones and quiet tails step down in grains of their own. Both keep about the same loudness as Clean, and switching while the pad plays crossfades without a click. Changing grain mode or trying a preset keeps the quality. The Grains effect has the same choice in its Output section.

{{shot: sample-grain-movement | The LFO part: a triangle LFO drifts the position (the Env part has the envelope, opening the grains' size out after each hit).}}

**Movement.** A static cloud soon sounds still; movement makes it breathe. Each grain pad has an **LFO** and an **envelope**, and each can move one control as the grains are made: **Position**, **Size**, **Density** (on a Tone pad, its **Note**), **Pitch**, **Spray** or **Cutoff** (the grains' filter). Pick it with **Grain LFO to** or **Grain env to** (both start **Off**), and set how far with each one's **Depth**: at +100 % the LFO moves Position across the whole sound, Size and Density up to 8 and 16 times either way, Pitch 12 semitones, Spray all the way and Cutoff four octaves; a minus depth moves the other way. Small depths are subtle: an LFO on a Tone pad's **Note** at a few percent is a vibrato. **Wave** picks the LFO's wave: **Sine**, **Triangle**, **Saw up**, **Saw down**, **Square**, **Hold** (a new random value each cycle, held, for stepped chaos) or **Drift** (a new random value each cycle, glided to, for slow wandering). **Rate** runs from 0.05 to 40 Hz, or with **Sync** on, once every so many beats of the project tempo (1/4 beat to 64 beats), following tempo changes. The envelope rises from nothing to full over its **Grain attack**, falls over its **Grain decay** to its **Grain sustain** and holds there: for a cloud that opens up after you hit the pad, or one that starts wide and settles. Both start again with every hit, and they move each grain as it starts, so a grain already playing finishes as it began. Changing grain mode keeps them. The cloud keeps its level as they move.

**Pan spray** places each grain somewhere between left and right. At 100 % the cloud is wide, yet it keeps its level and still sounds full when played in mono.

**Width** sets how wide each grain of a stereo sound is: at 100 % (where every sound starts) it is as recorded, lower narrows it to mono at 0 %, higher widens it up to 200 %. It works with Pan spray: Width shapes each grain, Pan spray then throws it left or right. A mono sound has no width, so the knob is faint there and reads "–"; tap it and the hint line says so. Changing grain mode or putting on a preset keeps it.

**Every layer its own cloud.** The Grain tool (and the rest of the Sample page, with every tool) works on the layer picked on Edit pad's layer map, and the top line says which ("· layer 2"). So a pad can play its sound plainly on soft hits and as a cloud on hard ones.

## Effects on one pad, or on the whole kit

A pad's effects are on its own channel in the mixer. The **Effects** row of the [Pads tab](pads.md#the-page) names them (**+ FX** when there are none): tap it, or push the wheel on it, to open the pad's chain in the Mix tab (see [Mixing and effects](effects.md#adding-an-effect-the-chain-editor)), and **‹** brings you back to the Pads tab.

- **The pad's own effects.** An effect on the pad's channel plays on that pad alone. Add **Perform FX** for stutters, beat repeats, tape stops and reverse on just that pad, in time with the tempo. Each of its 16 slots (**Slot 1** to **Slot 16**) is a page in the editor, with its effect, its length and a **Hold** switch: Hold on plays it, off lets it go.
- **The whole kit's effects.** The track the kit plays into (**Drums** for kit 1) has a chain of its own in the Mix tab, so an effect there plays on the whole kit, like a bus effect on the SP-404. To make it a one-knob effect, put its knobs on a macro (see [Macros](effects.md#macros)), and that macro's Q-Link plays them all at once.

The effects belong to the pad's place in the kit, not to its sound: put another sound on the pad and it plays through the same effects. Kit 1's bank A pads (A1 to A16) always have a channel of their own in the mixer. Any other pad, on any bank of any kit, gets one when you give it an effect: the mixer's Pads view then shows it by its pad and kit ("B5 · Kit 2"), playing into its kit's track. Once the pad has nothing on it again, it gives the channel back. There are 48 of these channels; with all of them in use, MPFree says so, and taking another pad's effects off frees one.

## Playing a kit on keys

A kit's pads can play notes instead of their own sounds, so a bank of sampled notes plays like a keyboard instrument. A pad that plays notes is a *keygroup*: it covers a range of keys and plays its sound higher or lower for each key away from its root note.

**Map to keys**, under the pads on the Pads tab, does this for the whole bank at once. MPFree finds each pad's note: from its keygroup if it is one already, else from a note in its name ("Pluck C3", "Bass_F#1"), else from the pitch it hears in the sound. It then spreads the pads over the keyboard, each one reaching halfway to its neighbours, and the pads play notes from the C at or below the lowest. A pad with no note to find is left as it was. The hint line says what it did: how many pads it mapped and over which notes, or that no pad had a note to find. A sound MPFree hasn't listened to yet (one just loaded or recorded) takes a moment: the hint line says "Map to keys waits for 1 sound to be worked out", and the bank is mapped as soon as it is. Change the kit meanwhile and it isn't mapped; press Map to keys again. One UNDO takes the whole mapping back.

Notes are named with middle C as C4. Some libraries call middle C "C3"; when a name and the pitch MPFree hears are the same note, it uses the octave it hears.

{{shot: pads-edit-keys-mapped | Edit pad's keyboard after Map to keys: five keygroups, with pad A5's zone picked.}}

While the pad is a keygroup, or the pads play notes, Edit pad's Pitch and Pad sections show a keyboard across the page:

- Each keygroup is a bar over the keys it plays, in its pad's colour, with a dot on its root.
- Tap a bar to pick its pad. Drag the picked pad's ends to set its lowest and highest keys, and its dot to move the root.
- Press the keys to hear the kit. The line under the keys shows the 16 notes the pads play.

A keyboard on MIDI IN or USB plays a kit of keygroups by pitch too, and a key outside every keygroup plays nothing (see [Playing MPFree from a keyboard](midi-and-cv.md#playing-mpfree-from-a-keyboard)).

**A kit of keygroups whose pads play notes plays like a synth** on its track. The pads and the keys play notes into the track's arpeggiator and NOTE REPEAT, a key above or below the pads too, and REC records them as notes, in a clip of notes like a synth track's, which plays them back on the keygroups. **PAD BANK** moves the pads 16 notes up or down. The pitch wheel bends the keygroups.

The Pitch section's Keys controls do the same with numbers: the Keys switch makes one pad a keygroup, Low key, High key and Root key set its range, and the Pad section's Pads play switches the pads between their own sounds and notes.

Keygroups play their kit's [tuning](synths.md#tuning): the song's, or the kit's own. The Pad section's **Tuning**, under The kit's pads, picks it: **Song's** first (it says what the song plays in, "Song's: Just (5-limit) on D"), then the built-in tunings and your tuning files as the kit's own. The line under it says what follows: keys, notes and 16 Levels; hits don't. A keygroup's line at the top says "tuning: song's" or "tuning: own". A kit's own root and A4 are on the [Tunings page](synths.md#tuning), where every instrument is listed. In standard tuning a key plays its sound a semitone higher for each key above the root. In another tuning, MPFree takes the sound to be at its root note's standard pitch and plays every key, the root too, at the tuning's pitch for that key. The pad's own Tune still moves it as before, and a hit on the pad itself doesn't follow the tuning.

### Crossfades

Where one zone ends and the next begins, the sound can switch at a hard edge or blend from one sample into the other. The same goes for a pad's velocity layers, from soft to hard.

- **Key fade**, a stepper in the Pitch section, sets the blend for the whole kit: every keygroup fades in and out over that many notes, and where two zones meet they are moved to overlap by as much, so one fades out while the next fades in. The level stays even across the blend.
- **Vel fade**, in the Layers section, does the same for the picked pad's velocity layers. Round robins keep taking turns while their layers blend.
- Set either one back to Off and the edges go back to where they met. Each change is one UNDO.

The keyboard and the layer map draw each fade as a curve at the ends of its bar.

{{shot: pads-edit-keys-crossfade | Key fade at 4 notes: the zones that met now overlap and blend over four keys.}}

### One note at a time: Mono, Legato and Glide

A bass line or a lead plays one note at a time, sliding from note to note. The Pitch section's Keys part does that for a pad with keys:

- **Mono**: the pad plays one note, the last key you play. Let go of it while an earlier key is still held and the pad goes back to that key.
- **Legato**: with Mono on, a key played while another is held moves the sounding note to the new pitch without starting it again. Its envelope and its place in the sound carry on, so a slow attack doesn't come in again. A key played on its own starts the sound as usual.
- **Glide**: how long the pitch takes to slide to the next note, from Off up to 2 s. Every interval takes that long, a semitone or an octave.
- **Glide on**: **Every note** slides into each note from the last one played, even after you let go. **Held keys** only slides when you play a key while another is held, so separate notes land on their pitch at once.

They work on a pad's keys, from MIDI or with the pads playing notes. A hit on the pad itself plays as before, and while Keys is off the four say so. A warped sound and a sliced pad keep their pitch, and a grain layer slides with its own Glide (the Grain tool's Keys part). The Pitch chip says **mono** or **legato** while Mono is on.

{{shot: pads-edit-mono | The Pitch section of a pad with keys: Mono and Legato on, and a 200 ms glide on held keys.}}

> [!MPC]
> On the MPC a keygroup is a track type of its own. In MPFree keygroups are pads of an ordinary kit, so any kit can become one with Map to keys.
