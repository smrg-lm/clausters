# The notes editor from a script

A script drives the notes editor through two objects. The **sequence**
(`EventSequence`) holds the notes as events, each with its own identity; while
a window is open over it, every change made through its events is an edit of
that window, drawn on the roll and undone with `Ctrl+Z`, and every edit by hand
is in the sequence at once. The **handler** (`NotesEditor`) is the window: its
menus, its tools, its transport and what it marks.

The examples are given in Python and in JavaScript. JavaScript spells every
name in camelCase, awaits the handler's members, and sets a handler's property
with `setX(v)`; the sequence's own objects answer at once in both.

## Opening

`open_app` over an `EventSequence` opens the notes editor. A `Timeline` is
rendered into a sequence first:

```python
from clausters import open_app
from clausters.seq import EventSequence, Timeline
from clausters.seq.event import Event

notes = Timeline([
    (0.0, Event(midinote=60, dur=1.0)),
    (1.0, Event(midinote=64, dur=1.0)),
    (2.0, Event(midinote=67, dur=2.0)),
]).render_events()
roll = open_app(notes)
played = open_app(EventSequence(), midi_in=True)    # a MIDI keyboard writes into it
page = open_app(notes, view="score")                # the same sequence as a page
```

```javascript
import { openApp } from "clausters";
import { Event, EventSequence, Timeline } from "clausters/seq";

const notes = await new Timeline([
  [0.0, new Event({ midinote: 60, dur: 1.0 })],
  [1.0, new Event({ midinote: 64, dur: 1.0 })],
  [2.0, new Event({ midinote: 67, dur: 2.0 })],
]).renderEvents();
const roll = await openApp(notes);
const played = await openApp(new EventSequence(), { midiIn: true });   // a MIDI keyboard writes into it
const page = await openApp(notes, { view: "score" });                 // the same sequence as a page
```

`y_axis="hz"` (`yAxis: "hz"`) draws the pitch in hertz, on a log scale,
instead of on keys. `editable=False` (`editable: false`) opens a roll to be
looked at: a press on a note, a key or a verb that would change the notes is
refused and says so on the status line; `plot(notes)` opens one. `roll.sequence`
is the sequence the window edits.

## Reading what it holds

Times are in beats. Each event is a `SeqEvent`: where it is (`at`) and its
keys (`midinote`, `dur`, `amp`, `instrument`...):

```python
for note in notes.events:
    print(note.at, note["midinote"], note["dur"])
first_bar = notes.events.range(0.0, 4.0)    # the events in [0, 4)
print(notes.duration(), "beats")
```

```javascript
for (const note of notes.events) {
  console.log(note.at, note.get("midinote"), note.get("dur"));
}
const firstBar = notes.events.range(0.0, 4.0);   // the events in [0, 4)
console.log(notes.duration(), "beats");
```

`events.at(beat)` answers the events that start exactly there.

The sequence's markers, the ones its ruler shows and its MIDI file keeps, are
`(beat, name, color)` triples in beat order, `name` `None` (`null`) for one
with none and `color` a `"#rrggbb"`, or `None` for the one its place on the
ruler gives it (a MIDI file keeps no colour). Setting a list of them, or of
`(beat, name)` pairs, in any order, is one edit:

```python
print(notes.markers)
notes.markers = [(0.0, "intro", "#30a46c"), (16.0, "verse")]
```

```javascript
console.log(notes.markers);
notes.markers = [[0.0, "intro", "#30a46c"], [16.0, "verse"]];
```

Its meters are `(measure, beats, unit)` triples, the measures counted from
zero, and its tempo is a `TempoMap`. The window's verbs change either at a beat
([The tempo and the meter](applications.md#the-tempo-and-the-meter)):

```python
notes.meters = [(0, 3, 4), (4, 4, 4)]       # 3/4, and 4/4 from the fifth bar on
editor.set_tempo(1.5, 0.0)                  # beats a second, from beat 0 on
editor.set_meter(7, 8, 20.0)                # from the bar that holds beat 20 on
```

```javascript
notes.meters = [[0, 3, 4], [4, 4, 4]];      // 3/4, and 4/4 from the fifth bar on
await editor.setTempo(1.5, 0.0);            // beats a second, from beat 0 on
await editor.setMeter(7, 8, 20.0);          // from the bar that holds beat 20 on
```

## Notes

A note on the roll is an event of the sequence, so what a hand does to a note
is a change to its event. Each line below is one step of the window's history:

```python
note = notes.events.add(3.0, {"midinote": 72, "dur": 1.0})  # drawn with the pencil
note.at = 3.5                   # dragged later
note["midinote"] = 71           # dragged down a step
note["dur"] = 0.5               # its right edge pulled in
note["amp"] = 0.3               # its velocity
notes.events[0].remove()        # erased
```

```javascript
const note = notes.events.add(3.0, { midinote: 72, dur: 1.0 });  // drawn with the pencil
note.at = 3.5;                  // dragged later
note.set("midinote", 71);       // dragged down a step
note.set("dur", 0.5);           // its right edge pulled in
note.set("amp", 0.3);           // its velocity
notes.events.item(0).remove();  // erased
```

Moving `midinote` moves the `freq` the event holds with it, as a drag does.
`notes.split(events, at)` cuts notes in two at a beat, and `notes.join(events)`
makes notes of one line go on into each other with no new attack.

A note names the def it plays with in `instrument` (`default` when it names
none). The applications' engine has the defs kept in the project and in the
user's folder, so a def the script sent to its own server on this machine
plays; a name that is nowhere is said on the window's status line.

## Selecting and the Edit menu

What the hand holds is the handler's: `select` marks events as a click marks
them, and the menus' verbs act on what is marked.

```python
roll.select([note])
print(roll.selected)            # the events marked, in beat order
roll.step_up()                  # a semitone, or a step of the key in notation mode
roll.octave_down()
roll.select_pitch()             # every note of the same pitch
roll.quantize()                 # onto the grid
roll.locate(2.5)
roll.split()                    # what is held at the cursor, in two
roll.copy()
roll.unselect()
```

```javascript
await roll.select([note]);
console.log(await roll.selected());     // the events marked, in beat order
await roll.stepUp();            // a semitone, or a step of the key in notation mode
await roll.octaveDown();
await roll.selectPitch();       // every note of the same pitch
await roll.quantize();          // onto the grid
await roll.locate(2.5);
await roll.split();             // what is held at the cursor, in two
await roll.copy();
await roll.unselect();
```

`join()`, `unjoin()`, `select_channel()`, `select_voice()` and
`select_staff()` are the Edit menu's too, and `paste()`, `cut()` and
`delete()` the clipboard's.

## Curves

A curve over the sequence moves a control of the notes on a channel; a curve
over one note is that note's own, as MPE gives a note its bend:

```python
level = notes.automation.add({"control": "amp", "channel": 0}, [(0.0, 0.02), (4.0, 0.4)])
note.automation.add({"bend": True}, [(0.0, 0.0), (0.4, 2.0)])
roll.add_curve("cc1")           # the modulation wheel, in a lane under the roll
roll.lane = "velocity"          # the lane shown
```

```javascript
const level = notes.automation.add({ control: "amp", channel: 0 }, { points: [[0.0, 0.02], [4.0, 0.4]] });
note.automation.add({ bend: true }, { points: [[0.0, 0.0], [0.4, 2.0]] });
await roll.addCurve("cc1");     // the modulation wheel, in a lane under the roll
await roll.setLane("velocity"); // the lane shown
```

`add_note_curve(kind)` gives each marked note a curve of its own, and
`remove_curve()` takes away the one shown.

## Notation mode

The roll shows a sequence as it is played or as the page it reads as, and
`mode` says which. `notation_mode()` goes to the page, saying what it needs and
the sequence does not; there the Notation menu writes on what is marked:

```python
print(roll.mode)                        # "events" or "notation"
roll.notation_mode(meter="3/4", key="Bb", division=16)   # no note moves
roll.slur()
roll.staccato()
roll.dynamic("mf")
roll.voice = (0, 1)                     # staff 0, voice 1: where a drawn note goes
roll.notation_mode(False)
```

```javascript
console.log(await roll.mode());         // "events" or "notation"
await roll.notationMode(true, { meter: "3/4", key: "Bb", division: 16 });   // no note moves
await roll.slur();
await roll.staccato();
await roll.dynamic("mf");
await roll.setVoice([0, 1]);            // staff 0, voice 1: where a drawn note goes
await roll.notationMode(false);
```

`tie()`, `slur_join()`, `tenuto()`, `accent()`, `marcato()`, `breath()` and
`pedal()` are its other entries; `writing` says whether the parts write their
polyphony in `"voices"` or with `"ties"`. `to_midi(spec)` is a copy written for
MIDI 1.0, MPE or 2.0, which has no notation mode, and `to_events()` a copy that is
a sequence. `sequence.notated(...)` is a copy written as its page, every note
where it is written.

## Playing

The transport counts in beats:

```python
roll.play(0.0)
roll.pause()
roll.resume()
roll.stop()                     # and back to where it started
roll.transport.span = (0.0, 4.0)    # the band the space bar plays
roll.transport.loop()           # over the span
roll.end = "contents"           # a pass stops where the notes end
```

```javascript
await roll.play(0.0);
await roll.pause();
await roll.resume();
await roll.stop();              // and back to where it started
await roll.transport.setSpan([0.0, 4.0]);   // the band the space bar plays
await roll.transport.loop();    // over the span
await roll.setEnd("contents");  // a pass stops where the notes end
```

## Recording

`record()` writes what is played at the MIDI input into the sequence, from
where the transport starts, and again ends it; `arm()` lets it be heard
without recording:

```python
editor.set_midi_input("MicroLab")       # one input by name; none given, every one
editor.arm(True)                        # what comes in is heard
editor.locate(4.0)
editor.record()                         # and again to end it
print(editor.recording, editor.armed)
```

```javascript
await editor.setMidiInput("MicroLab");  // one input by name; none given, every one
await editor.arm(true);                 // what comes in is heard
await editor.locate(4.0);
await editor.record();                  // and again to end it
console.log(await editor.recording(), await editor.armed());
```

`editor.set_midi_output("MIDI Out 1")` (`setMidiOutput`) plays the roll, and
what comes in, out of a MIDI output in place of the notes' instruments, and
with no name goes back to them; `editor.midi_output` (`midiOutput()`) reads it.
A score's editor has the two.

`host.midi_inputs()` and `host.midi_outputs()` (`midiInputs()`,
`midiOutputs()`) list the ports there are. The notes are
in `editor.sequence` when it ends, one step of the history. A
page is refused: `arm` raises `ValueError` (a `RangeError` in JavaScript).

## How a hand edits, and the view

None of these is an edit:

```python
roll.tool = "draw"              # "select", "draw", "erase", "split" or "stretch"
roll.grid = 0.5                 # an eighth
roll.snap_to_grid = True
roll.monophonic = True          # one note at a time in a line
roll.keep_to_box = False        # of a box of a multitrack: the whole sequence
roll.channel = 0                # the channel a drawn note lands on
roll.show_panel("events")      # the inspector and the list of events
```

```javascript
await roll.setTool("draw");     // "select", "draw", "erase", "split" or "stretch"
await roll.setGrid(0.5);        // an eighth
await roll.setSnapToGrid(true);
await roll.setMonophonic(true); // one note at a time in a line
await roll.setKeepToBox(false); // of a box of a multitrack: the whole sequence
await roll.setChannel(0);       // the channel a drawn note lands on
await roll.showPanel("events");   // the inspector and the list of events
```

The `display` panel and `set_display(...)` say how the roll draws what the
sequence holds beyond its boxes (slurs, marks, the lanes under it):
`velocities` is `"curve"` or `"bars"`, and `lane_height` the lane's height in
pixels, 0 for its share of the roll.

## Files and history

```python
with notes.history("a line"):   # one step for the whole block
    for beat in range(4):
        notes.events.add(4.0 + beat, {"midinote": 60 + beat, "dur": 1.0})
roll.undo()
roll.save("line.clseq")         # the window's File > Save: its file from now on
print(notes.left_out("line.mid"))   # what MIDI has no word for
notes.save("line.mid")          # a copy of it as it is played
notes.save("line.mei")          # and as it is written
```

```javascript
notes.history.entry("a line", () => {   // one step for the whole block
  for (let beat = 0; beat < 4; beat++) {
    notes.events.add(4.0 + beat, { midinote: 60 + beat, dur: 1.0 });
  }
});
await roll.undo();
await roll.save("line.clseq");  // the window's File > Save: its file from now on
console.log(notes.leftOut("line.mid"));   // what MIDI has no word for
await notes.save("line.mid");   // a copy of it as it is played
await notes.save("line.mei");   // and as it is written
```

`new_file()`, `open_file(path)`, `close_file()` and `save(path)` are the File
menu's: `open_file` reads a Standard MIDI File, a MIDI 2.0 Clip File, a
sequence's own file or a score, and `save` writes the window's file, or the one
named, which is then the window's when it is of its own kind and a copy
otherwise. A sequence's own `save` writes the kind of file its path's extension
names and leaves the window as it was; `left_out(path)` says, a clause each, what
that kind has no place for.

## The handler's members

Beside the members every application shares
([Applications from a script](applications-script.md)):

| Python | What it does |
|---|---|
| `sequence`, `mode` | what the roll edits, and whether it is `"midi"` or `"notation"` |
| `play(beat)`, `pause()`, `resume()`, `stop()`, `locate(beat)`, `playing`, `end`, `transport` | the transport, in beats |
| `selected`, `select(events)`, `unselect()` | the notes marked |
| `tool`, `grid`, `snap_to_grid`, `grid_lines`, `monophonic`, `keep_to_box`, `channel`, `ruler`, `follow`, `overview` | how a hand edits, how the roll follows the cursor, and the strip with everything |
| `set_tempo(...)`, `remove_tempo(beat)`, `set_meter(...)`, `remove_meter(beat)` | View → Tempo and Meter |
| `split()`, `join()`, `unjoin()`, `quantize()`, `stop_at_end()`, `metronome()` | the Edit and Transport menus |
| `record()`, `recording`, `arm(on)`, `armed` | recording what is played |
| `step_up()`, `step_down()`, `octave_up()`, `octave_down()` | transpositions |
| `select_pitch()`, `select_channel()`, `select_voice()`, `select_staff()` | selections by what notes share |
| `add_curve(kind)`, `add_note_curve(kind)`, `remove_curve()`, `lane` | the curves and the lane shown |
| `mode`, `notation_mode(on, meter=..., key=..., division=..., tuplets=..., writing=...)` | Notation → Notation mode |
| `voice`, `scope`, `color_by`, `writing` | notation mode's view and writing |
| `slur()`, `slur_join()`, `tie()`, `staccato()`, `tenuto()`, `accent()`, `marcato()`, `breath()`, `pedal()`, `dynamic(name)` | the Notation menu |
| `to_midi(spec)`, `to_events()` | the conversions, as copies |
| `panels`, `show_panel(name)`, `hide_panel(name)`, `toggle_panel(name)` | the panels, by name: `events`, `display`, `tempo` |
| `display`, `set_display(...)` | the display settings |
| `new_file()`, `open_file(path)`, `close_file()`, `save(path)` | the File menu |

JavaScript calls `x()` to read a property and `setX(v)` to set it.

The client books explain sequences and their events at length:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html). The
example `clients/python/examples/editors/edit_notes.py` builds a sequence and
edits it on a roll.
