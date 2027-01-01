# The audio editor from a script

`open_app` over a `SoundFile` opens the audio editor and answers its handler,
an `AudioEditor`. Each member of the handler is one call to the application:
an edit returns once it is made, renders and all, and a read asks the
application again each time. The take is a list of spans of files that are
never written over, so an edit renders new samples into the application's
working folder, an undo goes back to the list before, and the file on the disk
changes only when it is saved.

The examples are given in Python and in JavaScript. JavaScript spells every
name in camelCase, awaits every member, and sets a property with `setX(v)`.

## Opening

```python
from clausters import SoundFile, open_app

editor = open_app(SoundFile.open("take.wav"))
blank = open_app(SoundFile.empty(2, 0, 48000.0))    # stereo silence, written on its first save
empty = open_app(app="audio")                       # no file yet
```

```javascript
import { SoundFile, openApp } from "clausters";

const editor = await openApp(await SoundFile.open("take.wav"));
const blank = await openApp(SoundFile.empty(2, 0, 48000.0));   // stereo silence, written on its first save
const empty = await openApp(null, { app: "audio" });           // no file yet
```

The editor keeps a list of open files and shows one, the file in focus; every
member acts on that one.

```python
editor.open_file(["other.wav", "third.flac"])     # added to the list, the last in focus
editor.focus_file(0)
print([f.path for f in editor.files])
editor.close_file(2)                              # or several: close_file([1, 2])
editor.new_file(1, 44100.0)                       # File → New
```

```javascript
await editor.openFile(["other.wav", "third.flac"]);   // added to the list, the last in focus
await editor.focusFile(0);
console.log((await editor.files()).map((f) => f.path));
await editor.closeFile(2);                            // or several: closeFile([1, 2])
await editor.newFile(1, 44100.0);                     // File → New
```

## Reading what it holds

```python
print(editor.sample_rate, editor.cursor)
print(editor.file_info())       # the inspector: format, rate, channels, length
stats = editor.analyze()        # Process → Analyze statistics
print(stats["loudness"]["integrated"], "LUFS")
for part in editor.parts:       # what the take is made of now
    print(part["path"], part["start"], part["frames"])
take, version = editor.read()   # the take as it is now, as a sound file
```

```javascript
console.log(await editor.sampleRate(), await editor.cursor());
console.log(await editor.fileInfo());   // the inspector: format, rate, channels, length
const stats = await editor.analyze();   // Process → Analyze statistics
console.log(stats.loudness.integrated, "LUFS");
for (const part of await editor.parts()) {  // what the take is made of now
  console.log(part.path, part.start, part.frames);
}
const [take, version] = await editor.read();   // the take as it is now, as a sound file
```

`read()` leaves the document as it was: its file, its dirty mark and its
history.

## Selecting and editing

What a hand selects with a drag, the script sets as the transport's span, in
seconds; the Edit and Process menus act on it:

```python
editor.transport.span = (1.0, 2.5)      # from 1 s to 2.5 s, every channel
editor.copy()
editor.transport.locate(6.0)
editor.paste()                  # at the cursor, which goes to its end
editor.transport.span = (0.0, 0.5)
editor.mix()                    # what was copied, added to what is there
editor.reverse()
editor.gain(-3.0)               # 3 dB lower
editor.normalize(-1.0)          # its loudest sample at -1 dB
editor.transport.span = (3.0, 3.2)
editor.delete()
editor.select_all()
editor.cut()
editor.undo()
```

```javascript
await editor.transport.setSpan([1.0, 2.5]);   // from 1 s to 2.5 s, every channel
await editor.copy();
await editor.transport.locate(6.0);
await editor.paste();           // at the cursor, which goes to its end
await editor.transport.setSpan([0.0, 0.5]);
await editor.mix();             // what was copied, added to what is there
await editor.reverse();
await editor.gain(-3.0);        // 3 dB lower
await editor.normalize(-1.0);   // its loudest sample at -1 dB
await editor.transport.setSpan([3.0, 3.2]);
await editor.delete();
await editor.selectAll();
await editor.cut();
await editor.undo();
```

The take's own channels are put in another order, or made fewer or more, over
all of it and whatever is selected:

```python
editor.swap_channels()                  # left and right, of a stereo take
editor.channel_matrix([1, 0])           # the same, by which channel each one is
editor.channel_matrix([0, 1, -1])       # a third channel, silent
editor.channel_matrix([[0.7, 0.3]])     # one channel, by the gain of each
editor.undo()
editor.to_mono()                        # the average of them all
```

```javascript
await editor.swapChannels();                // left and right, of a stereo take
await editor.channelMatrix([1, 0]);         // the same, by which channel each one is
await editor.channelMatrix([0, 1, -1]);     // a third channel, silent
await editor.channelMatrix([[0.7, 0.3]]);   // one channel, by the gain of each
await editor.undo();
await editor.toMono();                      // the average of them all
```

The whole take is taken to another sample rate or bit depth, each one step:

```python
editor.resample(44_100)
editor.convert_bit_depth("int16", dither="shaped")   # and what a save writes
```

```javascript
await editor.resample(44_100);
await editor.convertBitDepth("int16", { dither: "shaped" });   // and what a save writes
```

What was copied stays available in every audio editor of the program, so a
copy in one file and a paste in another moves samples between them. A copy of
one channel goes on every channel of the file, one of several into a file of one
is their average, and otherwise the channels go one by one from the first. A mix
needs the same sample rate.
`selected` reads the selection as a `Segment` over the file (its `start` a
frame), and `select(segment)` sets it.

## Editing a region of the spectrum

A region is a stretch of time by a band of frequencies, in seconds and hertz,
with a shape inside it where one is given. What the box and the lasso select
over the spectrogram, a script selects by its figures:

```python
editor.select_region(1.0, 2.5, 4000, 6000)
editor.spectral_attenuate(db=12)
editor.spectral_erase()
editor.undo()
editor.select_region(3.10, 3.12)        # every frequency: a click
editor.spectral_fill()
editor.set_spectral(tool="brush", paint="erase", brush=24)   # for the hand
print(editor.region, editor.spectral)

editor.select_region(1.0, 2.5, 4000, 6000)
print(editor.measure_region()["channels"][0]["rms"])
editor.hear_region(True)                # alone, as the take plays
editor.transport.play()
editor.cut()                            # out of the take, on the clipboard
```

```javascript
await editor.selectRegion(1.0, 2.5, { low: 4000, high: 6000 });
await editor.spectralAttenuate({ db: 12 });
await editor.spectralErase();
await editor.undo();
await editor.selectRegion(3.10, 3.12);  // every frequency: a click
await editor.spectralFill();
await editor.setSpectral({ tool: "brush", paint: "erase", brush: 24 });   // for the hand
console.log(await editor.region(), await editor.spectral());

await editor.selectRegion(1.0, 2.5, { low: 4000, high: 6000 });
console.log((await editor.measureRegion()).channels[0].rms);
await editor.hearRegion(true);          // alone, as the take plays
await editor.transport.play();
await editor.cut();                     // out of the take, on the clipboard
```

Undo leaves the region selected, for the next edit of it. `mask` is a shape inside the region: rows of cells, true or false, from
the lowest frequency up. `db` and `window` are the panel's where a call does
not say them. `measure_region` answers, for each channel an edit acts on, its
`peak`, its `rms` and its `energy` over the region's time, all linear, and
`region["statistics"]` is that again while the region and the take are the same.

## Drawing, and putting a file in

What a hand draws, a script draws too, and each is the same edit and one
step of the history. `draw` is a freehand stroke (`Alt` and a drag) through
points, each a frame and a value in the order drawn: between two points the
samples are the straight line from one to the next, as the hand's stroke
writes them. `move_sample` is a sample moved (`Ctrl` and a drag). `insert`
puts a span of a file in at a frame, as a paste of it would: a `Segment` over
a `SoundFile` (its `start` a frame of the file, its `duration` seconds), and
what was there comes later. No sample crosses: samples a script computes go
in through a file it writes.

```python
from clausters.segments import Segment
from clausters.soundfile import SoundFile

editor.draw([(4800, 0.0), (5000, 0.8), (5200, 0.0)])   # on the first channel
editor.move_sample(9600, -0.5, channel=1)
other = SoundFile.open("/takes/other.wav")
editor.insert(Segment(other, 0, 1.5), 48000)            # its first 1.5 s, at 1 s
```

```javascript
import { Segment } from "clausters/segments";
import { SoundFile } from "clausters";

await editor.draw([[4800, 0.0], [5000, 0.8], [5200, 0.0]]);   // on the first channel
await editor.moveSample(9600, -0.5, 1);
const other = await SoundFile.open("/takes/other.wav");
await editor.insert(new Segment(other, 0, 1.5), 48000);        // its first 1.5 s, at 1 s
```

## The gain curve

The gain curve is a flat list of points, four numbers each: the time in
seconds, the gain (one is unity), the shape of the segment that leaves the
point (`1` is linear) and its curvature. It is heard as the take plays while
it is shown, and changes nothing until it is applied, which renders it into the samples and puts the curve back at unity:

```python
editor.show_envelope()
editor.set_envelope([0.0, 0.0, 1, 0, 0.5, 1.0, 1, 0, 4.0, 0.25, 1, 0])
print(editor.envelope)
editor.apply_envelope()         # one step of the history
```

```javascript
await editor.showEnvelope();
await editor.setEnvelope([0.0, 0.0, 1, 0, 0.5, 1.0, 1, 0, 4.0, 0.25, 1, 0]);
console.log(await editor.envelope());
await editor.applyEnvelope();   // one step of the history
```

## Markers

The take's markers are `(seconds, name, color)` triples in the order of
their times, `name` `None` (`null`) for one with none and `color` a
`"#rrggbb"`, or `None` for the one its place on the ruler gives it. Setting
them, as triples or as `(seconds, name)` pairs, is one step of the history,
and is allowed while the file plays:

```python
print(editor.markers)
editor.set_markers([(0.5, "attack", "#e5484d"), (2.0, None)])   # True when they changed
```

```javascript
console.log(await editor.markers());
await editor.setMarkers([[0.5, "attack", "#e5484d"], [2.0, null]]);   // true when they changed
```

A save writes them into the file as its cue points, which keep no colour,
and a file opened brings its cue points as markers.

## Processes

A list of effects renders over the selection, and is refused with nothing
selected (`select_all()` first, for the whole take), offline and as one step of the history: the render a multitrack's
region is processed by. The list given becomes the one the processes' panel
shows; called with none, the panel's list is rendered. A def the engine does
not hold is refused.

```python
from clausters.document import Effect

editor.show_panel("processes")
editor.process([Effect(def_name="my_filter")])
```

```javascript
import { Effect } from "clausters/document";

await editor.showPanel("processes");
await editor.process([new Effect("my_filter")]);
```

### The process in hand

The process whose panel is shown, the gain curve's or the list of effects', is
the one in hand: heard as the take plays, and rendered by `apply()` whichever
it is. A list of effects is heard over the selection, which is what `apply()`
renders: with nothing selected the take sounds as it is. `processes` puts a list
in the panel with nothing rendered:

```python
editor.show_panel("processes")          # in_hand is "processes"
editor.processes = [Effect(def_name="my_filter", values={"freq": 800})]
editor.select_all()
editor.transport.play()                 # heard through the filter
editor.hear_process(False)              # and as it is
editor.apply()                          # stopped, and one step of the history
editor.cancel_process()                 # the list emptied, its panel away
```

```javascript
await editor.showPanel("processes");    // inHand() is "processes"
await editor.setProcesses([new Effect("my_filter", { values: { freq: 800 } })]);
await editor.selectAll();
await editor.transport.play();          // heard through the filter
await editor.hearProcess(false);        // and as it is
await editor.apply();                   // stopped, and one step of the history
await editor.cancelProcess();           // the list emptied, its panel away
```

## Playing

```python
editor.transport.play()         # from the cursor
editor.transport.pause()
editor.transport.play(2.0)      # from 2 s
editor.transport.loop(1.0, 3.0)
editor.transport.unloop()
editor.transport.stop()
editor.transport.wait()         # until it stops
```

```javascript
await editor.transport.play();  // from the cursor
await editor.transport.pause();
await editor.transport.play(2.0);   // from 2 s
await editor.transport.loop(1.0, 3.0);
await editor.transport.unloop();
await editor.transport.stop();
await editor.transport.wait();  // until it stops
```

A file is not edited while it plays: an edit is refused, and the status line
says so. `apply()` stops the file by itself.

## The view

None of these is an edit:

```python
editor.view_both()              # the waveform, and the spectrogram under it
editor.view_rms(False)          # the waveform without its RMS level
editor.set_spectrogram(window=2048, shape="hann")
editor.show_panel("spectrogram_settings")
editor.fold_channel(1)          # the second channel as a strip
editor.solo_channel(0)
editor.show_all_channels()
editor.edit_channels([0])       # an edit acts on the first channel alone
editor.edit_channels()          # and on every one again
editor.ruler = "samples"        # or "time", "beats"
editor.amplitude_ruler = "db"   # or "norm", "percent", "bits"
editor.follow = "continuous"    # or "page", "off": the views and the cursor
editor.overview = False         # the strip with the whole take, hidden
editor.show_panel("files")
```

```javascript
await editor.viewBoth();        // the waveform, and the spectrogram under it
await editor.viewRms(false);    // the waveform without its RMS level
await editor.setSpectrogram({ window: 2048, shape: "hann" });
await editor.showPanel("spectrogram_settings");
await editor.foldChannel(1);    // the second channel as a strip
await editor.soloChannel(0);
await editor.showAllChannels();
await editor.editChannels([0]);     // an edit acts on the first channel alone
await editor.editChannels();        // and on every one again
await editor.setRuler("samples");   // or "time", "beats"
await editor.setAmplitudeRuler("db"); // or "norm", "percent", "bits"
await editor.setFollow("continuous"); // or "page", "off": the views and the cursor
await editor.setOverview(false);    // the strip with the whole take, hidden
await editor.showPanel("files");
```

`layers` says what the picture measures, innermost last (`("peak", "rms")`
by default), and `show_layer`, `hide_layer`, `solo_layer` and `layer_alpha`
change one of them.

## Saving

```python
print(editor.dirty)             # edits the file does not hold
editor.save()                   # over the file it was opened from
editor.save("take-edited.wav", sample_format="int24")   # Save As, and from then on that file
```

```javascript
console.log(await editor.dirty());   // edits the file does not hold
await editor.save();                 // over the file it was opened from
await editor.save({ path: "take-edited.wav", sampleFormat: "int24" });   // Save As, and from then on that file
```

`sample_format` is `"float"`, `"double"`, `"int32"`, `"int24"`, `"int16"` or
`"int8"`; with none, the depth the take was converted to, or `"float"`. The file
can have another `sample_rate` than the take, which stays as it is, and in
`"int16"` and `"int8"` a `dither`: `"triangular"`, or `"shaped"` for one with
noise shaping. Any other depth refuses a dither.

```python
editor.save("cd.wav", sample_format="int16", sample_rate=44_100, dither="shaped")
```

```javascript
await editor.save({ path: "cd.wav", sampleFormat: "int16", sampleRate: 44_100, dither: "shaped" });
```

## The handler's members

Beside the members every application shares
([Applications from a script](applications-script.md)):

| Python | JavaScript | What it does |
|---|---|---|
| `files`, `file`, `parts`, `dirty` | `files()`, `file()`, ... | the open files, the one shown as a `SoundFile`, what its take is made of |
| `open_file(paths)`, `focus_file(i)`, `close_file(i)`, `new_file(channels, rate)` | `openFile`, `focusFile`, ... | the file list |
| `close_unchanged_files()` | `closeUnchangedFiles()` | File → Close Unchanged Files |
| `file_info()` | `fileInfo()` | the inspector under the file list |
| `transport.play(at)`, `pause()`, `stop()`, `locate(at)`, `span`, `loop(start, end)`, `unloop()`, `wait()` | `transport.play(at)`, ..., `setSpan` | the transport, in seconds |
| `listening`, `set_listening(gain, speed)` | `listening()`, `setListening({ gain, speed })` | the listening gain, a factor, and the playback speed |
| `selected`, `select(segment)`, `unselect()`, `cursor` | `selected()`, ... | what is marked, and the cursor |
| `mix()`, `gain(db)`, `normalize(target)`, `reverse()`, `analyze()` | `mix()`, ... | the Edit and Process menus |
| `swap_channels()`, `to_mono()`, `channel_matrix(matrix)` | `swapChannels()`, `toMono()`, `channelMatrix(matrix)` | Process → Channels, over the whole take |
| `resample(rate)`, `convert_bit_depth(format, dither=...)` | `resample(rate)`, `convertBitDepth(format, { dither })` | Process → Resample... and Convert bit depth..., over the whole take |
| `region`, `select_region(start, end, low, high, mask)` | `region()`, `selectRegion(start, end, { low, high, mask })` | the region of the spectrum selected |
| `spectral_attenuate(db, window)`, `spectral_boost(db, window)`, `spectral_erase(window)`, `spectral_fill(window)` | `spectralAttenuate({ db, window })`, ... | the region edited alone |
| `hear_region(on)`, `hearing_region`, `measure_region()` | `hearRegion(on)`, `hearingRegion()`, `measureRegion()` | the region heard alone, and measured |
| `spectral`, `set_spectral(...)` | `spectral()`, `setSpectral({ ... })` | the tool over the spectrogram, the brush, and how a region is edited |
| `draw(points, channel)`, `move_sample(frame, value, channel)`, `insert(segment, at)` | `draw`, `moveSample`, `insert` | what a hand draws, and a span of a file put in |
| `show_envelope()`, `envelope`, `set_envelope(points)`, `apply_envelope()` | `showEnvelope()`, ... | the gain curve |
| `markers`, `set_markers(markers)` | `markers()`, `setMarkers(markers)` | the take's markers, on its time ruler and its cue points |
| `process(processes)` | `process(processes)` | a list of effects rendered over the selection |
| `in_hand`, `processes`, `hearing` | `inHand()`, `processes()`, `setProcesses(effects)`, `hearing()` | the process whose panel is shown, its list of effects, and whether it is heard |
| `presets(def_name)`, `save_preset(effect, name)`, `load_preset(effect, name)` | `presets(defName)`, `savePreset(effect, name)`, `loadPreset(effect, name)` | the settings of an effect of that list kept by name for its def, and an effect set to one |
| `hear_process(on)`, `apply()`, `reset_process()`, `cancel_process()` | `hearProcess(on)`, `apply()`, ... | Hear, Apply, Reset and Cancel |
| `view_wave()`, `view_spectrogram()`, `view_both()`, `next_view()`, `view_rms(on)`, `ruler`, `amplitude_ruler`, `follow`, `overview` | `viewWave()`, ... | the View menu |
| `spectrogram`, `set_spectrogram(...)` | `spectrogram()`, ... | the spectrogram's settings |
| `panels`, `show_panel(name)`, `hide_panel(name)`, `toggle_panel(name)` | `panels()`, `showPanel(name)`, ... | the panels, by name: `files`, `spectrogram_settings`, `spectral_edit`, `processes`, `gain_envelope`, `markers` |
| `fold_channel(c)`, `solo_channel(c)`, `show_all_channels()`, `folded` | `foldChannel`, ... | the rows |
| `edited_channels`, `edit_channels(channels)` | `editedChannels()`, `editChannels(channels)` | the channels an edit acts on, every one with none given |
| `layers`, `show_layer`, `hide_layer`, `solo_layer`, `layer_alpha` | `layers()`, `setLayers`, ... | what the picture measures |
| `save(path, sample_format=..., sample_rate=..., dither=...)`, `read(...)` | `save({ path, sampleFormat, sampleRate, dither })`, `read(...)` | Save and Save As, and the take as a sound file |

The example `clients/python/examples/editors/edit_audio.py` edits a take from a
script.
