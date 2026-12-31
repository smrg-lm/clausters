# The score editor from a script

A script drives the score editor through two objects. The **symbolic score**
(`Score`) holds the notation; while a window is open over it, `score.sheet()`
and `score.mei()` read what the window shows, and an operation applied to it
is an edit of that window, engraved there and undone with `Ctrl+Z`. The
**handler** (`ScoreEditor`) is the window: note entry, the verbs over what is
selected, the page, the transport and the file.

The examples are given in Python and in JavaScript. JavaScript spells every
name in camelCase, awaits the handler's members, and sets a handler's property
with `setX(v)`.

## Opening

```python
from clausters import open_app
from clausters.notation import Score

score = Score.read("song.mei")          # MEI, MusicXML, ABC or Plaine & Easie
editor = open_app(score)
blank = open_app(app="score")           # no score yet
```

```javascript
import { openApp } from "clausters";
import { Score } from "clausters/notation";

const score = await Score.read("song.mei");   // MEI, MusicXML, ABC or Plaine & Easie
const editor = await openApp(score);
const blank = await openApp(null, { app: "score" });   // no score yet
```

`open_app(sequence, view="score")` (`{ view: "score" }`) opens a sequence of
notes on a page: the score editor over the sequence, which an edit on the page
changes only where it changed the page. `editable=False` (`editable: false`)
opens a page to be looked at: every verb that would change the score is
refused and says why, note entry stays off and a note does not drag, while
selecting, the layout and playing work as ever; `plot(notes, view="score")`
opens one, in the continuous layout. `editor.score` is the score the window
edits.

## Reading what it holds

The model is a **sheet**: staves of voices of items, each item a note, a chord
or a rest with an id, its pitches and its written value as a fraction of a
whole note:

```python
sheet = score.sheet()
for item in sheet["staves"][0]["voices"][0]["items"]:
    print(item["id"], item.get("pitches"), item["dur"])
print(editor.selected)          # the items selected, by id
print(score.mei()[:80])         # the score as MEI
```

```javascript
const sheet = score.sheet();
for (const item of sheet.staves[0].voices[0].items) {
  console.log(item.id, item.pitches, item.dur);
}
console.log(await editor.selected());   // the items selected, by id
console.log(score.mei().slice(0, 80));  // the score as MEI
```

## Writing notes as a hand does

A hand writes with the edit cursor in note entry, and so does a script: `write`
puts a note of the value chosen at the cursor and moves it on.

```python
editor.entry = True             # note entry, as N
editor.value = (1, 8)           # eighths
for pitch in "CEGC":
    editor.write(pitch)         # the nearest to the note before
editor.chord("E")               # added to the chord just written
editor.dotted = True
editor.next_accidental = 1      # a sharp, for the next note only
editor.write("F")
editor.enter_rest()
editor.bar_right()              # the cursor to the next bar
editor.dotted = False
editor.value = (1, 4)
editor.tuplet(3)                # a quarter in three eighths: the cursor on its first rest
editor.write("D")               # and what is written next fills it
editor.staff_down()
editor.entry_voice(2)           # voice 2 from here on
editor.entry = False
```

```javascript
await editor.setEntry(true);    // note entry, as N
await editor.setValue([1, 8]);  // eighths
for (const pitch of "CEGC") await editor.write(pitch);   // the nearest to the note before
await editor.chord("E");        // added to the chord just written
await editor.setDotted(true);
await editor.setNextAccidental(1);   // a sharp, for the next note only
await editor.write("F");
await editor.enterRest();
await editor.barRight();        // the cursor to the next bar
await editor.setDotted(false);
await editor.setValue([1, 4]);
await editor.tuplet(3);         // a quarter in three eighths: the cursor on its first rest
await editor.write("D");        // and what is written next fills it
await editor.staffDown();
await editor.entryVoice(2);     // voice 2 from here on
await editor.setEntry(false);
```

`cursor_left`, `cursor_right`, `bar_left` and `staff_up` are the cursor's other
moves.

## Writing at a place

Without moving the cursor, an operation of the model writes at a time or on an
item by its id. `pitch(step, octave, alter)` spells a pitch, its step in lower
case:

```python
from clausters.notation import pitch

items = score.sheet()["staves"][0]["voices"][0]["items"]
first, second = items[0]["id"], items[1]["id"]
score.apply({"op": "enter", "dur": [1, 4], "at": [1, 1],
             "pitches": [pitch("g", 4)]})               # a quarter G at the second bar of 4/4
score.apply({"op": "set_pitches", "id": first, "pitches": [pitch("d", 4), pitch("f", 4, 1)]})
score.apply({"op": "set_dur", "id": first, "dur": [1, 2]})
score.apply({"op": "move_steps", "id": first, "steps": 2})
score.apply({"op": "silence", "id": second})            # a rest of the same length
score.apply({"op": "delete", "id": second})             # out, and what follows moves earlier
```

```javascript
import { pitch } from "clausters/notation";

const items = score.sheet().staves[0].voices[0].items;
const [first, second] = [items[0].id, items[1].id];
score.apply({ op: "enter", dur: [1, 4], at: [1, 1],
              pitches: [pitch("g", 4)] });              // a quarter G at the second bar of 4/4
score.apply({ op: "set_pitches", id: first, pitches: [pitch("d", 4), pitch("f", 4, 1)] });
score.apply({ op: "set_dur", id: first, dur: [1, 2] });
score.apply({ op: "move_steps", id: first, steps: 2 });
score.apply({ op: "silence", id: second });             // a rest of the same length
score.apply({ op: "delete", id: second });              // out, and what follows moves earlier
```

- `enter` writes over a stretch of a voice and moves nothing else, as note
  entry does; `at` is in whole notes from the start, and `staff`, `voice` and
  `chord` say where and how. `insert` writes after an item (`after`) and adds
  its time.
- `tuplet` divides an item in its own time (`num`, and `numbase` for a
  proportion of its own), an item of a tuplet too; `enter` over its rests takes
  what a value lasts there, `[1, 12]` for an eighth of a triplet, and goes on
  tied into what follows where it is longer than what is left.
- `excerpt` answers the passage some items are, as a sheet, and `paste` writes
  a sheet over the score at a time.
- Each operation is one step of the history, and one that is refused answers
  `False` and changes nothing.
- `ops()` (in `clausters.notation.sheet`; `clausters/notation` in JavaScript)
  lists every operation with what it needs: ties, marks,
  spanners, measures, meters, keys, clefs, staves and the page's texts among
  them.

## The verbs over the selection

Each menu entry and palette entry is a member of the handler, and acts on what
is selected, by hand or with `select`, which takes what `selected` answers:
the items' ids, and the page's id of what is no item (`"a-slur-2-11"`, the
slur from item 2 to item 11):

```python
editor.select([sheet["staves"][0]["voices"][0]["items"][0]["id"]])
editor.move(1)                  # a step up along the staff
editor.articulation("stacc")
editor.dynamic("mf")
editor.ornament("trill")
editor.accidental(-1)           # a flat, printed whatever the key says
editor.tie()
editor.change_value(1, 8)       # an eighth, with a rest after it if it was longer
editor.spanner("slur")
editor.lyric("la-")
editor.voice()                  # into the other voice of the staff
if not editor.delete():
    print(editor.refused)       # why, as the status line says it
```

```javascript
await editor.select([sheet.staves[0].voices[0].items[0].id]);
await editor.move(1);           // a step up along the staff
await editor.articulation("stacc");
await editor.dynamic("mf");
await editor.ornament("trill");
await editor.accidental(-1);    // a flat, printed whatever the key says
await editor.tie();
await editor.changeValue(1, 8); // an eighth, with a rest after it if it was longer
await editor.spanner("slur");
await editor.lyric("la-");
await editor.voice();           // into the other voice of the staff
if (!(await editor.delete())) {
  console.log(editor.refused);  // why, as the status line says it
}
```

Over the selection too: `scale`, `change_dot`, `tuplet`, `grace`, `clear_marks`, `silence`,
`mark`, `beat_repeat`, `control` and `set_clef`; and `copy`, `cut` and `paste`,
which write what was copied over what is there, at the cursor in note entry or
where the selection starts.

## Measures, staves and transformations

These act on the measures or the staves the selection covers, except that in
note entry `insert_measures` adds them at the cursor's:

```python
editor.insert_measures(2, after=True)
editor.set_meter(3, 4)
editor.set_beam_groups([1, 2])      # a beam to the first quarter and one to the rest
editor.set_key("D")
editor.set_barline("end")
editor.set_ending("1")
editor.set_staff(label="Flute", abbr="Fl.")
editor.transform("transpose", semitones=12)   # everything, with nothing selected
```

```javascript
await editor.insertMeasures(2, { after: true });
await editor.setMeter(3, 4);
await editor.setBeamGroups([1, 2]);      // a beam to the first quarter and one to the rest
await editor.setKey("D");
await editor.setBarline("end");
await editor.setEnding("1");
await editor.setStaff({ label: "Flute", abbr: "Fl." });
await editor.transform("transpose", { semitones: 12 });   // everything, with nothing selected
```

`remove_measures`, `set_break`, `navigation`, `measure_repeat`, `multirests`
and `group` are the others; `transform` also takes `"invert"`, `"retrograde"`
and `"stretch"`.

## The page

```python
editor.set_text("title", "Eight bars")
editor.set_text("composer", "Anonymous")
editor.set_page("A4", landscape=True)
editor.layout = "continuous"    # one long system, or "page"
```

```javascript
await editor.setText("title", "Eight bars");
await editor.setText("composer", "Anonymous");
await editor.setPage("A4", { landscape: true });
await editor.setLayout("continuous");   // one long system, or "page"
```

## Playing

Beats are quarter notes:

```python
editor.play()                   # from the start, the page's cursor following
editor.pause()
editor.resume()
editor.stop()
editor.play(0.0, range=(0.0, 8.0), looping=True)
```

```javascript
await editor.play();            // from the start, the page's cursor following
await editor.pause();
await editor.resume();
await editor.stop();
await editor.play(0.0, { range: [0.0, 8.0], looping: true });
```

## Files and history

```python
editor.undo()
print(editor.unsaved)
editor.save()                   # MEI, over its file
editor.save("song-2.mei")
editor.export("song.mid")       # rendered: a Standard MIDI File, or a clip for .midi2
```

```javascript
await editor.undo();
console.log(await editor.unsaved());
await editor.save();            // MEI, over its file
await editor.save("song-2.mei");
await editor.export("song.mid");    // rendered: a Standard MIDI File, or a clip for .midi2
```

`new_file()`, `open_file(path)` and `close_file()` are the File menu's, and
`has_document` says whether the window has a score.

## The handler's members

Beside the members every application shares
([Applications from a script](applications-script.md)), each in camelCase in
JavaScript:

| Members | What they do |
|---|---|
| `score`, `selected`, `select(items)`, `refused` | what the window edits, what is selected, and why the last verb was refused |
| `entry`, `value`, `dotted`, `rest`, `next_accidental`, `write`, `chord`, `enter_rest`, `entry_voice` | note entry |
| `cursor_left`, `cursor_right`, `bar_left`, `bar_right`, `staff_up`, `staff_down`, `select_left`, `select_right` | the cursor and the selection's moves |
| `move`, `scale`, `change_value`, `change_dot`, `articulation`, `dynamic`, `ornament`, `grace`, `accidental`, `clear_marks`, `tie`, `silence`, `delete`, `voice`, `mark`, `lyric`, `beat_repeat`, `control`, `set_clef`, `spanner`, `beam` | over the selection |
| `insert_measures`, `remove_measures`, `set_barline`, `set_break`, `set_meter`, `set_beam_groups`, `set_key`, `set_ending`, `navigation`, `measure_repeat`, `multirests` | over the measures |
| `set_staff`, `group` | over the staves |
| `transform(name, ...)`, `operate(op)` | a transformation, and any operation of the model |
| `set_page`, `page`, `layout`, `set_text` | the page |
| `play`, `pause`, `resume`, `stop`, `playing`, `transport`, `stop_at_end`, `metronome`, `set_midi_output`, `midi_output` | the transport, and the MIDI output it plays out of |
| `new_file`, `open_file`, `close_file`, `save`, `export`, `unsaved`, `has_document` | the File menu |

The client books explain the symbolic score and its model at length:
[Python](https://clausters-python.readthedocs.io/en/latest/document.html) and
[JavaScript](https://clausters-web.readthedocs.io/en/latest/document.html).
