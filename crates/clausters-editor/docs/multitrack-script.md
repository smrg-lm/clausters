# The multitrack from a script

A script drives the multitrack through two objects. The **multitrack** itself
(`Multitrack`) holds tracks, take lanes, regions, curves, markers and the
tempo; while a window is open over it, every change made through its objects
is an edit of that window, drawn there and undone with `Ctrl+Z`. The
**handler** (`MultitrackEditor`) is the window: its menus, its transport, its
files and what it imports.

The examples are given in Python and in JavaScript. JavaScript spells every
name in camelCase, awaits the handler's members, and sets a handler's property
with `setX(v)`; the multitrack's own objects answer at once in both.

## Opening

`open_app` opens the multitrack over a saved file (`MultitrackFile.open`), over
a `Multitrack` the script built, or empty:

```python
from clausters import open_app
from clausters.document import Multitrack
from clausters.gui.editing import MultitrackFile

file = MultitrackFile.open("song.clmt")
multitrack = file.multitrack
editor = open_app(file)

sketch = open_app(Multitrack())         # untitled until it is saved
empty = open_app(app="multitrack")      # no multitrack yet
```

```javascript
import { openApp } from "clausters";
import { Multitrack } from "clausters/document";
import { MultitrackFile } from "clausters/gui/editing";

const file = await MultitrackFile.open("song.clmt");
const multitrack = file.multitrack;
const editor = await openApp(file);

const sketch = await openApp(new Multitrack());          // untitled until it is saved
const empty = await openApp(null, { app: "multitrack" });  // no multitrack yet
```

`editor.multitrack` is the multitrack the window edits, and `editor.path` the
file it was opened from or last saved to.

## Reading what it holds

What the script reads is what the window shows now, whoever changed it:

```python
for region in multitrack.regions():
    print(region.track.name, region.position, region.length, region.name)
print(len(multitrack.tracks), "tracks, ending at", multitrack.end, "s")
```

```javascript
for (const region of multitrack.regions()) {
  console.log(region.track.name, region.position, region.length, region.name);
}
console.log(multitrack.tracks.length, "tracks, ending at", multitrack.end, "s");
```

Times are in seconds. `regions()` walks every take lane, the ones that do not
play included.

## Tracks and take lanes

A track is added under the others with one empty take lane. A track with
several take lanes plays one of them, the active one: choosing it is comping.

```python
drums = multitrack.tracks.add("drums")
bass = multitrack.tracks.add("bass", level=0.8)
drums.muted = True
drums.level = 0.5
second = drums.take_lanes.add("take 2")
drums.active = 1                        # the second take lane plays
bass.remove()
```

```javascript
const drums = multitrack.tracks.add("drums");
const bass = multitrack.tracks.add("bass", { level: 0.8 });
drums.muted = true;
drums.level = 0.5;
const second = drums.takeLanes.add("take 2");
drums.active = 1;                       // the second take lane plays
bass.remove();
```

A track also has `name`, `soloed`, `channels`, `pan` (`-1` left to `1`
right), `width` (`1` as recorded, `0` mono) and `color`; a take lane has
`name`, `regions` and `remove()`.

## Boxes

A box is a **region**: where it is (`position`, `length`, `layer`), what it
shows (`content`, a window onto one of the multitrack's sources), its fades,
its `level` (a linear gain, before the track's), its `pan`, its `color`, its
name and whether it is muted. What a hand does to a box is a change to its
region, and each line below is one step of the window's history:

```python
from clausters.document import Fade

editor.import_audio(["kick.wav"], at=0.0, track=drums)
lane = drums.active_take_lane
kick = lane.regions[0]          # the box the import placed
again = lane.regions.add(2.0, kick.length, kick.content)   # the same take, placed again
again.place(position=4.0)       # dragged along its track
again.trim(length=0.5)          # its right edge pulled in
again.fade_out = Fade(0.1)      # its fade drawn at the corner
again.name = "short kick"
again.level = 0.5               # the top of its fade dragged down
again.pan = -0.25
again.color = "#4a78d0"
again.muted = False
kick.remove()                   # deleted
```

```javascript
import { Fade } from "clausters/document";

await editor.importAudio(["kick.wav"], { at: 0, track: drums });
const lane = drums.activeTakeLane;
const kick = lane.regions.item(0);      // the box the import placed
const again = lane.regions.add(2.0, kick.length, kick.content);   // the same take, placed again
again.place(undefined, { position: 4.0 });     // dragged along its track
again.trim({ length: 0.5 });            // its right edge pulled in
again.fadeOut = new Fade(0.1);          // its fade drawn at the corner
again.name = "short kick";
again.level = 0.5;                      // the top of its fade dragged down
again.pan = -0.25;
again.color = "#4a78d0";
again.muted = false;
kick.remove();                          // deleted
```

- `place(lane, position=..., layer=...)` moves a box to another take lane, of
  its track or of another, in one step.
- `trim(position=...)` is the left edge: it moves the start, the length and
  the window into the source together.
- A `Fade` has a `length` in seconds and a `shape` (`"wel"`, equal power, by
  default; `"lin"`, `"exp"`, `"sin"`...).
- `layer` says which of two overlapping boxes is on top.
- `snap` is the box's snap point, in seconds from its start; `lock` holds
  its `position`, its `length` or `everything`; `timebase` says what a tempo
  change does to it (`"time"`, `"beats"`, `"beats_stretched"`). `reverse`,
  `keep_pitch` (`keepPitch`), `pitch` (its transposition in semitones),
  `formants`, `matrix`, `group` and `link` are read here and changed by the
  Region menu's verbs below.
- `multitrack.real_time_stretch` (`realTimeStretch`) is how every box whose
  pitch is not its speed is heard while the multitrack plays: `"vocoder"`,
  the phase vocoder's real-time variant, or `"wsola"`, WSOLA, a simpler
  algorithm at about half the cost and well below in quality. It is the
  Region menu's Real-time stretch, a default of the multitrack set like
  any edit; a render read offline uses the phase vocoder's offline variant
  whatever it says.
- `multitrack.group(regions)`, `ungroup`, `link` and `unique` relate boxes
  to each other, each one step.

## The Region menu

Each entry of the Region menu is a member of the handler. Called with no
regions, a verb acts on the boxes the window holds; `regions=` names others.
The numbers a hand's menu reads off the window (the position cursor, the
nudge value, a form) are arguments here:

```python
editor.select([again])
editor.nudge()                       # one nudge value later
editor.nudge(earlier=True)
editor.nudge(0.25)                   # by a quarter of a second
editor.repeat(3, linked=True)
editor.reverse(regions=[kick])
editor.stretch(2.0, regions=[vocal])  # twice as long, at its pitch
editor.transpose(-3, regions=[vocal]) # three semitones down
editor.keep_formants(True, regions=[vocal])
editor.fade_shape("out", "lin", regions=[kick])
editor.channels("swap")
editor.polarity(channel=1)
editor.strip_silence(-40.0, shortest=0.2)
editor.normalize(-1.0)
editor.group()
editor.timebase("beats")
editor.nudge_value = 0.05            # seconds; 0 is one grid step
```

```javascript
await editor.select([again]);
await editor.nudge();                       // one nudge value later
await editor.nudge(undefined, { earlier: true });
await editor.nudge(0.25);                   // by a quarter of a second
await editor.repeat(3, { linked: true });
await editor.reverse({ regions: [kick] });
await editor.stretch(2.0, { regions: [vocal] });  // twice as long, at its pitch
await editor.transpose(-3, { regions: [vocal] }); // three semitones down
await editor.keepFormants(true, { regions: [vocal] });
await editor.fadeShape("out", "lin", 0, { regions: [kick] });
await editor.channels("swap");
await editor.polarity(1);
await editor.stripSilence(-40, 0.2);
await editor.normalize(-1);
await editor.group();
await editor.timebase("beats");
await editor.setNudgeValue(0.05);           // seconds; 0 is one grid step
```

## Selecting and the Edit menu

What the hand holds is the handler's: `select` marks regions as a click marks
them, and the Edit menu's verbs act on what is marked.

```python
editor.select([again])
print(editor.selected)          # the regions marked, in drawing order
editor.transport.locate(4.25)
editor.split()                  # the box under the cursor, in two
editor.select_all()
editor.quantize()               # onto the grid
editor.copy()
editor.transport.locate(16.0)
editor.paste()                  # at the cursor
editor.unselect()
```

```javascript
await editor.select([again]);
console.log(await editor.selected());   // the regions marked, in drawing order
await editor.transport.locate(4.25);
await editor.split();                   // the box under the cursor, in two
await editor.selectAll();
await editor.quantize();                // onto the grid
await editor.copy();
await editor.transport.locate(16.0);
await editor.paste();                   // at the cursor
await editor.unselect();
```

`join()` joins the marked boxes, and `delete()` and `cut()` take them out. A
join over a box read backwards, at another speed or around a loop renders
that box first, so its edit arrives once the render is written, as a glue's
does. A copy carries the regions whole, and a paste gives each a new
identity.

**The policies the window passes to every verb** are its members:
`editor.ripple` (`"off"`, `"track"`, `"all"`), `editor.overlap` (`"layer"`,
`"replace"`, `"crossfade"`), `editor.follows`, `editor.paste_mode`
(`"merge"`, `"overwrite"`, `"insert"`) and `editor.grid_relative`; on the web
each is read by the same name and set by `setRipple`, `setOverlap`,
`setFollows`, `setPasteMode` and `setGridRelative`. What the tracks' headers
show is `editor.header_controls`, a list of names (`"gain"`, `"mute"`,
`"solo"`, `"automation"`, `"effects"`, `"arm"`, `"monitor"`, `"pan"`, `"width"`, `"lanes"`, `"meter"`); on the
web `headerControls()` and `setHeaderControls(names)`. `delete_time()`,
`insert_time()` and `crop()` (`deleteTime`, `insertTime`, `crop`) act on the
time range and the rows a hand swept.

**A script acts on an area of its own**, with the same policies as
arguments, on the multitrack:

```python
from clausters.document import Area

mt.delete(Area(4.0, 6.0), ripple="all")           # every track, and the markers
mt.insert(Area(8.0, 10.0, tracks=[drums]))
mt.crop(Area.of(drums.active_take_lane.regions))
copied = mt.copy(Area.lanes(0.0, 4.0, [drums, drums.automation.find("gain")]))
missed = mt.paste(copied, 16.0, track=bass, mode="overwrite")
```

```javascript
import { Area } from "clausters/document";

mt.delete(new Area(4.0, 6.0), { ripple: "all" });  // every track, and the markers
mt.insert(new Area(8.0, 10.0, { tracks: [drums] }));
mt.crop(Area.of(drums.activeTakeLane.regions));
const copied = mt.copy(Area.lanes(0.0, 4.0, [drums, drums.automation.find("gain")]));
const missed = mt.paste(copied, 16.0, { track: bass, mode: "overwrite" });
```

Each is one entry of the history. `copy` of regions instead of an area takes
them whole, and with `follows` the stretch of their tracks' curves under
them; `paste` answers, in words, the curve rows that found no curve of their
parameter where they landed.

## Curves, markers and tempo

A curve over a track, or over one region, is a list of `(second, value)`
points and the control it moves: its **port**, one of `gain`, `pan`, `width`
and `mute`. A port's name alone makes the curve the context menu makes, flat
at where the control stands; a curve is found by its port. A mute's curve only
steps. Markers are named points of the timeline, each with a colour of its
own when one is given (`"#rrggbb"`; its `color`, `None` or `undefined` for
the one its place on the ruler gives it), and the tempo map says where the
beats fall.

```python
from clausters.document import Meter, Tempo

fade = drums.automation.add({"port": "gain"}, [(0.0, 1.0), (8.0, 0.2)])
fade.visible = True             # drawn in a row under the track
swell = again.automation.add({"port": "gain"}, [(0.0, 0.2), (0.5, 1.0)])
sweep = drums.automation.add("pan", [(0.0, -1.0), (8.0, 1.0)])
width = drums.automation.add("width")  # flat where the width stands
assert drums.automation.find("pan") is sweep
multitrack.markers.add(8.0, "chorus", "#0090ff")
multitrack.set_tempo(Tempo(at=0.0, tempo=1.6))       # 96 beats a minute
multitrack.set_meter(Meter(at=0.0, beats=3, unit=4))
```

```javascript
import { Meter, Tempo } from "clausters/document";

const fade = drums.automation.add({ port: "gain" }, { points: [[0.0, 1.0], [8.0, 0.2]] });
fade.visible = true;            // drawn in a row under the track
const swell = again.automation.add({ port: "gain" }, { points: [[0.0, 0.2], [0.5, 1.0]] });
const sweep = drums.automation.add("pan", { points: [[0.0, -1.0], [8.0, 1.0]] });
const width = drums.automation.add("width");  // flat where the width stands
console.assert(drums.automation.find("pan") === sweep);
multitrack.markers.add(8.0, "chorus", "#0090ff");
multitrack.setTempo(new Tempo({ at: 0.0, tempo: 1.6 }));    // 96 beats a minute
multitrack.setMeter(new Meter({ at: 0.0, beats: 3, unit: 4 }));
```

The window's own verbs write the same maps
([The tempo and the meter](applications.md#the-tempo-and-the-meter)): over the
change at a beat or as one more, at the position cursor when no beat is given.
The regions fixed on the beats stay on theirs.

```python
editor.set_tempo(1.6, 0.0)                  # beats a second, from beat 0 on
editor.set_tempo(2.0, 16.0)
editor.set_tempo(beat=0.0, ramp=True)       # gradually up to beat 16
editor.set_meter(3, 4, 16.0)                # from the bar that holds beat 16 on
editor.set_tempo(beat=16.0, to=20.0)        # that change moved
editor.remove_tempo(20.0)
```

```javascript
await editor.setTempo(1.6, 0.0);            // beats a second, from beat 0 on
await editor.setTempo(2.0, 16.0);
await editor.setTempo(undefined, 0.0, { ramp: true });     // gradually up to beat 16
await editor.setMeter(3, 4, 16.0);          // from the bar that holds beat 16 on
await editor.setTempo(undefined, 16.0, { to: 20.0 });      // that change moved
await editor.removeTempo(20.0);
```

A region's curve counts its seconds from the region's start. A curve is taken
away with `remove()`, and switched off without taking it away with
`enabled = False`. `strip_ports()` (`stripPorts()`) in `clausters.document`
lists the ports with their ranges and units, and says which only step.

## Bringing files in

`import_audio` and `import_midi` do what File → Import does: each file becomes a
source of the multitrack and a box of its whole length, on `track` or on new
tracks. With `place=False` the files are only sources, listed in the sources
panel, and `place` puts them on the tracks later. `copy=True` copies a sound
file into the multitrack's `audio/` folder first.

```python
sources = editor.import_audio(["pad.wav", "voice.wav"], place=False)
editor.show_panel("sources")
editor.place(sources, at=16.0)          # each on a new track
editor.import_midi(["line.mid"], at=0.0)
print(editor.file_info(sources[0]))     # what the inspector shows
print(editor.analyze(sources[0]))       # Process → Analyze statistics
```

```javascript
const sources = await editor.importAudio(["pad.wav", "voice.wav"], { place: false });
await editor.showPanel("sources");
await editor.place(sources, { at: 16.0 });       // each on a new track
await editor.importMidi(["line.mid"], { at: 0.0 });
console.log(await editor.fileInfo(sources[0]));  // what the inspector shows
console.log(await editor.analyze(sources[0]));   // Process → Analyze statistics
```

`open_source`, `select_source_boxes` and `remove_sources` do what the list's
menu does with the sources they name, and `remove_unused_sources` takes out
the ones nothing reads. `find_source` reads a source whose file is missing from
where the file is now, and with it the other missing ones that are in the same
folder. A source that a box reads stays unless
`boxes=True` (`{ boxes: true }`) removes its boxes too, as one edit. No file on
the disk is touched.

```python
editor.remove_sources(sources[1], boxes=True)
editor.remove_unused_sources()
```

```javascript
await editor.removeSources(sources[1], { boxes: true });
await editor.removeUnusedSources();
```

A part is begun from nothing with `add_notes(track, start, end)` (`addNotes`),
which places an empty box of notes and answers its source, and
`add_notes_track(beside, below=)` (`addNotesTrack`) makes a track that records
notes.

A box of notes opens in the notes editor with `open_roll(region)`
(`openRoll(region)`), as a double click opens it, in the multitrack's history.
It keeps to what that box plays of its sequence; `keep_to_box = False`
(`setKeepToBox(false)`) edits it whole.

## Playing

The transport counts in seconds:

```python
editor.transport.play(0.0, 8.0, looping=True)   # over and over
editor.transport.pause()
editor.transport.play()                 # on from where it paused
editor.transport.stop(0.0)              # and back to the start
print(editor.output)                    # each track's level
```

```javascript
await editor.transport.play(0.0, 8.0, { looping: true });   // over and over
await editor.transport.pause();
await editor.transport.play();          // on from where it paused
await editor.transport.stop(0.0);       // and back to the start
console.log(await editor.output());     // each track's level
```

`stop_at_end()` switches whether a pass stops where the boxes end, and
`transport.wait()` blocks until it stops.

## Recording

An armed track records the device inputs it names, into the `audio` folder
beside the multitrack's file, which has to be saved first; a track of notes
records what is played at the MIDI input, into the `sequences` folder:

```python
editor.record_inputs(voice, [0])        # counted from zero
editor.arm(voice)
editor.monitor(voice, "auto")           # heard while it plays nothing
editor.count_in(1)                      # a bar counted before
editor.punch(4.0, 8.0)                  # kept from 4 to 8 seconds
editor.record()                         # and again to end it
print(editor.recording, editor.armed)
```

```javascript
await editor.recordInputs(voice, [0]);  // counted from zero
await editor.arm(voice);                // asks for the microphone
await editor.monitor(voice, "auto");    // heard while it plays nothing
await editor.countIn(1);                // a bar counted before
await editor.punch(4.0, 8.0);           // kept from 4 to 8 seconds
await editor.record();                  // and again to end it
console.log(await editor.recording(), await editor.armed());
```

A track of notes takes every MIDI input, or the one `editor.midi_input(track,
"MicroLab")` (`midiInput`) names; `host.midi_inputs()` (`midiInputs()`) lists
them, and `Track.midi_input` reads the choice, which is kept in the file.

`editor.midi_output(track, "MIDI Out 1")` (`midiOutput`) plays a track's notes
out of a MIDI output in place of its instrument, and
`editor.region_midi_output("MIDI Out 1", regions=[box])`
(`regionMidiOutput("MIDI Out 1", { regions: [box] })`) a box's own, on any
track; with no name, the instrument again and the track's again.
`host.midi_outputs()` (`midiOutputs()`) lists them, and `Track.midi_output` and
`Region.midi_output` read the choices.

The boxes land a moment after the recording ends, once its files are closed:
`Track.take_lanes` has them then. A `save()` ends a recording under way and
answers once the boxes are in the file; `new_file`, `open_file`, `close_file`
and `close` let it go, its files left in the `audio` folder. `Track.record_safe` and `Track.monitor` are
the track's own and are kept in the file; what is armed is the window's.

## The view

None of these is an edit:

```python
editor.grid = 1.0               # a beat
editor.snap_to_grid = True
editor.ruler = "time"           # or "beats", "samples"
editor.follow = "page"          # or "continuous", "off": the views and the cursor
editor.overview = True          # the strip with the whole multitrack, shown
editor.grid_lines = False       # the grid's lines down the tracks, hidden
editor.view_spectrogram()       # boxes of samples as spectrograms
editor.compact_tracks()         # every track as low as it goes
```

```javascript
await editor.setGrid(1.0);      // a beat
await editor.setSnapToGrid(true);
await editor.setRuler("time");  // or "beats", "samples"
await editor.setFollow("page"); // or "continuous", "off": the views and the cursor
await editor.setOverview(true);  // the strip with the whole multitrack, shown
await editor.setGridLines(false); // the grid's lines down the tracks, hidden
await editor.viewSpectrogram(); // boxes of samples as spectrograms
await editor.compactTracks();   // every track as low as it goes
```

## Effects

A chain is each holder's `effects`, a list of `Effect`s: a def named by its
name in the engine, the values of its controls, and whether it is bypassed.
Setting the list is one step of the history.

```python
from clausters.document import Effect

track.effects = [Effect("eq", values={"gain": -3.0}), Effect("verb")]
region.effects = [Effect("chorus")]
multitrack.master.effects = [Effect("limiter")]
verb = track.effects[1].id      # its id in the chain, for a curve: "fx/<id>"
```

```javascript
import { Effect } from "clausters/document";

track.effects = [new Effect("eq", { values: { gain: -3.0 } }), new Effect("verb")];
region.effects = [new Effect("chorus")];
multitrack.master.effects = [new Effect("limiter")];
const verb = track.effects[1].id;  // its id in the chain, for a curve: "fx/<id>"
```

What plays a track's notes is its `instrument`: a def's name, or an `Effect`
where it has values of its own, which are the controls a note does not say.
With none, the default plays them. A plugin's def is one instrument for the
whole track, and a note's own controls do not reach it.

```python
track.instrument = "pluck"
track.instrument = Effect("pluck", values={"decay": 0.4})
```

```javascript
track.instrument = "pluck";
track.instrument = new Effect("pluck", { values: { decay: 0.4 } });
```

In the chain's verbs a track's instrument is the effect `0`:
`set_effect(0, "decay", 0.2, owner=track)`.

The window's own verbs do what the effects panel does, over the chain of
`owner` (`"master"`, a track or a region) or the one the panel shows:

```python
editor.show_panel("effects")
editor.insert_effect("verb", owner=track)
editor.set_effect(verb, "room", 0.8, owner=track)
editor.bypass_effect(verb, owner=track)
editor.bypass_effects(owner=track)             # the whole chain, or heard again
editor.set_sidechain(duck, track=kick, owner=track)   # listens to another track
editor.copy_effects("master", owner=track)
editor.copy_effect(verb, owner=track)           # one effect, with its settings
editor.paste_effect(owner="master")            # at the end of another chain
editor.replace_effect(verb, "plate", owner=track)  # another def in its place
editor.save_preset(verb, "Big room", owner=track)
editor.load_preset(verb, "Big room", owner=track)
editor.presets("verb")                         # the names its def has
editor.open_effect_editor(verb, owner=track)   # a plugin's own window
editor.set_instrument(track, "pluck")           # what plays the track's notes
```

```javascript
await editor.showPanel("effects");
await editor.insertEffect("verb", { owner: track });
await editor.setEffect(verb, "room", 0.8, { owner: track });
await editor.bypassEffect(verb, undefined, { owner: track });
await editor.bypassEffects(undefined, { owner: track });  // the whole chain, or heard again
await editor.setSidechain(duck, { track: kick, owner: track });  // listens to another track
await editor.copyEffects("master", { owner: track });
await editor.copyEffect(verb, { owner: track });          // one effect, with its settings
await editor.pasteEffect(undefined, { owner: "master" }); // at the end of another chain
await editor.replaceEffect(verb, "plate", { owner: track });  // another def in its place
await editor.savePreset(verb, "Big room", { owner: track });
await editor.loadPreset(verb, "Big room", { owner: track });
await editor.presets("verb");                           // the names its def has
await editor.openEffectEditor(verb, { owner: track });  // a plugin's own window
await editor.setInstrument(track, "pluck");             // what plays the track's notes
```

## Routing

The session's **buses** are the multitrack's `buses`; a track's `feed` is
the bus it plays (a bus track), its `output` the bus its output goes to (`None`,
the master), and its `sends` each a `Send` to a bus at a tap. The master has
a `level` and a `pan` of its own. Each setting is one step of the history.
A bus track plays no regions, so a `feed` set on a track that holds boxes
is refused, as is a box placed on a bus track, a folder or a VCA, with the
reason.

```python
from clausters.document import Send

verb = multitrack.add_bus(2, "Reverb")
returns = multitrack.tracks.add("Reverb")
returns.feed = verb.id
track.sends = [Send(verb.id, tap="pre_fader", level=0.5)]
other.output = verb.id
multitrack.master.level = 0.8
```

```javascript
import { Send } from "clausters/document";

const verb = multitrack.addBus(2, "Reverb");
const returns = multitrack.tracks.add("Reverb");
returns.feed = verb.id;
track.sends = [new Send(verb.id, { tap: "pre_fader", level: 0.5 })];
other.output = verb.id;
multitrack.master.level = 0.8;
```

The window's own verbs do what the mixer does:

```python
editor.show_panel("mixer")
editor.new_bus(track, name="Reverb")
editor.add_send(other, bus, tap="pre_fader", level=0.7)
editor.set_output(other, bus)
editor.solo_exclusive = True
editor.make_group([track, other])
editor.fold()
```

```javascript
await editor.showPanel("mixer");
await editor.newBus(track, { name: "Reverb" });
await editor.addSend(other, bus, { tap: "pre_fader", level: 0.7 });
await editor.setOutput(other, bus);
await editor.setSoloExclusive(true);
await editor.makeGroup([track, other]);
await editor.fold();
```

A track's `output`, and `set_output`, take a bus's id, `None` (`undefined` on
the structure and `null` in the verb, in JavaScript) for its parent, the group
that sums it or the master, `"master"` to go past the group, and `"none"` for a
track heard by its sends alone.

`set_master_width(channels)` (`setMasterWidth`) makes the master one to
eight channels wide, as the choice in its strip does; on the structure it
is the multitrack's `channels`, set like any edit.

`set_meter_tap(track, tap)` (`setMeterTap`) says where a strip's meter
reads it, `"post_fader"`, `"pre_fader"` or `"pre_effects"`, as the button
under the strip's meter does; on the structure it is the track's
`meter_tap` (`meterTap`).

`strip_section(owner, section)` (`stripSection`) opens a section of a strip
over its fader, `"input"`, `"effects"` or `"sends"`, as its icon does, or shows
the fader again with none; the owner is a track or `"master"`, whose strip has
its effects alone. It is the window's state and no edit, and `strip_sections`
(`stripSections()`) lists the ones open.

`make_group(tracks, name=)` (`makeGroup`) makes a group over the tracks
named, or over the tracks held, or an empty one with none held: it sums
them through a bus of its own. `make_folder(tracks, name=)` (`makeFolder`)
makes a folder the same way, a group that does not sum. With `beside=` (a
track) and no tracks, either is made empty beside that track, and
`rename_track(track, name)` (`renameTrack`) names a track, a group or a
folder, an empty name giving its kind's default. `comment_track(track, comment)`
(`commentTrack`) writes free text about a track, as the inspector's *Comment*
does; on the structure it is a track's `comment`. `add_track(beside, below=)`
(`addTrack`) makes a track there: above it, or
with `below` below it and what it holds, in the group that holds it, as a
track's menu does. `set_folder(tracks,
folder)` (`setFolder`) puts tracks in a group or a folder, after the tracks
it holds, or takes each out of the one that holds it with none named.
`folder_sum(folder, sum=)` (`folderSum`) makes a folder a group or a group a
folder: its sum on or off, the other state when `sum` is not given. On the
structure both are a track whose `folder` is set or that has `children`, and
a group's sum is its `route_children` with a bus as its `feed`.

`fold(folder, folded)` folds a folder or unfolds it (the other state when
`folded` is not given; every folder when none is named), and `folded` lists
the folders the window folds. A fold is the window's state and no edit.

`folder_view(folder, view)` (`folderView`) shows a group's or a folder's
`"sum"` or its `"minimap"` on its row, and `summed` lists the ones that show
their sum. `measure_sum(folder)` (`measureSum`) renders what reaches it and
draws that in the place of the peaks added from the boxes, and `measured` lists
those whose measure still holds. Neither is an edit.

`hold_tracks(tracks)` (`holdTracks`) holds tracks by their headers and brings
them into view, and `held_tracks` (`heldTracks()`) lists the ones held.
`move_tracks(tracks, before=)` (`moveTracks`) puts tracks before another, in
the folder it is in, or at the end with none. `hide_tracks(tracks, hidden)`
(`hideTracks`) takes tracks out of sight, with what they hold, or shows them
with `hidden` false, and `show_every_track()` (`showEveryTrack`) shows them
all; on the structure it is a track's `hidden`. A hidden track sounds as it
did. With no tracks named, each acts on those held:

```python
drums = editor.multitrack.tracks[0]
editor.hold_tracks([drums])      # held, and in view
editor.hide_tracks()             # the ones held: out of sight, and heard
editor.show_every_track()
editor.move_tracks([drums])      # after every other track
```

```javascript
const drums = editor.multitrack.tracks.at(0);
await editor.holdTracks([drums]);      // held, and in view
await editor.hideTracks();             // the ones held: out of sight, and heard
await editor.showEveryTrack();
await editor.moveTracks([drums]);      // after every other track
```

## Links and the VCA

A multitrack's `links` are its link sets, each a `LinkSet` of member
tracks and what they share: `edit` (the selection), `height` (their
rows' height in a window), `lanes` (their take lanes shown in a window), `mix` (`"gain"`, `"pan"`, `"mute"`, `"solo"`,
`"sends"`, `"inserts"`), `relative`, and `vca`, the track whose fader,
mute and curve scale the members. A member's fader, send or effect's
control moved by a script moves the others' as a hand's does.

```python
drums = multitrack.add_link([kick, snare], mix=["gain", "mute"])
vca = multitrack.tracks.add("VCA")
multitrack.add_link([kick, snare], edit=False, mix=[], vca=vca)
kick.level = 0.5        # the snare's fader moves by the same ratio
vca.level = 0.5         # both heard at half, their faders where they were
```

```javascript
const drums = multitrack.addLink([kick, snare], { mix: ["gain", "mute"] });
const vca = multitrack.tracks.add("VCA");
multitrack.addLink([kick, snare], { edit: false, mix: [], vca });
kick.level = 0.5;
vca.level = 0.5;
```

The window's verbs make them as the Track menu does:

```python
editor.make_link([kick, snare], name="Drums")
editor.make_vca([kick, snare])
editor.quick_link = True
```

```javascript
await editor.makeLink([kick, snare], { name: "Drums" });
await editor.makeVca([kick, snare]);
await editor.setQuickLink(true);
```

## Rendering

`render` is Process → Render...'s form, its axes named: `scope`
(`"session"`, `"range"` over `span`, `"tracks"`, `"regions"`), `tap`
(`"source"`, `"clip"`, `"pre_fader"`, `"post_strip"`, `"through_master"`,
`"master"`), `destination` (`"file"`, `"file_per_track"`,
`"file_per_region"`, `"in_place"`, `"new_track"`, `"new_lane"`),
`originals` (`"kept"`, `"muted"`, `"removed"`), a `tail` and the `tier` a stretched or transposed box is read with
(`"real_time"`, as heard, by the algorithm `real_time_stretch` chose;
`"offline"`, the phase vocoder's offline variant). It answers the `files`
it wrote, the `sources` they are once they land, and `stretched`, what read
what it stretched (none where nothing was): `{"algorithm": "vocoder",
"variant": "real_time"}` or `"offline"`, or `{"algorithm": "wsola"}`.

What its files are written in is `format` (`"float"`, `"double"`, `"int32"`,
`"int24"`, `"int16"`, `"int8"`), `sample_rate` (`sampleRate`), the `dither` of
16 and 8 bits (`"triangular"` or `"shaped"`) and, for the files of a folder,
`container` (`"wav"`, `"w64"`, `"rf64"`); one file is of the kind its path ends
in. `mixdown` and `stems` take them too. A render that lands on the multitrack
refuses them.

A render that lands on the multitrack mutes or removes only what it took in,
and is refused where a stage it was taken after would be heard twice: a track
rendered `"post_strip"` goes to a `"new_track"`, and `"master"` to a
`"new_track"` or a `"file"`.

```python
editor.mixdown("mix.wav", tail=2.0)                 # File > Export > Mixdown...
editor.mixdown("cd.wav", sample_rate=44100, format="int16", dither="shaped")
editor.stems("stems/")                              # a file per track
editor.render(scope="regions", regions=[box], tap="pre_fader",
              destination="new_track")
editor.glue(list(track.active_take_lane.regions))   # Edit > Glue
editor.freeze(track)                                # a track's menu's Freeze
print(track.frozen)
editor.unfreeze(track)
editor.process(box, [Effect("eq", values={"gain": -3.0})])
print(box.processes)                                # the list, re-editable
editor.process(box, [])                             # the source it read before
editor.clear_processes(box)                         # keep the render alone
```

```javascript
await editor.mixdown("mix.wav", { tail: 2.0 });
await editor.mixdown("cd.wav", { sampleRate: 44100, format: "int16", dither: "shaped" });
await editor.stems("stems/");
await editor.render({ scope: "regions", regions: [box], tap: "pre_fader",
                      destination: "new_track" });
await editor.glue([...track.activeTakeLane.regions]);
await editor.freeze(track);
console.log(track.frozen);
await editor.unfreeze(track);
await editor.process(box, [new Effect("eq", { values: { gain: -3.0 } })]);
console.log(box.processes);
await editor.process(box, []);
await editor.clearProcesses(box);
```

## Time, takes and snapshots

The Track menu's verbs name what they act on: tracks, a span in seconds, a
curve (`Automation`), curve regions, a take lane, a section or a snapshot.
Each is one edit; on the structure they read back as `Track.timebase`,
`record_inputs`, `midi_input`, `midi_output` and `automation_mode`, `Automation.enabled`, `trim` and
`regions`,
`Multitrack.sections`, `chain` and `snapshots`.

```python
editor.track_timebase("beats", [track])
editor.automation_mode("off", [track])
editor.record_inputs(track, [0, 1])                 # counted from zero
editor.enable_curve(curve, False)                   # it drives nothing
editor.arm_curve(curve)                             # a hand on its control writes into it
editor.add_trim(curve)                              # a trim over the curve
editor.coalesce_trims(next(c for c in track.automation if c.trim))
editor.make_curve_region(curve, 0.0, 2.0)
editor.copy_curve_regions(curve.regions, 8.0)
editor.remove_curve(curve)                          # with its points
editor.add_section(0.0, 8.0, "verse")
editor.copy_section(editor.multitrack.sections[0], 16.0)
editor.set_chain([verse, chorus, verse])
editor.play_chain()                                 # a switch: play in that order
editor.flatten_chain()                              # an edit: the timeline is the chain
editor.take_snapshot("rough")
editor.recall_snapshot(editor.multitrack.snapshots[0], ["level"])
editor.show_lanes(track)                            # its lanes as rows
editor.promote(track.take_lanes[1], 2.0, 4.0)       # into the comp
editor.play_lane(track.take_lanes[1])
editor.next_alternate(box)                          # the next take of its span
editor.show_panel("arrange")                       # View > Arrange
editor.explode_lanes(track)
editor.save_template(track, "vocal.cltrack")
editor.add_from_template("vocal.cltrack", name="vocal 2")
```

```javascript
await editor.trackTimebase("beats", [track]);
await editor.automationMode("off", [track]);
await editor.recordInputs(track, [0, 1]);
await editor.addTrim(curve);
await editor.coalesceTrims([...track.automation].find((c) => c.trim));
await editor.makeCurveRegion(curve, 0.0, 2.0);
await editor.copyCurveRegions(curve.regions, 8.0);
await editor.addSection(0.0, 8.0, "verse");
await editor.copySection(editor.multitrack.sections[0], 16.0);
await editor.setChain([verse, chorus, verse]);
await editor.flattenChain();
await editor.takeSnapshot("rough");
await editor.recallSnapshot(editor.multitrack.snapshots[0], ["level"]);
await editor.showLanes(track);
await editor.promote(track.takeLanes.item(1), 2.0, 4.0);
await editor.playLane(track.takeLanes.item(1));
await editor.nextAlternate(box);
await editor.showPanel("arrange");
await editor.explodeLanes(track);
await editor.saveTemplate(track, "vocal.cltrack");
await editor.addFromTemplate("vocal.cltrack", { name: "vocal 2" });
```

## Files and history

```python
with multitrack.history("tidy"):        # one step for the whole block
    for track in multitrack.tracks:
        track.muted = False
editor.undo()
editor.redo()
editor.save()                   # over its file
editor.save("song-2.clmt")      # Save As
```

```javascript
multitrack.history.entry("tidy", () => {   // one step for the whole block
  for (const track of multitrack.tracks) track.muted = false;
});
await editor.undo();
await editor.redo();
await editor.save();            // over its file
await editor.save("song-2.clmt");  // Save As
```

`new_file()`, `open_file(path)` and `close_file()` are the File menu's: the
window lets go of the multitrack it had, which keeps what the window left it
as.

## The handler's members

Beside the members every application shares
([Applications from a script](applications-script.md)):

| Python | JavaScript | What it does |
|---|---|---|
| `multitrack`, `file`, `path` | the same | what the window edits, and its file |
| `transport.play(start, end, looping=...)`, `pause()`, `stop(mark)`, `locate(at)`, `wait()` | `transport.play(start, end, { looping })`, ... | the transport, in seconds |
| `selected`, `select(regions)`, `unselect()` | `selected()`, ... | the boxes the hand holds |
| `split()`, `join()`, `quantize()`, `stop_at_end()`, `metronome()` | `split()`, ... | the Edit and Transport menus |
| `nudge`, `spot`, `spot_stamp`, `duplicate`, `repeat`, `fill`, `mute_regions`, `lock`, `unlock` | `nudge`, `spot`, `spotStamp`, ... | the Region menu: where the boxes are, copies of them, what holds them |
| `trim_to_range`, `trim_start`, `trim_end`, `slip`, `align`, `snap_point` | `trimToRange`, ... | the Region menu: their edges and what they show |
| `split_grid`, `split_transients`, `strip_silence` | `splitGrid`, ... | the Region menu: cuts |
| `fade_shape(side, shape, curve=...)` | `fadeShape(side, shape, curve)` | the Region menu: the shape of their fades |
| `reverse`, `channels`, `polarity`, `normalize` | the same | the Region menu: how they sound |
| `stretch`, `transpose`, `keep_pitch`, `keep_formants` | `stretch`, `transpose`, `keepPitch`, `keepFormants` | Ctrl on an edge, the inspector's Pitch and the Region menu: how long and how high |
| `paste_attributes`, `propagate`, `replace_source` | `pasteAttributes`, ... | the Region menu: from one box to others |
| `group`, `ungroup`, `regroup`, `link`, `unique`, `timebase` | the same | the Region menu: relations, and the timebase |
| `nudge_value` | `nudgeValue()`, `setNudgeValue(seconds)` | how far a nudge and a slip move |
| `grid`, `snap_to_grid`, `grid_lines`, `ruler`, `follow`, `overview` | `grid()`, `setGrid`, ... | the grid, in beats, and whether its lines are drawn, the ruler, how the views follow the cursor, and the strip with everything |
| `import_audio(paths, ...)`, `import_midi(paths, ...)` | `importAudio`, `importMidi` | File → Import |
| `add_notes(track, start, end)`, `add_notes_track(beside, below=...)` | `addNotes`, `addNotesTrack` | the Track menu: an empty box of notes, and a track that records them |
| `place(sources, at=..., track=...)` | `place(sources, { at, track })` | sources placed on the tracks |
| `open_roll(region)` | `openRoll(region)` | a box of notes in the notes editor |
| `analyze(source)`, `file_info(source)` | `analyze`, `fileInfo` | the list of sources |
| `open_source(source)`, `select_source_boxes(sources)`, `remove_sources(sources, boxes=...)` | `openSource`, `selectSourceBoxes`, `removeSources(sources, { boxes })` | the menu of a source in that list |
| `find_source(source, path)` | `findSource` | Find missing file… in that menu |
| `select_unused_sources()`, `remove_unused_sources()` | `selectUnusedSources`, `removeUnusedSources` | the menu of the list |
| `panels`, `show_panel(name)`, `hide_panel(name)`, `toggle_panel(name)` | `panels()`, `showPanel(name)`, ... | the panels, by name: `tracks`, `tempo`, `sources`, `inspector`, `effects`, `arrange`, `markers`, `mixer`, `routing` |
| `set_tempo`, `remove_tempo`, `set_meter`, `remove_meter` | `setTempo`, ... | View → Tempo and Meter |
| `track_timebase`, `automation_mode`, `record_inputs`, `midi_input`, `midi_output`, `region_midi_output`, `record_safe`, `monitor` | `trackTimebase`, ... | the Track menu: a track's axis, curves, inputs and output; and the Region menu's MIDI output |
| `record()`, `recording`, `arm(track, on)`, `armed`, `punch(start, end)`, `count_in(bars)`, `pre_roll(bars)` | `record()`, `recording()`, ... | recording |
| `enable_curve`, `arm_curve`, `curves_armed`, `remove_curve`, `add_trim`, `coalesce_trims`, `make_curve_region`, `copy_curve_regions`, `link_curve_regions`, `unlink_curve_regions`, `dissolve_curve_regions` | `addTrim`, ... | the Track menu: curves |
| `promote`, `play_lane`, `next_alternate`, `move_seam`, `explode_lanes`, `collapse_tracks`, `crop_to_comp`, `show_lanes`, `lanes_shown` | `promote`, ..., `showLanes`, `lanesShown()` | comping |
| `add_section`, `copy_section`, `delete_section`, `set_chain`, `play_chain`, `flatten_chain` | `addSection`, ... | sections and the chain |
| `take_snapshot`, `recall_snapshot`, `remove_snapshot`, `save_template`, `add_from_template` | `takeSnapshot`, ... | mix snapshots and track templates |
| `show_effects(owner, processes=False)` | `showEffects(owner, { processes })` | the effects panel, and the chain it shows: a box's processes with `processes` |
| `render(...)`, `mixdown(path)`, `stems(folder)`, `render_in_place(regions)`, `glue(regions)` | `render({...})`, `mixdown`, `stems`, `renderInPlace`, `glue` | renders: File → Export, Edit, Process → Render... |
| `freeze(track)`, `unfreeze(track)` | the same | a track played from a render of itself |
| `process(region, processes)`, `clear_processes(region)` | `process`, `clearProcesses` | a box's processes, applied offline |
| `insert_effect`, `remove_effect`, `move_effect`, `bypass_effect`, `bypass_effects`, `set_effect`, `copy_effects`, `copy_effect`, `paste_effect`, `replace_effect` | `insertEffect`, ... | a chain's edits, as the panel makes them |
| `set_instrument(track, def_name=None, name=None)` | `setInstrument(track, defName, { name })` | the strip's **Instrument**: what plays the track's notes, the default with no def |
| `set_sidechain(effect, bus=None, track=None, owner=None)` | `setSidechain(effect, { bus, track, owner })` | what an effect listens to: a bus, a track, or with neither its own input |
| `presets(def_name)`, `save_preset(effect, name, owner=None)`, `load_preset(effect, name, owner=None)` | `presets(defName)`, `savePreset(effect, name, { owner })`, `loadPreset(effect, name, { owner })` | an effect's settings kept by name for its def, and an effect set to one |
| `open_effect_editor(effect, owner=None)` | `openEffectEditor(effect, { owner })` | a plugin's own editor, the panel's **Plugin editor** |
| `reset_heights()`, `compact_tracks()` | `resetHeights()`, `compactTracks()` | the View menu |
| `view_wave()`, `view_spectrogram()` | `viewWave()`, `viewSpectrogram()` | how boxes of samples are drawn |
| `output` | `output()` | each track's level, and the samples played as silence |
| `save(path)`, `new_file()`, `open_file(path)`, `close_file()` | the same, in camelCase | the File menu |

The structure of a multitrack is explained at length in the client books:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html). The
example `clients/python/examples/editors/edit_multitrack.py` builds one and
edits it in a window.
