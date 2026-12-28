# The document: what a multitrack is, and who edits it

A `Timeline` places items at beats and plays them. That is enough to
sequence, but not enough to *compose*: a multitrack places recorded and
generated contents in time, with tracks, takes and curves that are **authored,
durable and undoable** — state
a picture cannot hold, because a picture is drawn and drawing frees.

That state lives in the **document** (`crates/clausters-document`), and this
chapter is about it: the model a multitrack editor edits, the presentation beside
it, and how an edit is applied, inverted and saved. It is one crate, bound by
every client and by the `standalone` host, so what an edit *means* is defined
once rather than re-derived per language.

**The data is what is fundamental.** Samples, notes, events, curves — they are
edited and drawn with no multitrack anywhere near them: `edit(x)` opens a
buffer, a timeline or a curve on its own. So the pictures are independent of the
model too — **a clip is a view configured by what it holds**, and the edits it
admits (move, trim, split, join) come from the structure inside it, in the unit
that structure measures. A clip over samples and a clip over a timeline of notes
take the same actions; only the arithmetic differs.

{{alt `clausters.form` || The `form` namespace}} is a **relegated** client-side layer for placing elements in
time, kept frozen and taking no new work; it has no view and nothing is designed
around it. See {{alt [`clausters.form`](form.md). || [`form`](form.md).}}

## What an editor is

{{alt `clausters.gui.editing.Editor` || `gui.Editor`}} edits **one structure**, a break-point curve or a
timeline of events, and it knows nothing about any
multitrack. That is the whole of it, and it is deliberately the plain case:
editing a curve is what an editor is for.

An editor orchestrates rather than performs, and it is four collaborators
{{alt (`clausters.gui.editing`): || (`gui/editing/`):}}

| | what it is | what it deliberately is not |
|---|---|---|
| `View` | the picture of one structure, and the registry from widget id to what it shows | not the vocabulary: one structure is drawn several ways |
| `Domain` | what a gesture needs read with it, and the applied payload written onto the client object | not **what a gesture means** and not **how an edit inverts** — both are the shared crate's, so neither is written once per language — and it does not draw |
| `Echo` | the acknowledgement: the stamp, the version, the corrections, the reason | not anything about what was edited |
| `Editing` | the editing context: the history, and the views to tell | **not the editor's** — it is asked for, never built, which is what makes two windows walk one undo order |

The rule that fixes all four: an editor owns **neither the data nor the
history**. `View` here is not {{alt `clausters.gui.guidef.View`, || `guidef`'s `View`,}} which is a tree you
can open.

## `edit(x)`: one verb over the four structures

{{alt `clausters.gui.edit` || `gui.edit`}} opens whichever editor the structure asks for, and it
dispatches on **what the structure holds**, never on its class — a curve editor
asks for break points it can read and write back, and everything that answers
opens, which is why the curve row below names three unrelated types:

| `edit(x)` where x is | opens | over | its vocabulary |
|---|---|---|---|
| a `SoundFile` | `AudioEditor`, the handler of the GUI host's audio editor | a `waveform` | `parts` |
| a saved `MultitrackFile` | `MultitrackEditor`, the handler of the GUI host's multitrack | a `multitrack` | `clips`/`tracks` |
| a curve — a `Bpf`, an `Env`, an `Automation` | `PointsEditor` | a `bpf` | `points` |
| an `EventSequence`, or a `Timeline` rendered into one | `NotesEditor` | a `pianoroll` | `events` |
| a `Multitrack` | `MultitrackEditor`, untitled | a `multitrack` | `clips`/`tracks` |
| a `Score` (a symbolic score) | `ScoreEditor` | a `score` page | `score` |

What each application's window shows and what a hand does in it (its menus,
keys and gestures) is the editor's manual,
[clausters-editor](https://clausters-editor.readthedocs.io/en/latest/applications.html), one chapter per application; this
chapter is what a {{alt script || page}} does with each structure.

**A curve's window has a menu bar and no tools**: File, Edit (undo and redo) and Help; {{alt `chrome=False` || `chrome: false`}} draws the curve alone. A curve plays nothing here, has no grid and its points have no clipboard, so a key or a verb that asks for one of those says why on the status line, and its key sheet does not list them. Its holder may play it: with `{{api on_play}}` set, the space bar and a widget that names the `play` verb call it. It needs no engine, no device and no playback.

The roll's tools, gestures, menus and keys, in both of its modes, are
[The notes editor](https://clausters-editor.readthedocs.io/en/latest/notes.html) in the editor's manual.

**An `EventSequence` opens in the notes editor**, {{alt `clausters.gui.editing.NotesEditor` || `gui.editing.NotesEditor`}}: an application the GUI host holds, as the multitrack is, and this {{alt script || page}} its handler. **The {{alt script's || page's}} sequence is the window's while one is open**: its objects read and write what the window holds{{alt  || , answering at once from a copy the page holds}}, and when the last window over it goes it holds what that window left it as, so there is nothing to write back. It plays on the application's engine, where a note's `instrument` names a def that engine has (`default`, with none named).<!-- python --> **That engine has the defs kept on disk**, the project's over the user's, so a def a script sent to its own server plays in the roll, and in a multitrack's box of notes, by its name: it is looked up each time a play starts, and one sent again with another sound is heard on the next play. A name nobody kept is silent, and the window says which on its status line. Nothing is kept by a server that persists nothing (`persist=False`, `--no-persist`) or that runs on another machine; there the def is sent to the host's engine too, with `my_def.send(session.server)` on a `Session.live(engine=host)` (see [A GUI host's engine](sessions.md#a-gui-hosts-engine)).<!-- /python --><!-- web --> A def sent to another engine of the page is not there.<!-- /web --> Every note on the roll carries the id of its event, so a drag, a trim or a velocity changed with Shift and a vertical drag names the note it touched and keeps everything the roll cannot draw -- its instrument, its amplitude. **A `Timeline` is rendered first** (`{{api Timeline.render_events}}`): the roll edits the events it produced, which are the editor's `sequence`, and the timeline, being code, is left as it was.

**It plays what it edits**, on a transport of its window's own, so playing it never moves a multitrack nor another window: {{alt `editor.play()` || `await editor.play()`}} (from the position cursor, or a beat given), `pause()`, `resume()`, `stop()`, and the space bar over the window, which is play/stop -- a stop goes back to the position cursor. **Where a pass ends** is {{alt `editor.end` || `await editor.end()`, set by `editor.setEnd(end)`}}: {{alt `None` || `null`}} by default, the transport rolling on past the last note as a multitrack's does; `"contents"`, where the last note ends; or a beat, an end marker. The window's end switch flips the first two, as the multitrack's does: **Shift+L**, the tool beside Loop and the Transport menu's *Stop at end* are the same verb, and `{{api editor.stop_at_end}}()` the {{alt script's || page's}}. A score's window has it too, and starts with it on, since a page ends with its last bar. A pass that ends on its own leaves the window stopped, so going back to the start plays nothing until play is pressed. A note's release rings out past a stop, which releases the notes rather than freezing them. An edit while it plays is heard at once -- the transport's event lane takes the sequence again and plays on from where the position is -- and a note already sounding ends as it would have. The roll's play cursor is that transport's position, stopped or rolling, and a click on its ruler places the **position cursor**: a stopped transport is cued there, and the next play starts from it. **The roll's vertical axis can be a frequency**: {{alt `y_axis="hz"`, || `yAxis: "hz"`,}} on `NotesEditor` or through `edit`, draws the same notes on a log scale ruled in hertz, where a note an octave up is as high as on the keys and a drag moves it continuously, writing its `freq` -- the MIDI note it was written with follows it. Two editors over one sequence, one in each axis, are two windows onto one history, each with its own transport and its own selection. **A {{alt script || page}} edits the same sequence while the roll is open**, through its objects (see [Event sequences](timelines.md#event-sequences-events-as-data)): the change is a turn of that history, so the roll redraws, the lane plays it, and Ctrl+Z in the window takes it back — {{alt `with seq.history("humanize"):` || `seq.history.entry("humanize", () => { ... })`}} makes a whole loop one entry. **What the hand marked is the {{alt script's || page's}} to read**: {{alt `roll.selected` || `await roll.selected()`}} is the events marked on the roll (a click, Ctrl+click, Shift+click or a marquee) as the `SeqEvent` objects they are, {{alt `roll.select(events)` || `await roll.select(events)`}} marks them from the {{alt script || page}} and {{alt `roll.unselect()` || `await roll.unselect()`}} clears — the picture's state, entering no history. The other selection, the time range a Shift+drag sweeps on the ruler, is the transport's `span`, and `roll.transport` is that transport (see [The transport](transport.md)). {{alt `play(destination=midi)` || `play(undefined, midi)`}} sends the events to a MIDI port instead, on the client's clock, since the application has no MIDI output.

**A roll edits polyphonically or monophonically**, and which is the window's, as its grid is: {{alt `roll.monophonic = True`, || `await roll.setMonophonic(true)`,}} M in the window or the Edit menu. Monophonic, a gesture never leaves two notes of one line (a staff and voice, else a channel) overlapping: a note lengthened or moved over the next shortens it from its start and takes it away where it covers it whole, and the note it starts inside ends there, all in one entry of the history. A length that reaches the next note does not join them. **A join is the roll's verb over a line**: `roll.join()` (J) joins the selected notes, each going on into the next without a new attack, and `roll.unjoin()` (Shift+J) takes the joins away; **a line is drawn over the boxes as the pitch it sounds**: from an attack across every note joined on from it, through what bends it (a note's bend and its channel's), and a new line where the next note is attacked -- a reading of the sequence, `{{api EventSequence.pitch_line}}()` from a script. Over notes of one pitch that touch, `join` makes them one note, as before. **A split is the sequence's**: `roll.split()` (E) cuts the selected notes at the cursor, each in two as a region is split, with its keys and its curves on both halves and the second half a new attack (`EventSequence.split` does it from a script). **A transposition moves the selection**, or every note the roll takes when nothing is selected: `{{api roll.step_up}}()` and `{{api roll.step_down}}()` (Up, Down) and `{{api roll.octave_up}}()` and `{{api roll.octave_down}}()` (Ctrl+Up, Ctrl+Down) move it a semitone or an octave in events mode, and in notation mode a step of the key, each note to the next letter with the sign the key writes on it, in one entry of the history. **The status band says what is under the pointer**: over a note its pitch by name and number, its velocity and channel, and in notation mode its staff and voice, how it is written and its dynamic; over a curve its label and value. **The lanes under the roll are shown one at a time**, chosen by the tabs there {{alt (`roll.lane = ...`): || (`await roll.setLane(...)`):}} the notes' velocities, a bar at each note's start that a drag moves -- the selection's together when the bar is selected -- and a drag across the lane draws as a ramp, one entry of the history; or a curve of the sequence, with its value ruler beside it. **A curve is added among those the sequence's format allows**, from the Edit menu's Curves: `{{api roll.add_curve}}("cc1")` (or `"cc11"`, `"bend"`, `"pressure"`, on the channel of the first selected note), `{{api roll.add_note_curve}}("timbre")` (or `"bend"`, `"pressure"`, on each selected note) and `{{api roll.remove_curve}}()`; the format refuses the rest with why -- under MPE a channel says its controllers and a note its own bend, pressure and timbre. **The marks a page writes are the roll's verbs in notation mode**, over the selected notes and heard at once: beside the staccato, `roll.tenuto()`, `roll.accent()`, `roll.marcato()` and `roll.breath()` (-, >, ^ and the comma), each on where a note lacks it and off where all have it -- a breath lets the note go a little before the next attack -- and `roll.dynamic("mf")` {{alt (`None` || (`null`}} takes it away), the Notation menu's Dynamic. They are drawn as the page draws them, with the engraver's symbols where the host holds an engraver and as text otherwise: the articulations over the box, the breath at its end, the dynamic under it; and a note's tint tells apart its voice, its staff or its part {{alt (`roll.color_by = "staff"`). || (`await roll.setColorBy("staff")`).}} **A selection by what it holds** marks every note the roll takes that shares a pitch, a channel, a staff and voice, or a staff with a selected one: `{{api roll.select_pitch}}()`, `{{api roll.select_channel}}()`, `{{api roll.select_voice}}()` and `{{api roll.select_staff}}()`, the Edit menu's; it edits nothing. Ctrl on a note removes it, and dragging on from there erases every note the pointer crosses, in one entry; an edge of a selected note resizes the whole selection by as much. **A panel beside the roll shows what the notes hold** {{alt (`roll.show_panel("events")`, || (`await roll.showPanel("events")`,}} or the View menu's entry): an inspector of the selected notes, each field one value where they agree and the first's, marked as varying, where they do not, and the list of every event of the sequence, its time as bar and beat. Both follow the roll's selection, and a row chosen in the list selects its note; a value typed in the inspector is written on every selected note as the roll would write it, in either mode, one entry of the history. **A second panel says how the roll draws what is beyond its boxes** {{alt (`roll.show_panel("display")`, || (`await roll.showPanel("display")`,}} or the View menu's Display settings), as the audio editor's spectrogram settings do: the slurs, not drawn or drawn as an arc, as an arc dashed where the slur attacks its notes, as a phrasing bracket or as a band behind the notes; a note's articulations, not drawn or stacked at its start or in a row along it, above the box or inside it -- these two a page's, drawn in notation mode -- the pitch line between the boxes, the notes' own curves, and which lanes are offered as tabs. It is the window's and no edit: {{alt `roll.display` || `roll.display()`}} reads it and {{alt `roll.set_display(slurs="band")` || `roll.setDisplay({ slurs: "band" })`}} sets it. A voice rendered from a pattern keeps the joins it was written with, and the roll writes nothing of a page into it.

**A roll has two modes, and which one is the window's**: {{alt `roll.mode` || `await roll.mode()`}} is `"events"`, the notes as they are played (on and off, velocities, channels, curves, joins), or `"notation"`, the page the sequence reads as: each note on a staff and a voice, drawn as long as it is written with what it sounds inside it (a staccato is the note drawn short, the rest of its value a dotted frame), landing on the reading's grid and on written values, its velocity shown and edited as the dynamic it is. A sequence written as a page opens in notation mode and any other in events mode, and {{alt `roll.notation_mode()` and `roll.notation_mode(False)` || `await roll.notationMode()` and `await roll.notationMode(false)`}} go from one to the other, changing no note: an edit in notation mode writes back to the sequence what it changed on the page and nothing else. **What the page needs and the sequence does not say is said there**, {{alt `roll.notation_mode(meter="3/4", key="Bb", division=8, writing="ties")` || `roll.notationMode(true, { meter: "3/4", key: "Bb", division: 8, writing: "ties" })`}}, and kept in the sequence as one edit; what is left out is read from the notes. The window's *Notation mode* asks for it in a dialog. {{alt `roll.voice = (staff, voice)` || `await roll.setVoice([staff, voice])`}} is the voice edited, the others drawn faint and not taken; {{alt `roll.scope` || `roll.setScope`}} shows the `"system"`, a {{alt `("part", n)` || `["part", n]`}} or a {{alt `("staff", n)` || `["staff", n]`}}; {{alt `roll.writing` || `roll.setWriting`}} writes the polyphony in `"voices"` or with `"ties"`, which changes nothing heard; and `slur()`, `{{api slur_join}}()`, `tie()`, `staccato()` and `pedal()` write a page's marks over the selection (S, Shift+S, T, `.`, P). A slur is drawn joined where the roll edits monophonically and attacked otherwise. **A roll edits a sequence, or the notes of a MIDI spec** (`seq.format`: `"1.0"`, `"mpe"` or `"2.0"`, where a sequence says `"notation"` or `"events"`). Over MIDI it offers what the spec says alone: no notation mode, its own curves, and joins of notes of one pitch, which make them one note. **Nothing the roll does changes one into the other**: that is a **conversion into a copy**. `{{api roll.to_midi}}("2.0")` answers the performance written for a MIDI spec, its notation left out, and `{{api roll.to_events}}()` the performance as a sequence (`{{api seq.as_midi}}`, `{{api seq.as_events}}`); `edit` opens the copy in a roll of its own, and the sequence the roll edits is as it was. The window's File menu has the same conversions, and each opens its copy in a new roll. **A roll has a file of its own**, unless it is a view of another window's sequence (a multitrack's box): its File menu has New, Open... and Close File, as the multitrack's does ({{alt `roll.new_file()` || `await roll.newFile()`}}, {{alt `open_file(path)` || `openFile(path)`}}, {{alt `close_file()` || `closeFile()`}}), and each lets go of the sequence the window was opened over, handing it back as a close does; the editor goes on holding the window, whose document `read()` reads. One the host holds alone — one `clausters-gui --roll` opens over a MIDI file or a score, or a conversion's copy — also saves it: MIDI in its MIDI file, any other sequence in a `.clseq`, which holds all of it, and either as a copy in the other kinds, MEI among them. A roll a script opens edits the script's sequence and saves nothing: the script writes it ({{alt `seq.save(path)` || `await seq.save(path)`}}, the kind of file its extension names).

**A roll can paint what is played**: `edit(sequence, {{alt midi_in=True)` || { midiIn: true })`}} asks the host to open its MIDI input and write each incoming note into the roll — on the step cursor while the transport is stopped, at the play line while it plays, held as long as the key. Each is an edit of the sequence like a note a hand drew, so it is in the history and in every other window over it. A native host opens a port named `clausters-gui` to route a keyboard into<!-- python -->.<!-- /python --><!-- web -->; the host in a page listens to every MIDI input the browser has, and the browser asks the person's permission for that the first time a roll that listens is opened.<!-- /web -->

What a hand does in the multitrack (boxes, tracks, fades, the sources and
the keys) is [The multitrack](https://clausters-editor.readthedocs.io/en/latest/multitrack.html) in the editor's manual.

**A saved multitrack opens in the multitrack editor**, an application the GUI host holds,
over the multitrack's file: {{alt `edit(MultitrackFile.open(path))` || `await edit(await MultitrackFile.open(path))`}} (a multitrack saved with
{{alt `saved.save(path)` || `await saved.save(path)`}} has a file too; one with none is refused). Its
takes are read where they are, never loaded whole: their headers as it opens,
their peaks as the window draws them -- kept in the multitrack's own `peaks/`
folder, beside nothing of yours, and measured once when they are missing (**in a
project** the `audio/`, `sequences/` and `peaks/` a multitrack keeps are the
project's, wherever in it the file is, so two multitracks share a take and its
peaks) -- and
their samples as the transport reads each track's regions, summed where they
overlap. A box of notes plays the sequence the multitrack holds, and a double
click on one opens its roll in the same application, one history with the
multitrack; `{{api editor.open_roll}}(region)` opens it from the {{alt script || page}} and answers the
roll's notes editor. A `Multitrack` opens the same way, **untitled**, over
it: no file behind it until the first `save(path)` names one. What comes back,
{{alt `clausters.gui.editing.MultitrackEditor`, || `gui.editing.MultitrackEditor`,}} is its handler:
`transport.play(start, end, {{alt looping=True)`, || { looping: true })`,}} `pause`, `stop(mark)`,
`locate(at)`, {{alt `playing`; || `playing()`;}} `undo`, `redo`, `split`, `join`, `quantize`,
`{{api stop_at_end}}`, `{{api metronome}}`, `{{api reset_heights}}`, `{{api compact_tracks}}` and any window verb by name
(`verb`); {{alt `selected`, || `selected()`,}} the boxes the hand holds as the multitrack's `Region`
objects, `select(regions)` and `unselect()`, which are the window's and enter
no history; {{alt `grid` and `snap_to_grid`, which a script sets too; `output`, || `grid()` and `snapToGrid()`, each with
its setter (`setGrid`, ...); `output()`,}} each track's meter
and the samples played as silence (`starved`); and {{alt `save(path=None)`, || `save(path)`,}} which
writes the multitrack as the edits have left it, every file inside its folder
named relative to it. The window saves too: its Save writes
where the multitrack saves, and an untitled one asks where in the Save as form,
as Save as always does. **The {{alt script's || page's}} multitrack is the window's while it is
open**: a change made through the objects of the file's `multitrack`, or of
the one handed over, is an edit of the window's, in the order the {{alt script || page}}
made them, that its Ctrl+Z takes back, and `multitrack.history` is the window's
history ({{alt `with multitrack.history("tidy"):` || `multitrack.history.entry("tidy", () => { ... })`}}
makes a block one entry). When the window goes, the multitrack holds what the
window left it as. <!-- python -->Its objects read what the window shows now.<!-- /python --><!-- web -->**The multitrack's objects answer at once from a copy
the page holds**, since a call to the host is a promise (the history's steps
and reads are promises too); the copy is brought to the window's after each of
the page's own changes and steps, and after whatever a hand does in the window,
which the host tells the page. A read made right after a hand's gesture can
still answer what was there before it, until the copy arrives; the Python
client reads the window's at every read.<!-- /web -->

{{alt `MultitrackEditor()` || `new MultitrackEditor()`}} opens over nothing, and its `multitrack` is {{alt `None`. || `null`.}}
A window holds one multitrack at a time. When the hand puts another one
in its place (File > New, Open or Close), the window hands the {{alt script's || page's}}
multitrack back as it left it, as a close does, and the multitrack is the
{{alt script's || page's}} again. The editor goes on holding the window: it is not `closed`,
it hears the window's changes and its close, and `read()` reads the multitrack the
window holds now. The window asks before it loses that multitrack's work, since
nothing the {{alt script || page}} keeps holds it. A client-held multitrack does not ask to discard work on
window close, because the {{alt script's || page's}} multitrack holds it.

**The window's File menu changes its multitrack**: New puts an empty, untitled
one in its place, Open... chooses a multitrack's file in the host's chooser and
opens it, Close File leaves the window with none. The
handler has the same three, `{{api new_file}}()`, `{{api open_file}}(path)` and
`{{api close_file}}()`, and each hands the {{alt script's || page's}} multitrack back as above. A window
the host holds alone asks first when its multitrack has unsaved work (Don't
save, Cancel, Save), and a Save there changes the multitrack once the file is
written, and not if the multitrack moved while it was. A multitrack already open in
another window of the host is not opened again: that window comes forward,
and {{alt `open_file` raises. || `openFile` rejects.}} A multitrack opened read-only is so alone: the one the
window opens or makes in its place saves where its own file is.

**A `SoundFile` opens in the audio editor**, an application the GUI host holds: the host
opens it in a window of its own, on an engine of the application's own, and every gesture,
render and undo runs in the host's process. What `edit` answers is its **handler**,
{{alt `clausters.gui.editing.AudioEditor`: || `gui.editing.AudioEditor`:}} each of its members is a call to the application
({{alt `GuiHost.open_app`, `GuiHost.call_app` || `host.openApp`, `host.callApp`}}), and what it reads is
asked again each time{{alt  || , so a read is a promise where the Python client's is a property}}. A
server buffer is not edited, since it is loaded on a server the application does not
reach: `buffer.write(path)` and edit the file. <!-- web -->**In a page the
application runs over memory shared with its threads**: its own, its renders' and its
engine's, which plays in an AudioWorklet beside the page's own engine. A browser grants
shared memory only to a page that is **cross-origin isolated** (served with
`Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`;
`tools/serve.py --isolated` serves the package so). There the host is the build that holds
the application, its files are the page's storage, and `edit(file)` opens as it does under
node with a native host; in a page that is not isolated it rejects saying the host holds no
audio editor.<!-- /web --> It writes nothing it was handed while it edits. **A sound file is open once in a host**: `edit` of a file a window already holds answers that window, which comes forward with the file in focus, and an open from a window's File > Open or `{{api open_file}}` does the same rather than read it twice. The take is **a list of spans of files**, and
every edit leaves a new list: a cut takes a span out, a paste of a copy puts its spans in,
and an edit that makes new samples (a pencil stroke, a pasted block, a mix
with Ctrl+Shift+V, a gain curve applied, Process -> Reverse) **renders** them offline into a
file of the application's working folder, which the list then names: a stroke is a file the
size of the stroke, spliced over the frames it was drawn on. An undo is the list before,
so it costs the list and not the samples, and a take of an hour cuts and pastes as fast as
one of a second. The files a history or the clipboard can still reach are kept, and
deleted when nothing can. **A file changed on disk is said**: when the window comes back, the files the take reads are looked at, and one another program changed or removed since the editor read it is said on the window's status bar; the editor's own save is no change. The working folder is the host's, a folder of the user's cache on disk
(`clausters/work` under the platform's cache folder, or under `$CLAUSTERS_CACHE_DIR` where it is set), and goes with
the window; one a host left when its process was killed goes the next time any editor opens. A
render that fails takes away what it had written there. A WAV, RF64 or W64 file is read where it
is; any other (an MP3, a FLAC) is decoded into the working folder a run at a time when it
opens, and the take appears when the decode ends. `{{api reads_in_place}}(file)` says which. The
decoded copy is what is edited and the file opened is never written over: its first save asks
for a path, and writes a WAV. {{alt `editor.save()` || `await editor.save()`}} renders the edited take over the file it was
opened from (moved aside first while the list reads it, and the render moved where it was),
{{alt answering || resolving}} once the file is whole, and Ctrl+S in the window does the same. {{alt `editor.save(path)` || `await editor.save({ path })`}}
renders it as another file, which a later save then writes over. {{alt `edit(SoundFile.empty(channels, || `await edit(SoundFile.empty(channels,}} frames, rate))` is silence not
written anywhere yet: its first save needs a path, which Ctrl+S asks for in a **Save
as...** form and `editor.save()` refuses without one. {{alt `editor.file` || `await editor.file()`}} is the `SoundFile` the
take is now. The window's File menu has **New...** (a form for the channels, the
length and the rate, which adds the new file to this editor), **Open...** (the host's
file chooser, with Ctrl/Shift to select several files) and **Save As...** (the same
chooser, the file's name in a field under it). {{alt `editor.parts` || `await editor.parts()`}} is
the spans of files the take is made of. **It plays what it edits** on the application's engine,
on a transport of its own (another window's play moves nothing in it), and `editor.transport`
is that transport in the take's seconds, with the verbs and the span a server's `Transport` has: the space bar over the window plays the
marked range, or from the position cursor, and `L` loops it, the same
{{alt `transport.play()`, `span` || `await transport.play()`, `setSpan`}} and `loop(start, end)` from a {{alt script || page}}, each side
reading what the other set. **A range swept while it loops is the loop's new
span**: the loop follows the hand as it draws, and the head goes to the start
of the range when the sweep is let go. A pass that is not looping keeps the end
it was played with, and the next play reads the range. What the hand marked is
samples, and
{{alt `editor.selected` || `await editor.selected()`}} answers them as a `Segment` over the file in focus (its `start`
a frame, its `duration` seconds); {{alt `editor.select(segment)` || `await editor.select(segment)`}} marks one and
{{alt `editor.unselect()` || `await editor.unselect()`}} marks nothing. In an audio editor the samples marked and the
transport's span are one range, so setting either sets both.

An editor holds several files, listed in an independent widget on the left.
{{alt `editor.files` || `await editor.files()`}} lists the open SoundFiles,
and {{alt `editor.file` || `await editor.file()`}} is the focused one. {{alt `editor.open_file(path)` || `await editor.openFile(path)`}} or
{{alt `editor.open_file([path_a, path_b])` || `await editor.openFile([pathA, pathB])`}} adds files to the same editor;
{{alt `editor.new_file(channels, || `await editor.newFile(channels,}} rate)` adds a new one, as File -> New... does: it has no samples until an edit puts them there, and it is made in 32-bit float, the format a take is held in and the one its save writes.
{{alt `editor.focus_file(index)` || `await editor.focusFile(index)`}} and {{alt `editor.close_file(index)` || `await editor.closeFile(index)`}} use zero-based
list indices; omitting the close index closes the focused file. Each file
keeps its cursor, selection, edits and undo/redo history. Switching files
restores its cursor on the same transport; only the focused file plays. View -> Files toggles the list;
{{alt `editor.hide_panel("files")` || `await editor.hidePanel("files")`}} and {{alt `editor.show_panel("files")` || `await editor.showPanel("files")`}} do the same from a script.
Every panel of an application is named so: {{alt `editor.panels` || `await editor.panels()`}}
lists them with whether each is shown, and {{api editor.toggle_panel}} does what a View
menu entry does.

**The spectrogram's settings** are in a panel to the right of the take,
which View -> Spectrogram settings shows and hides (as
{{alt `editor.show_panel("spectrogram_settings")` || `await editor.showPanel("spectrogram_settings")`}} and {{api editor.hide_panel}}
do): the analysis window's size and shape and how much one window overlaps
the next, the frequency scale (a note axis at a reference A4 among them),
the colours, and whether each band is drawn at its own scale.
{{alt `editor.spectrogram` || `await editor.spectrogram()`}} reads them and {{alt `editor.set_spectrogram(window=2048,
scale="note", tuning=432.0)` || `await editor.setSpectrogram({
window: 2048, scale: "note", tuning: 432 })`}} changes the ones it names. They are the
window's whichever file is in focus, and a view state outside the history.

**The editor opens without a file.** {{alt `AudioEditor().open()` (from
`clausters.gui.editing`) || `await new gui.editing.AudioEditor().open()`}} is the application on its own: its window keeps the
menu bar and the file list, says where the take would be that no file is
open, and offers File -> New file and File -> Open file. Closing the last file
leaves an editor in the same state rather than closing it; File -> Close
closes the window. With no file open, {{alt `editor.file` is `None`, `editor.files`
is empty, || `editor.file()` resolves to `null`, `editor.files()` to an empty list,}} and a verb that acts on a file (`parts`, `save`, an edit) {{alt raises
`ValueError`. || rejects with a `RangeError`.}}

The audio editor's View menu selects waveform (`W`), spectrogram (`S`) or both (`B`); the same actions are `{{api editor.view_wave}}()`, `{{api editor.view_spectrogram}}()` and `{{api editor.view_both}}()`. {{alt `editor.layers` reads the stack and accepts || `await editor.layers()` reads the stack and `editor.setLayers(stack)` accepts}} names (`peak`, `rms`, `signal`, `momentary`, `short`, `spectrogram`) or layer objects with `draw`, `visible`, `solo`, `alpha` and `y`. `{{api show_layer}}(name)` and `{{api hide_layer}}(name)` keep a layer's place and settings; `{{api solo_layer}}(name)` toggles solo without changing visibility, and `{{api layer_alpha}}(name, alpha)` sets its opacity in `[0, 1]`. Waveform and spectrogram are two **views** of the take: one replaces the other in the take's lane, and both (`B`) stacks them, the waveform in the take's lane and the spectrogram in a lane under it, on one time axis with one selection and play cursor and a vertical each. The layers of {{alt `editor.layers` || `editor.layers()`}} are the **visualization layers** of the view in the take's lane; a frequency layer and an amplitude layer cannot both claim its vertical, and a stack can still superpose them with one of the two in boxes of its own. The menu's views are the defaults, not the only ones. The gain envelope is an **edit layer** over the take, superposed on whichever view is in its lane. Changing visualization leaves the take and its history intact. The vertical ruler is in the units of the layer that claims the axis, and each quantity keeps its own vertical zoom: a spectrogram opens no further than its whole frequency range, and returning to the waveform finds the amplitude zoom where it was left.

The picture now stands in a `pane`: one time ruler, selection and playhead
shared by its bodies. {{alt `editor.layer = "take"` || `editor.setLayer("take")`}} puts the take body in hand. This edit body is separate from
{{alt `editor.layers`, || `editor.layers()`,}} which chooses pictures of the samples. `pane(...)` also
accepts curve bodies; its `layer` property names the active body (`points`,
`points:1`, etc.), and `hidden` excludes named bodies from drawing and editing.

`{{api editor.show_envelope}}()` (Process → Gain envelope) shows and selects the gain
curve, and opens its panel beside the take; the same entry, or `editor.verb("envelope")`, puts both away. {{alt `editor.envelope` || `await editor.envelope()`}} reads its flat `time, value, shape, curve` quads in
seconds; `{{api editor.set_envelope}}([...])` records a curve edit in the same undo
order as sample edits. The header names the gain scale: zero to one, where one is unity, and the
vertical ruler and the read-out under the pointer measure gain while the curve
is in hand and the samples while the take is. The
segment takes its shape and curvature from its first point, using the same
shapes as an envelope. Values before the first point and after the last hold.
The curve stays on the take's time axis when sample spans are cut or pasted.

`{{api editor.apply_envelope}}()` renders that gain into
a new take, resets the curve to unity and puts it away. Undo restores both the original
take and the unapplied curve; redo restores the rendered take without applying
gain a second time. Curve edits alone leave the samples unchanged.

The curve is heard as the take plays while its panel is shown, with nothing
written; `{{api editor.hear_process}}(False)` plays the take as it is. The panel's
Apply, Reset and Cancel are `{{api editor.apply}}()`, `{{api editor.reset_process}}()` and
`{{api editor.cancel_process}}()`, which act on whichever process is in hand, this
curve or a list of effects. Save writes only the current samples;
apply before saving to keep the gain in the file.

```python
from clausters import edit

editor = edit(curve, sample_rate=48_000.0)

curve.to_points()      # the edited curve, out of the object you already held
```

```ts
import { edit } from "clausters";

const editor = await edit(curve, { sampleRate: 48_000 });

curve.toPoints();      // the edited curve, out of the object you already held
```

**It opens.** The window is up and listening when that {{alt returns, || resolves,}} so the
structure you already hold is the edited one from that moment: read it whenever,
and it says what the hand has left there. {{alt `open=False` || `{ open: false }`}} builds the editor without
a window, for a caller composing one.<!-- web --> It is `await`ed where the Python
client's `edit` is not, for the reason `plot` and `View.open` are — resolving the
ambient host may have to boot it.<!-- /web -->

Nothing is handed back: the object passed in *is* the edited one, except a sound file, which the audio editor writes when it is saved. A
**multitrack** is one of them, and what opens is the multitrack editor — the
rest of this chapter is what it edits.

Reading it back **after the hand is done** is `wait`:

```python
editor.wait()          # returns when the window is closed
curve.to_points()      # the curve, as it was left
```

```ts
await editor.wait();   // resolves when the window is closed
curve.toPoints();      // the curve, as it was left
```

`editor.closed` is the same question asked without waiting, and
`editor.close()` closes the window from the {{alt script || page}} — the history is not closed
with it, since an undo order belongs to the data.

**A copy of what the window holds, whole, is `read()`**, the same in every
application: {{alt `structure, version = editor.read()` || `const [structure, version] = await editor.read()`}}
answers what the window holds now, read in one turn so no edit falls between
two of its parts, and the version of its editing context then. The structure is
a copy of the kind the editor edits (a multitrack, a sequence, a symbolic
score, a curve) that the window does not change afterwards, whoever made what
it holds: the one handed over, or one the window opened empty or the hand
opened in it. {{alt `editor.version` || `await editor.version()`}} is the version alone, so a copy read
before can be told stale. **A take is samples, and samples cross by disk**:
the audio editor's `read` writes what the file in focus holds now to a sound
file (at a path given, or in a folder of the host's that lasts as long as the
host does), leaving the document as it was, and answers that file, which a
buffer reads. **What a hand changes is told** to the {{alt script || page}} that holds
the window, in every application: {{alt `editor.on_change` || `editor.onChange`}} is called after
a gesture, a verb or a step that moved what the window holds, and after an
edit that renders once its render lands, so a {{alt script || page}} reads again when it
is told rather than at intervals. **A window the {{alt script || page}} did not open is found
and taken by its id**: {{alt `app_windows()` || `await appWindows()`}} lists the applications' windows the
host holds, whoever opened them (a menu, a hand, another client), each with its
application, its title, whether a client holds it and the file its document is
in (`path`, none for an untitled document or a {{alt script's || page's}} structure), and
{{alt `open_app(window=listed)` || `await openApp(null, { window: listed })`}} answers the editor of one no client holds,
which is the {{alt script's || page's}} from then on: it reads what the window holds with
`read()`, hears its changes and its close, and the window asks before a close
loses work, since nothing of the {{alt script's || page's}} holds it. **A window outlives the
{{alt script || page}} that holds it**: `editor.release()` lets go of it, the structure
handed back as a close hands it, and the window goes on as the host's own,
with its work, until a client takes it; a window the code editor's menu opens
is the host's own from the start, and a session of the code editor that ends
lets go of its applications' windows rather than closing them, so the next
session finds that work and takes it. A {{alt script || page}} that goes lets go of what it
holds the same way: its host handle's `stop()` lets go of every application
window it holds<!-- python -->, and so does the interpreter's exit<!-- /python -->, and a host hears a
client on a TCP or WebSocket connection go and lets go of its windows itself.
A host a script booted ends with the script.<!-- python --> It runs on the host's event loop, which a
read through the window waits on: it notes the change, and the script reads
from its own thread.<!-- /python -->

**Two calls over one structure give two windows and one stack.** The editing
context belongs to the data, so an undo in either window steps the one order both
of them made. And a window composing several structures passes one context
(`edit(x, {{alt context=...)`), || { context })`),}} which is what makes it undo across a curve and a roll
in the order the edits happened.

**How an edit inverts is the shared crate's.** For a curve and a timeline the
state goes in with the payload and comes back as what the structure now is *plus*
what puts it back — one call, because the inverse has to be read before the edit
lands. A span of samples is the exception, and a real one rather than an
omission: the frames are in a server buffer, so the crate holds no state to
invert. What it shares there is the payload's shape and its coalesce key, and the
inverse rides on the wire — a stroke's event carries the run it wrote *and* the
run it replaced. The Python client writes a stroke's samples synchronously;
a page's buffer calls are asynchronous, so the web client queues them in order
rather than awaiting each, and that is the only difference between the two.

## A running node: `edit(node)`

A `Synth` — of a SynthDef, a FaustDef or a plugin — is not a document, and
`edit` opens it all the same: a window of its def's controls that nobody
wrote, {{alt `clausters.gui.editing.NodeEditor` || `gui.editing.NodeEditor`}}.

```python
freq = control("freq", 660.0, min=220.0, max=1760.0, warp="exp", unit="Hz")
node = Synth("tone")          # of a def with that control
editor = edit(node)
```

```js
const freq = control("freq", 660.0, { min: 220.0, max: 1760.0, warp: "exp", unit: "Hz" });
const node = new Synth("tone");          // of a def with that control
const editor = await edit(node);
```

The editor reads the def's controls as `/def_query` reports them — the same
record in every family — and the shared core decides what each becomes: a
slider over the range it declares, a toggle for a control of two steps, a list
for a plugin parameter whose steps have names, a number with arrows for one of
more steps than a groove holds. A control that declares no range is drawn over
the range its name conventionally has (`freq`, `amp`, `pan`, …), or else around
its default. Hidden and read-only parameters, and controls fixed when the node
starts (`"ir"`), are left out. Beside each control is its value as the server
writes it: the number with its unit, or a plugin's own words for it (`-6 dB`,
`Hall`).

**The host keeps the window, not the {{alt script || page}}.** Every control is
[bound](gui.md#values-that-never-come-back-to-the-script) to the node, so a drag
reaches the server with no round trip through the client, and every binding is
read back, so the window follows the node whoever changes it. A plugin of
thousands of parameters opens by groups (its modules) and pages of sixteen,
with a search field over the names; `{{api editor.search}}("cutoff")` and
`{{api editor.show_page}}(2)` do the same from the {{alt script || page}}, and
{{alt `editor.window["control:freq"]` || `editor.window.widget("control:freq")`}} is the widget of one
control (`"text:freq"` its text).

A running node's controls are the server's state, so nothing here enters an
undo order. A plugin's **own** window is something else: it opens on the
server's machine with `{{api node.open_plugin_editor}}()`, and the two can be
open at once, each following the other. To read or set a value as text from a
{{alt script || page}}, {{alt `node.get_text("freq")` || `await node.getText("freq")`}} and
{{alt `node.set_text({"freq": "880 Hz"})` || `node.setText({ freq: "880 Hz" })`}}.

## The score editor: `edit(score)`

**A `Score` opens in the score editor**, {{alt `clausters.gui.editing.ScoreEditor`, || `gui.editing.ScoreEditor`,}} and is edited **in
place**: the editor is the shared crate's and holds the very score the
{{alt script's || page's}} handle names, so `score.sheet()` and `score.mei()` read every
edit. `edit(score)` answers the editor, as it does for every structure. A score
read from a document somebody else wrote is written from its model when the
editor opens, so a press names an item of the model at once.

### Selecting and writing from the {{alt script || page}}

What a hand does on the page (selecting, moving a note, note entry, the
menus, the toolbar, the palettes and the dialogs) is the score editor's
chapter of the editor's manual, [The score editor](https://clausters-editor.readthedocs.io/en/latest/score.html). Every one of
those is a verb of the editor, so a pick and a method call are one path.

{{alt `editor.selected` || `await editor.selected()`}} is what is selected, as the model's item
ids, and `editor.select(items)` selects what it answers, so a selection
read is one to write. A slur, a hairpin, a dynamic, an ornament or a tempo
mark is picked as itself, and the page names each after the model
(`a-slur-2-11` is the slur from item 2 to item 11, `a-dynamic-n3` the
dynamic of item 3), so a line drawn in two parts, across a page break, is
one thing to pick, and `select` takes that name where it takes an item. A verb that asks for notes
reads the notes the selection is attached to.

Note entry is {{alt `editor.entry = True` || `editor.setEntry(true)`}}, the value it writes
{{alt `editor.value = (1, 8)` || `editor.setValue([1, 8])`}}, and `write("C")`, `chord("E")`,
`{{api enter_rest}}()` and the cursor's moves are its keys as members. The input
state is three settings, the value, `dotted` and `rest`, and the
accidental is both: with notes selected it is theirs (`accidental(alter)`),
and with none it is armed for the next note {{alt (`next_accidental`) || (`nextAccidental`)}}.
The keys of the selection and of note entry are bindings of the host's key
table, under `[gui.keys.score]` and `[gui.keys.note_entry]`.

### Without the chrome: the page and the handle

The chrome — the menu bar, the toolbar, the palettes, the dialogs — is how a hand reaches what the editor does when nothing else can: a
standalone host opens the application with nobody beside it, so there the
window is whole, always. A {{alt script || page}} has the handle, and can open the same editor
with none of it:

```python
editor = edit(score, chrome=False)
editor.on_change = lambda: process(score.render_events())
```

```js
const editor = await gui.edit(score, { chrome: false });
editor.onChange = () => process(score.renderEvents());
```

{{alt `chrome=False` || `chrome: false`}} is the page in its scroll, over the status line. Nothing else
is composed, so nothing else is engraved for, sent or kept current: the window
of the example is four widgets where the whole application is over two hundred, and
a quarter of the bytes. **The keys are not chrome and stay** — `N` and note
entry, the arrows and Delete over the selection, the space bar, Ctrl+Z —
since a key is a binding of the window and not an entry of a menu, and F1
lists every one of them on a sheet over the window. Every verb of the handle
stays too: one refused answers so, and the status line says why. What a
dialog asked is asked of the handle: a score with no file yet is saved with
`editor.save(path)`, and the window's close mark closes it at once, since the
score is the one the handle holds.

What a hand writes there is read where everything else is, on the score the
{{alt script || page}} holds: `score.sheet()` is its model and `{{api score.render_events}}()` the sequence it
renders into, and `{{api on_change}}` is told once per gesture, whoever made it. The
option is every editor's (`edit(x, {{alt chrome=False)`); || chrome: false)`);}} the score editor is the one
application with chrome today, so an editor with none opens the same either
way.

### The verbs, over what is selected

`move`, `scale`, `articulation`, `dynamic`, `ornament`, `grace`,
`accidental`, `{{api clear_marks}}`, `tie`, `silence`, `delete`, `voice`, `mark` (a
tremolo, a roll, a breath, let it ring, a fingering, a chord symbol), `lyric`,
`{{api beat_repeat}}`, `control` (a tempo mark, a direction, a rehearsal mark),
`{{api set_clef}}` and `spanner` (from the first selected note to the last) act on
what is selected, and `operate` applies any model operation. The measure
verbs — `{{api insert_measures}}`, `{{api remove_measures}}`, `{{api set_barline}}`, `{{api set_break}}`,
`{{api set_meter}}`, `{{api set_key}}`, `{{api set_ending}}`, `navigation` and
`{{api measure_repeat}}` — act on the measures the selection covers, `{{api set_staff}}` and
`group` on its staves, and `multirests` on the whole score. Each is one call
into the crate and one entry of the editing context's history, so Ctrl+Z over
the window walks it back.

**A transformation takes the measures the selection covers**, or everything
with nothing selected: `editor.transform("transpose", {{alt semitones=12)`, || { semitones: 12 })`,}} and likewise `"invert"`,
`"retrograde"`, `"stretch"` and `"repeat"`.

### The paper, the layout and the page's text

**The paper is the score's and the layout is the window's.** The score is drawn
on its paper — A4 until somebody chooses — as fixed pages one under another: a
window resize shows more or less of them and never re-flows the music, a drag
on blank paper pans and Ctrl with the wheel zooms. {{alt `editor.set_page("Letter", landscape=True, staff=800)` || `editor.setPage("Letter", { landscape: true, staff: 800 })`}} lays it
out on another (a paper by name — {{alt `editor.page["papers"]` || `editor.page.papers`}} lists them — or a `width` and
`height` of its own, the `margins`, the `staff` height; tenths of a millimetre,
the staff in hundredths), as an edit like any other: it is undone with the rest
and written into the MEI, so the score opens on that paper tomorrow.
{{alt `editor.layout = "continuous"` || `editor.setLayout("continuous")`}} looks at the same score as one system as long as
the music, with no page, and `"page"` goes back; that edits nothing.

**The page has text of its own**: the title and its subtitle, the composer and
the arranger, the lyricist and the translator, a copyright line and footnotes
are fields of the score, each written in a cell of the page's head or foot —
three columns by three rows, on the first page or on every page. Nobody having
moved it, a field sits where the printed page puts it: the title centred with
its subtitle under it, the words' authors on the left and the music's on the
right, the copyright centred at the foot of the first page, the footnotes at
the foot on the left; the page number is written from the second page on, at
the top outer corner: an even page's on the left, an odd one's on the right.
{{alt `editor.set_text("title", || `editor.setText("title",}} "Eight bars")` writes one, {{alt `editor.set_text("note", || `editor.setText("note",}} "* a footnote")` adds a footnote, and
{{alt `editor.set_text("composer", halign="left", pages="all")` || `editor.setText("composer", null, { halign: "left", pages: "all" })`}} moves one — each an entry of the history. A click on a text
says which field it is, and where it is written, on the status line, and **a
double click types over it where it is drawn**: the whole of it selected, so
the first key replaces it; Enter, or going elsewhere, writes it as one entry
of the history, and Escape leaves it as it was.

### Playing the score

**The score plays on the server, and the page's cursor follows it.** The space
bar over the window, the toolbar's transport (back to the start, play, the loop
switch) and the Transport menu play the score on a transport of its own —
{{alt `editor.play()`, `editor.stop()`, `editor.playing`, || `await editor.play()`, `await editor.stop()`, `await editor.playing()`,}} and `editor.transport` for the
transport itself, whose beats are quarters. **A selection is a stretch or a place**, as a
swept range and the position cursor are in the other editors: a measure —
a press on its staff — a selection extended with Shift, several notes, or
everything, is played from its first note to the end of the one that ends last,
once, or over and over with the loop on (`L`, the toolbar's switch and the
menu's are one switch); one note picked is where a play starts, and with
nothing selected it starts at the cursor and the loop repeats the whole score.
What plays is the score rendered into a
sequence, at the engraver's own time of 120 quarters a minute, which is the
time the page's cursor is drawn over; an edit made while it plays — and an undo
— is heard on from where the position is. The cursor is the transport's
position, which the host reads from the server it is a client of: the session's
own host, opened with {{alt `session.gui()`, || `await session.gui()`,}} is one, and with no host open the editor
has one opened as a client of the server it plays on. A host named by hand
that is a client of no server still edits the score and draws no cursor.

### The score's file

**A score is saved as itself.** {{alt `score.write(path)` || `await score.write(path)`}} writes it to a file as MEI —
notes, marks, slurs and hairpins, the meter and the barlines, the page setup
and the page's text, not a render of any of it — and {{alt `notation.Score.read(path)` || `await notation.Score.read(path)`}} reads one
back as the same page; it also reads MusicXML, ABC and Plaine & Easie,
whichever the engraver finds the file to be. A path names the disk<!-- web -->, and in a tab the page's own storage<!-- /web -->. The
score remembers its file (`score.path`), which is what the File menu's **Save**
and Ctrl+S write to; a score with none is asked for one, as **Save as...**
always asks, and **Open...** puts another document in the window. The same two
are `editor.save()` and `{{api editor.open_file}}(path)`. **New** puts an empty one there the
same way — one staff in the treble clef, common time, C major, four empty bars,
and no file yet — **Close file** leaves the window with none, and **Close**
closes it, each asking first where the window is the score's only holder and it
has changes its file does not hold ({{alt `editor.unsaved` || `await editor.unsaved()`}}): save, don't save, or
cancel.

**A score is exported as what it renders.** The File menu's **Export MIDI...**
and **Export clip...** — {{alt `editor.export(path)`, || `await editor.export(path)`,}} which takes the format from the
extension or as `"smf"` or `"clip"` — write the rendered sequence as a Standard
MIDI File or a MIDI 2.0 Clip File: the notes, a channel to a voice, the
dynamics as each channel's expression, the pedal on controller 64, at the
score's own tempo. It is the same
writing a sequence does (`{{api to_smf}}`, `{{api to_clip}}`), so what is
exported is what the roll shows.

### The score into a sequence, one way

`{{api score.render_events}}()` is the verb a timeline and a pattern have: it answers an
`EventSequence`, which is what plays and what a roll edits —
{{alt `edit(score.render_events())` || `edit(score.renderEvents())`}} is the score as notes with their automation — and nothing
made from that sequence travels back to the score.

Every sounding note is an event, a chord one event per note, and each still
says what it is on the page {{alt (`clausters.seq.event.NOTATION_KEYS`): || (`seq.NOTATION_KEYS`):}} the pitch as it is written, its
value, its staff and voice, its marks. A voice renders on a channel of its own.
A staff's dynamics and hairpins are a curve of its channels as well as each
note's attack; on a staff with two voices the same curve is on both channels,
named as one group. A hairpin is straight in amplitude from its first note's
onset to its last one's, and one that ends on no dynamic holds the level it
reached until the next one. A note held under it carries the hairpin as its
own curve over `amp` too, so a crescendo moves inside a held note on a synth,
which listens to no controller. Which of the two an instrument hears is the
reading's — a struck sound hears the attack alone, a sustained one the curve
as well: {{alt `interp={"dynamics_as": "attack"}` || `interp: { ...notation.interpretation(), dynamics_as: "attack" }`}} writes no curve and no
note carries the hairpin, `"curve"` leaves the attacks unmarked, and `dynamics_cc` names the controller
(11, expression). What is no note's — the meter, the key, the clefs, the page
and its text, a slur — is kept in the sequence's `notation` section.

**Which MIDI specification the sequence is written for** follows from what its
notes carry, by one rule. A curve is a channel's or one note's, whatever the
specification, and the specification is what says the second. So a score whose
notes carry no curve of their own renders as MIDI 1.0, a channel to a voice.
One with a glissando — a note bending on its own — is MPE where the score is
one line, since there each note takes a channel and the line's own curves the
master's; and MIDI 2.0 where it is several voices, which says a note's curve
and a channel's side by side.

**A sequence names its parts, and keeps how it is read.** A part is what a
page names an instrument by and what plays it: its name and short name, how
many consecutive staves it is written on, the channels its notes are played
on (or an MPE zone), how its polyphony is written — in voices, or in one voice
with ties — and its transposition. A page read from the sequence puts each
note on its part's staves, by its channel (the notes of a part with more
staves than channels split at middle C), and takes each staff's name and
transposition from its part. A part written with ties is one voice of chords,
each note cut and tied where another starts or ends; written in voices, as
many a staff as it says. The two are the same music, and changing one for the
other changes no event. A sequence that names none reads
as one part per staff, a staff to each channel its notes are on, and
`{{api parts_stated}}` says which of the two it is. Its `reading` is the options a page is
read with (the meter, the key, the smallest value...), stored with the
sequence, so a score editor opened over it and a multitrack's box drawn as a
page read it alike. Both are edits, and both are undone as one.

```python
seq.parts = [{"name": "Piano", "abbr": "Pno.", "staves": 2, "channels": [0, 1]},
             {"name": "Clarinet in B flat", "channels": [2], "transpose": -2}]
seq.reading = {"meter": "3/4", "division": 8}   # how every page of it is read
seq.parts_stated                                 # True; [] goes back to one part per staff
```

```js
seq.parts = [
    { name: "Piano", abbr: "Pno.", staves: 2, channels: [0, 1] },
    { name: "Clarinet in B flat", channels: [2], transpose: -2 },
];
seq.reading = { meter: "3/4", division: 8 };   // how every page of it is read
seq.partsStated;                               // true; [] goes back to one part per staff
```

**A performance is written as notation in one edit.** {{alt `seq.to_notation(reading, || `seq.toNotation(reading,}} writing)` reads the sequence into a page with the reading's options over its own and every part written in `"voices"` or with `"ties"`, and renders the page back into it: its notes where they are written, each with its staff, voice and written value. What plays each note, the tempo map, the parts and the curves the page does not write are kept, and `seq.notated(...)` answers a converted copy instead. **A sequence says its format** (`seq.format`), and the way back is a copy too: {{alt `seq.as_midi("1.0")` || `seq.asMidi("1.0")`}} (or `"mpe"`, `"2.0"`) answers the sequence as its performance written for that MIDI spec, every notation key and the `notation` section left out and what sounds kept, refused where a curve has no spelling in the spec, and `{{api seq.as_events}}()` answers it as a sequence of events for the server. A format says which of a note's lengths it holds: `dur`, the written one, is the time from an attack to the next, and `sustain` is what sounds; a page and a sequence of events hold both, and MIDI the second alone. An edit on a page over a sequence writes in the sequence's format and never changes it. A roll shows any of them but MIDI as its page, in its notation mode, which converts nothing.

**What a sequence written as notation sounds is derived from what is
written.** Its notes still hold what they sound — how long each is held, how
loud, which goes on from which, the dynamics' and the pedal's curves — and an
edit of its page writes back only what it changed. `realize` writes it all
again from the page: a staccato short, a dynamic a level, a slur that joins
one line, a pedal held. What is written stays as it is, and it is one edit.

```python
seq.realize()                                   # as the default interpretation plays a page
seq.realize({"detach": 0.8})                    # or as another one does
```

```js
seq.realize();                                 // as the default interpretation plays a page
seq.realize({ detach: 0.8 });                  // or as another one does
```

### A sequence as plain data, and in parts

What the editor made is in the events, and a {{alt script || page}} often wants it back as
numbers of its own. `{{api to_rows}}` chooses the keys and answers a list of {{alt tuples || rows}} in
that order:

```python
seq = score.render_events()
seq.to_rows("midinote", "dur")        # [(60.0, 1.0), (62.0, 0.5), ...]
seq.to_rows("at", "pitches", "value") # where, and as written
```

```js
const seq = score.renderEvents();
seq.toRows(["midinote", "dur"]);         // [[60, 1], [62, 0.5], ...]
seq.toRows(["at", "pitches", "value"]);  // where, and as written
```

A key is read as the event means it, not as it happens to spell it: a note
written by its `degree`, its `freq` or only its `pitches` has a `midinote`, and
one that states a `velocity` has an `amp`. `"at"` is the event's beat; a key
the event does not hold is {{alt `None`. || `null`.}} That is one row per event, the sequence as
it is placed.

{{alt `line=True` || `{ line: true }`}} answers the other shape, **one line played back to back**, the way
a pattern writes one: notes that start together are one row whose differing
keys hold lists (a chord), `dur` is the time to the next row, and a silence is
a row of its own, every key {{alt `None` || `null`}} but its `dur`. `{{api EventSequence.from_rows}}`
reads either shape back, so a list of plain numbers is a sequence a roll opens:

```python
line = seq.to_rows("midinote", "dur", line=True)   # [(None, 0.5), (60.0, 1.0), ([64.0, 67.0], 1.5)]
again = EventSequence.from_rows(line)              # the same notes, at the same beats
```

```js
const line = seq.toRows(["midinote", "dur"], { line: true });  // [[null, 0.5], [60, 1], [[64, 67], 1.5]]
const again = EventSequence.fromRows(line);                    // the same notes, at the same beats
```

A score of several voices is not one line, and `separate` takes the sequence
apart: `seq.separate("voice")` answers a new sequence for each voice,
`"staff"` one for each staff and `"channel"` one for each channel. Each part
holds its events with the ids they had, the curves of its channels, the tempo
map and what the whole says of its page, cut to the part — by voice or by
staff a part is a score of its own, whose staff is the top one. Each names the
specification the rule above gives it, so a voice with a glissando separated
from a score in MIDI 2.0 is MPE on its own. A part is read as a line, or put on
a track of its own:

```python
for voice in score.render_events().separate("voice"):
    print(voice.to_rows("midinote", "dur", line=True))
```

```js
for (const voice of score.renderEvents().separate("voice")) {
    console.log(voice.toRows(["midinote", "dur"], { line: true }));
}
```

### A sequence on its page

A sequence has two presentations, and `view` chooses between them: the roll,
which is its default, and the page it is read into.

```python
take = EventSequence.from_smf(open("take.mid", "rb").read())
page = edit(take, view="score", meter="3/4", division=8)   # the score editor, over the take
roll = edit(take)                                          # and a roll over the same take
```

```js
const take = seq.EventSequence.fromSmf(bytes);
const page = await gui.edit(take, { view: "score", meter: "3/4", division: 8 });  // the score editor, over the take
const roll = await gui.edit(take);                                               // and a roll over the same take
```

The sequence is still the structure — `page.structure` is `take` — and the
score on the page (`page.score`) is a reading of it, by the transcription the
{{alt keyword arguments || options}} say {{alt (`Score.from_events` || (`Score.fromEvents`}} describes them). **Opening changes
nothing**: a take keeps the times and the lengths it was played with, and the
page writes each note on the nearest value it is told to.

**An edit on the page changes in the sequence only what it changed on the
page.** Move one note along its staff and that event's pitch moves, written
as the page spells it; every other event stays as it was played — its time,
its level, its curves, a bend drawn by hand. Write a note in and the ones after
it are later by its length, each as far off the beat as it was. Mark a
dynamic and the levels after it are the mark's, with no note moved in time.
What was written is in the event's notation keys from then on, so the page
reads it back, and what the page says of itself — a meter, a key, a slur —
goes into the sequence's `notation` section where the edit changed it.

**The entry is the sequence's.** The page and every roll over the same
sequence are one history: Ctrl+Z in either window takes back the last edit
wherever it was made, a note dragged in the roll is redrawn on the page, and
`take.history.undo()` walks the same order from the {{alt script. || page's own code.}} What plays is
the sequence itself, as it was performed, and not a render of the page.

A `Score` held as itself is unchanged by any of this: `edit(score)` edits a
document that is saved as MEI, and `{{api score.render_events}}()` goes one way.
{{alt `examples/editors/edit_notes.py` || `examples/editors/edit-notes.html`}} opens a sequence in two rolls and on its
page.

{{alt `examples/notation/score_editor.py` || `examples/notation/score-editor.html`}} is the whole of it: a document opened, operated on, edited,
played, saved and rendered.

**A window holds one document, and may hold none.** Opened over no score it has
none, its File menu making or opening one (`{{api new_file}}()`, `{{api open_file}}(path)`). **Which document the
window holds is not an edit**: New, Open and Close file (`{{api close_file}}()`) take the place of
the one there, whose undo order goes with it, so nothing walks back across them.
The {{alt script's || page's}} score holds what the window left it as, and the editor goes on
holding the window ({{alt `has_document`, || `hasDocument()`,}} and `read()` for the document there
now); where the window is the score's only holder and it
has changes, the same form a close asks in asks first. A file that does not read
leaves the window as it was. `save(path)` answers once the file is written: only
then is the path the score's. `Score.load(mei)` is an edit of the document, one
entry of the history, and its file stays.

## The multitrack: tracks, take lanes, regions

The model a multitrack editor edits is the one the three classic
applications are built over — the audio editor, the multitrack editor and the
score editor, over one document.

The vocabulary is the field's own:

- A **source** is samples. It lives outside the multitrack — the file's
  table says where — and is never overwritten.
- A **region** is one placed thing: a span of the timeline (where it starts, how
  long, its fades, which of the overlapping ones is on top) plus what fills it.
  Six regions over one source are six identities and one source, referenced
  rather than copied. That is the whole of non-destructive editing.
- A **take lane** is one of a track's several contents, an ordered list of regions.
- A **track** holds several take lanes and **plays one**, which is what comping is:
  record six passes into six take lanes, then take from each.
- An **automation** is a curve over one parameter, in the multitrack's time:
  a **port** of its track's or its region's strip (`gain`, `pan`, `width`,
  `mute`), named by its holder and the port
  (`track.automation.find("pan")`). `{{api strip_ports}}` says what each
  port is: its range, its unit, and whether its curve only steps, as a mute's
  does.
- The **multitrack** is the tracks plus what there is one of: the tempo
  map, the meter map, the markers, the loop. They are there and not on a track
  precisely so that no two tracks can disagree about them.

```python
from clausters.document import Content, Fade, Multitrack, Tempo

multitrack = Multitrack()
multitrack.set_tempo(Tempo(at=0.0, tempo=1.6))       # beats per second: 96 a minute
bar = multitrack.tempo_map().secs_at(4.0)            # where the second bar begins

drums = multitrack.tracks.add("drums")               # a Track, with one take lane
hit = drums.active_take_lane.regions.add(bar, 2.5, Content.onto(take))
hit.fade_in = Fade(0.01)
drums.automation.add({"port": "gain"}, [(0.0, 1.0), (8.0, 0.5)], name="gain")
multitrack.markers.add(bar, "verse")

written = multitrack.write()          # the crate's JSON
multitrack = Multitrack.read(written)
```

```javascript
import { Content, Fade, Multitrack, Tempo } from "clausters/document";

const multitrack = new Multitrack();
setTempo(new Tempo({ at: 0, tempo: 1.6 }));              // beats per second: 96 a minute
const bar = tempoMap().secsAt(4);                        // where the second bar begins

const drums = tracks.add("drums");                       // a Track, with one take lane
const hit = drums.activeTakeLane.regions.add(bar, 2.5, Content.onto(take));
hit.fadeIn = new Fade(0.01);
drums.automation.add({ port: "gain" }, { points: [[0, 1], [8, 0.5]], name: "gain" });
markers.add(bar, "verse");

const written = write();              // the crate's JSON
Multitrack.read(written);
```

**What a {{alt script || page}} reads and writes is objects.** A `Multitrack` is a handle over
the multitrack the shared crate holds — the very one a multitrack editor opened
on it edits — and `multitrack.tracks`, a track's `{{api take_lanes}}`, a take lane's
`regions`, the curves of a track or a region (`automation`) and
`multitrack.markers` are live collections: iterate them, index {{alt them, || them with
`item(i)` where Python indexes,}} and `add`
answers the object it made. Each object is a view of what the multitrack holds,
not a copy, so after a hand drags a box in the window the `Region` a {{alt script || page}} holds
reads where it now is; the same structure read twice is the same object. A
change is made through the object it changes — `hit.position = {{alt 4.0`,
`hit.place(other_lane, position=4.0)`, || 4`, `hit.place(otherLane, { position: 4 })`,}} `drums.muted = {{alt True`, || true`,}} `hit.remove()` —
and no call takes or answers an id: the ids are the crate's. A tempo entry, a
meter entry, a span, a fade and a region's `content` have no identity of their
own, so they are read as values and written whole through what holds them. A
structure the multitrack no longer holds — removed, or undone away — leaves its
object **detached**: `held` is false and reading it {{alt raises, || throws,}} until an undo brings
it back.<!-- web --> A multitrack is a handle over
the core, so the core is loaded (`loadCore`) before one is made.<!-- /web -->

**A change is a turn of the multitrack's history, when it has one.**
`multitrack.history` is that history — the undo order every editor open on the
multitrack shares — and asking for it, or opening an editor, is what gives a
multitrack one. From then on each change made through the objects is an entry
the windows redraw and one Ctrl+Z in a window takes back, and {{alt `with multitrack.history("tidy"):` || `multitrack.history.entry("tidy", () => { ... })`}}
makes everything inside it one entry. A multitrack
nobody asked a history of changes freely and records nothing.

A **region** is the model's word and a **clip** is the picture's: a clip, a track
row, a waveform are what the host draws; a region is what an edit names. And
everything placed is placed in **seconds** — a region, its fades, a curve's
points, a marker, the loop — while what fills a region is measured in its own
source's units, so the two are not the same axis. The tempo and meter maps are
structures the multitrack holds rather than its axis: a ruler draws beats and bars
from them and a snap reads them, and an edit of the tempo moves no region. A
multitrack saved in beats, before this, is converted when it is read.

### Editing a multitrack: the verbs a multitrack admits

The multitrack has an edit vocabulary of its own, and every change made through
its objects is one of its verbs: a region's place is `placeregion`, its length
and window `trimregion`, its fades `faderegion`, a
curve's points
`setautomation` and whether it is shown `showautomation`, a marker
`setmarker`. The same vocabulary is reached as data
through the door every other structure is — `{{api domain_edit}}`, with `MULTITRACK` as
the vocabulary: hand over a multitrack as the crate's JSON and an edit, which
names what it moves by the ids the JSON holds, and take back the multitrack as
it now stands and the edit that puts it back.

```python
from clausters.document import MULTITRACK, domain_edit

edited = domain_edit(
    MULTITRACK, written,
    {"intent": "placeregion", "region": 3, "track": 1, "take_lane": 2,
     "position": 16.0, "layer": 0},
)
edited["applied"]                       # True
edited["state"]                         # the multitrack, as JSON, with the region moved
edited["current"]                       # the edit that puts it back
```

```javascript
import { domainEdit, MULTITRACK } from "clausters/document";

const edited = doc.domainEdit(doc.MULTITRACK, written, {
    intent: "placeregion", region: 3, track: 1, take_lane: 2,
    position: 16, layer: 0,
});
edited.applied;                     // true
edited.state;                       // the multitrack, as JSON, with the region moved
edited.current;                     // the edit that puts it back
```

A gesture that comes to several edits — a block of regions dragged, a move
and a split — goes through `{{api domain_edit_all}}` instead, which applies them **as
one: all of them or none**. One edit refused refuses the gesture, and the
multitrack comes back as it was, with the reason; otherwise each edit that
landed comes back beside the edit that puts it back, to undo in the reverse
order. Calling `{{api domain_edit}}` once per edit is how a gesture comes to be left
half applied.

```python
from clausters.document import domain_edit_all

gesture = domain_edit_all(MULTITRACK, written, [move, split])
gesture["applied"]                      # False if either was refused
gesture.get("reason")                   # and then why
gesture["pairs"]                        # [{"forward": ..., "backward": ...}, ...]
```

```javascript
import { domainEditAll } from "clausters/document";

const gesture = doc.domainEditAll(doc.MULTITRACK, written, [move, split]);
gesture.applied;                    // false if either was refused
gesture.reason;                     // and then why
gesture.pairs;                      // [{ forward, backward }, ...]
```

The verbs, in groups. What a **track** is: `settracks` (the tracks
now, whole — adding, removing and reordering are one verb, because all three
say the same thing) and `setactivetakelane`, which is comping's one verb. What a
**region** is: `settakelane` (a take lane's regions, whole), `placeregion`, `trimregion`,
`splitregion`, `joinregions` and `faderegion`. What a **parameter** is worth, a
track's, a region's, a send's, an effect's or the master's: `setparameters`, the
values by name (`"track/10/gain"`, `"region/7/pan"`, `"track/10/fx/1/room"`,
`"master/gain"`). What the **multitrack** holds:
`setautomation`, `showautomation` (one curve shown or hidden, which a
reopened multitrack keeps), `setcomment` (what is written about a track),
`setmarker`, `removemarker`, `setrange` (the loop
or the punch span), `settempomap`, `setmetermap` and `setdefaults` (what a
region is when it does not say, and whether overlaps crossfade).

Three things about them are worth knowing before you write against them.

**Moving a region to another track is one edit.** Where a region is means track,
take lane *and* second, and an intent is absolute — so `placeregion` states all three
together. One entry in a history, one undo, and no moment in between where the
region is on no take lane at all.

**A region's fades are its own, with a default.** Every edge of a region —
a box of samples or a box of notes alike — fades: by its own `{{api fade_in}}`/`{{api fade_out}}` where
it states one, and by the multitrack's default where it does not, which is
15 ms of equal power until `{{api multitrack.default_fade}}` says otherwise {{alt (`None` || (`undefined`}} for none at all).

**A crossfade is two fades over an overlap**, not a third object. Two regions
on one take lane that overlap are crossfaded by the edit that made the overlap: a box a hand moves,
trims or pastes over another writes the crossfade into the two regions' own fades
— the earlier one's fade out and the later one's fade in cover the overlap —
in the same undo step as the move, so the more they overlap the longer the
crossfade, and there is no crossfade to lose track of or keep in step with the
two fades. Only an edge on the default, or one the crossfade wrote, is written:
an edge the region states — drawn by a hand, set by a script — is kept, shorter
or longer than the overlap. A crossfade follows its overlap when a later edit
moves it, and goes when the overlap does. A script states the fades it wants
and gets them. That is a facility of editing and it can be turned off —
`multitrack.crossfade = {{alt False`, || false`,}} a `setdefaults` edit like any other — after which
an edit writes no crossfade and an overlap it makes is the two summed; turning it
off or on changes no region, only the edits that follow.

**A split and a join ask you for the content.** They are the two edits that
change how many regions there are, and the two the crate will not work out on
its own: the cut is on the multitrack's axis and a window into a source is on
the content's — a recording's seconds read at a playrate, a node's own beats —
and this document converts between the two *never*. So `splitregion` takes
`left_content` and `right_content` and `joinregions` takes `content`, from you,
who knows how the content is read. Omit them and both halves go on reading what
the region read.
Both also invert as `settakelane`, the take lane's previous contents: nothing smaller
describes putting back a region that was made out of two.

Everything else the vocabulary does it does the way the tree's does — absolute,
idempotent, refused rather than merged when it was made against a multitrack that has
moved. The multitrack carries **its own version** for exactly that: an editor of the
multitrack is not editing the tree, so one counter for both would make every edit to
either look like a change to both.

## Editing a multitrack: `edit(saved)`, and what it plays

A `Multitrack` opens with the same
verb the others do, and what opens is the **multitrack**, the GUI host's
application: one widget drawing its own ruler, its own track headers, its own
automation rows and its own boxes, in a window of the host's, playing on an
engine of its own.

```python
from clausters.gui.editing import MultitrackFile

saved = MultitrackFile.open(path)              # or a Multitrack, untitled
editor = edit(saved, title="multitrack")
```

```ts
import { MultitrackFile } from "clausters/gui/editing";

const saved = await MultitrackFile.open(path);   // or a Multitrack, untitled
const editor = await edit(saved, { title: "multitrack" });
```

The document names a **source id**, never a path; the file's table says
where each source is, and the application reads the takes from there<!-- web --> (in a
page, the page's own storage)<!-- /web -->.

**The multitrack sounds.** Each track's regions are read from their files into
the track's readers, and an edit moves where they are read from without making a
node, so a box moved while it plays is heard where it was dropped with nothing
that is sounding cut. The window carries the transport row that goes with it
(rewind, play/pause, stop, and where the multitrack is), and
`editor.transport.play()`, `pause()` and `stop()` are the same verbs from a
{{alt script. || page.}} **The space bar is play/stop**: a stop goes back to the position
cursor, so the play cursor lands where the mark is. **Alt and a drag** anywhere
on the window marks a **time range**, as a drag does in the audio editor: the
space bar plays it from its start to its end, and the loop switch (**L**) loops
it, or the whole multitrack with no range. From a {{alt script || page}} a pass over a range is
{{alt `editor.transport.play(start, || `await editor.transport.play(start,}} end, {{alt looping=True)`. || { looping: true })`.}} **Where a pass ends** is
switched by **Shift+L**: rolling on past the contents, or stopping where the
last region ends — the Transport menu's *Stop at end* and the tool beside Loop
are the same verb, and `{{api editor.stop_at_end}}()` the {{alt script's. || page's.}} A region placed past
an end marker takes the marker with it. An end is where a pass stops and nothing
else: it bounds no view, and a window scrolls and zooms out past it. A multitrack
keeps it as `MultitrackFile.end`, so a multitrack opened again stops where it stopped
before.

Two cursors, and only one of them is placed: a click on the ruler — or on the
slack between boxes — puts the **position cursor** down, which is where the next
play starts, and a stopped transport is cued there. The playhead is never placed,
so stop goes back to the mark rather than to the top -- and **rewind** is what
puts the mark itself back at the top, which is a statement about the cursor and
not about the transport.

**A curve is heard.** A track's level, its mute and its solo reach what plays
it, and so do the automation drawn on a track and the envelope drawn inside a
box: each names the `gain` port of what it is on -- the same port the header's
knob writes -- so a point dragged while the multitrack plays is heard where it is
drawn.

**And a track shows what it produces.** The strip in each header is one column
per channel over that track's own output, after its clips, its curves and its
fader. It is read in decibels, which is what makes it legible: the column is
green up to the alignment level (-18 dBFS), ambers through the headroom above
it and is red in the last six decibels before full scale, with the peak it
reached held beside it.

{{alt `examples/editors/edit_multitrack.py` || `examples/editors/edit-multitrack.html`}} is the whole of it, by ear and by eye.

**Files come in as File > Import brings them.** {{alt `editor.import_audio(paths, copy=False, at=None, track=None)` || `await editor.importAudio(paths, { copy, at, track })`}} brings sound files into the multitrack: each file a source of the multitrack and a box of its whole length starting at `at` (seconds; the window's mark when not given). The first goes on `track`, on top of what it overlaps there, and each further one on a new track of its own right below it; with no `track` every file goes on a new track at the end, named after its file. **A file is read where it is, and never written**: with `copy` it is copied into the multitrack's `audio/` folder first and the multitrack reads the copy, and a compressed file (FLAC, Ogg, MP3...) is always decoded there, since a box reads its samples in place -- so either needs a multitrack with a folder, and an untitled one outside a project says so. {{alt `editor.import_midi(paths, split=True, tempo=None, ...)` || `await editor.importMidi(paths, { split, tempo, ... })`}} brings in a Standard MIDI File or a Clip File the same way, a box of notes as long as its sequence sounds: with `split` each MIDI track that plays notes is a sequence on a track of its own, named after it, and without it the file is one box whose source is the file itself. `tempo` says whether the multitrack takes the first file's tempo map; left out, it does when the multitrack holds no region yet. **An import is one entry of the history**, the tracks it made and the tempo with it, and it ends once what it placed is measured, so a save asked next has nothing to wait for. In the window the File menu's Import submenu asks the same: the files in a chooser, then whether to copy them or how to read a MIDI file, the track the hand holds and the mark. {{alt `examples/editors/import_multitrack.py` || `examples/editors/import-multitrack.html`}} does each of them.

## The presentation: what a window shows, beside what the multitrack is

Where a window is looking, how far it is zoomed, what the hand is holding, how
tall each track is drawn — none of that is what the multitrack *is*, and all of it is
state a person loses on a reopen unless something writes it down.

So it is a **`MultitrackView`**, and it sits **beside** the model rather than
inside it: a view object parallel to each model object rather than a child of
it, presentation on one side and functional data on the other, both readable
and writable from a script. A `TrackView` is therefore looked up by the track's
id, and a `Multitrack` round-trips the same whether or not a view of it exists.

```python
from clausters.document import Span
from clausters.gui.editing import MultitrackFile, MultitrackView

window = MultitrackView(name="arranger", visible=Span(0.0, 48.0), quant=4.0)
window.track_view(drums).height = 96.0
window.track_view(drums).take_lanes_shown = True      # comping open
window.selected = [20, 32]

saved = MultitrackFile(multitrack=multitrack, views=[window])
```

```javascript
import { Span } from "clausters/document";
import { MultitrackFile, MultitrackView } from "clausters/gui/editing";

const window = new MultitrackView();
window.name = "arranger";
window.visible = new Span(0, 48);
window.quant = 4;
window.trackView(drums).height = 96;
window.trackView(drums).takeLanesShown = true;      // comping open
window.selected = [20, 32];

const saved = new MultitrackFile();
saved.multitrack = multitrack;
saved.views = [window];
```

**There is more than one of them.** A multitrack drawn in two windows has two views
and they disagree on purpose — the arranger snapping to a bar, the editor below
it to a sixteenth — which is why a file carries a list rather than a view.

**A view entry for something the multitrack no longer holds is dropped.** `prune`
does it, and the rule is the one this project already fixed a class of defects
by adopting: state goes when the thing goes. Keeping it is worse than losing it,
because a height kept for a track that is not the same track is a defect that
looks like a feature.

```python
window.prune(multitrack)      # True when something went
```

```javascript
window.prune(multitrack);     // true when something went
```

**What a view never reaches.** Not the document, and not the history: a view is
not edited through an intent, an undo never puts a scroll back, and nothing here
is consulted when an edit is applied. A multitrack's file may carry one because
reopening a multitrack into the window it was left in is what every program in the
field does — and a reader that ignores the field opens exactly the same music.

## The document, and who edits it

Everything above is this client's own surface. Underneath it there is one
authoritative model — the **document** — and it lives in a Rust crate that every
client binds: this one, the {{alt web || Python}} client, and a GUI host running standalone with
no language attached at all. That is not an implementation detail you can ignore
once you edit from more than one place, so this section says what crosses.

{{alt **`clausters.form` || **The `form` namespace}} has no door to it, and that is deliberate.** It had one until
2026-09-06 — a bridge that converted its elements to the crate's JSON — and it
was removed with the turn that made the multitrack a model of its own. What a
multitrack is written with now is {{alt `clausters.document`, || `clausters/document`,}} above; what the crate's
own document holds is a **leaf as an id, a kind and a configuration it never
interprets**, and a generator travels as a *reference* the way a project file
references a plugin rather than serializing it. A generator *is* code, in the
language that wrote it, so no format owns one; what the document guarantees is
that it does not lose it.

A leaf whose reference nothing here can resolve is **frozen** — it draws, it
holds its place, and it makes no sound. That is the floor, not a failure: it is
what a multitrack means where the language that wrote it is not running.

<!-- web -->
Because a document is one format for several languages, the two event keys this
language spells its own way (`addAction`, `hasGate`) are written the way the file
and the wire say them (`add_action`, `has_gate`) and read back the same way. Every
other key is a def's control name, which is one string in every language.
<!-- /web -->

### An edit is applied in one place

{{alt `clausters.document` || The `document` namespace}} is the door to it — the same surface in both clients, name for name. The crate is the only thing
that applies an edit. A client does not apply and
then report — it hands over the document and the **intent** and receives the new
document plus what happened:

```python
from clausters.document import apply_intent

result = apply_intent(
    doc,
    {"intent": "place", "node": 3, "offset": 4.3},
    against={"version": doc["version"]},   # the state you were looking at
    quant=1.0,                             # the musical grid, in beats
)
result["outcome"]["effective"]   # {"intent": "place", "node": 3, "offset": 4.0}
result["outcome"]["reason"]      # "snapped to the grid"
```

```ts
import { applyIntent } from "clausters/document";

const result = await applyIntent(
    doc,
    { intent: "place", node: 3, offset: 4.3 },
    { against: { version: doc.version },     // the state you were looking at
      quant: 1.0 },                          // the musical grid, in beats
);
result.outcome.effective;        // { intent: "place", node: 3, offset: 4.0 }
result.outcome.reason;           // "snapped to the grid"
```

Three properties are worth knowing because they change how you write against it.

An intent is **absolute**: it states the value the edit *results in*, never an
increment. So applying one twice leaves the same document, and a view that drew
an edit optimistically can leave its picture standing over whatever comes back
instead of recomputing anything.

It states the **whole** value, so **absence is a value**. A `place` describes a
placement entirely: one carrying no `dur` is a placement with *no length*, and
the element's own is what plays. That is not a shorthand for "leave the length as
it is", and where it matters is an inverse — the undo of the first resize of a
clip has no `dur` to carry, because before that resize there was none. The same
holds a level down: a member whose node carries no configuration is a leaf
configured as it was made, which is what an undone trim hands back.

There is **no success flag to branch on**. `effective` is the edit describing the
document as it now stands, so *applied*, *applied transformed* and *refused* are
one shape — a refusal is simply the previous value handed back. `applied` says
whether anything moved and `stale` says whether the refusal was someone else
having changed the document underneath you, which is a different thing to tell a
person than "not here".

A **structural** edit redraws itself. A split, a join or a cut changes which
clips exist, and a widget that was not there cannot travel as a property — so the
editor redefines the window for those, and for an undo of one. A placement, a
length or a curve does not: it is a value the host already has a widget for, and
it travels with the acknowledgement.

### Undo: the history belongs with the document

An editor's undo is not the editor's. The history lives in the same crate as
the document, beside the data it inverts, and `undo` / `redo` step through it:

```python
# after an edit in the window
editor.can_undo                  # True
editor.undo_label                # "move the point"
editor.undo()                    # it springs back, and the window is told
editor.redo()                    # and forward again
editor.history_entries           # ["move the point"]
editor.go_to_state(0)            # to any state, in one step: here, before the first entry
```

```ts
// after an edit in the window
editor.canUndo;                  // true
editor.undoLabel;                // "move the point"
editor.undo();                   // it springs back, and the window is told
editor.redo();                   // and forward again
editor.historyEntries;           // ["move the point"]
editor.goToState(0);             // to any state, in one step: here, before the first entry
```

Wire them to two buttons the way the transport is wired, by name:

```python
win["undo"].on_event(lambda v: editor.undo() if v == 1 else None)
```

```ts
win.widget("undo").onEvent((v) => { if (v === 1) editor.undo(); });
```

The keyboard needs no wiring at all: **Ctrl+Z** and **Ctrl+Shift+Z** over the
window reach the same history, because the host sends them as an `"undo"`
addressed to the *window* rather than to a widget — undo is aimed at no place
under the cursor — and the editor answers it like any other event.

**Why the history is not kept here** is the whole reason it is worth explaining.
A log an editor keeps sees only the gestures *that editor* made — so a {{alt script || page}}
that edits the data, a second view on the same structure, or a re-render leaves
it describing something that has moved on, and undoing then writes a state
nobody was ever in. One history per structure, wherever the edits come from, is
the only version of this that stays true.

So the history belongs to the **data**, and two windows over one structure find
the same one:

```python
from clausters import edit
from clausters.defs import Env

curve = Env([0, 1, 0], [0.1, 0.9])
first = edit(curve, sample_rate=sr)
second = edit(curve, sample_rate=sr)      # a second window, same structure
                                          # drag a point in either window
second.can_undo                           # True: it is showing the data that moved
second.undo()                             # and the point springs back in both
```

```ts
import { edit } from "clausters";
import { Env } from "clausters/defs";

const curve = new Env([0, 1, 0], [0.1, 0.9]);
const first = await edit(curve, { sampleRate: sr });
const second = await edit(curve, { sampleRate: sr });   // a second window, same structure
                                                        // drag a point in either window
second.canUndo;                                         // true: it is showing the data that moved
second.undo();                                          // and the point springs back in both
```

**Every message reaches every editor**: each open editor is handed the whole stream and answers for the
widgets it drew, so another window's events fall through untouched.<!-- python --> An editor is
driven by `apply` rather than by `pump` — `pump` dispatches to the widget handles
a script registered — and the host's event loop calls the first before the second, in one
order.<!-- /python --><!-- web --> Nothing pumps in a page: the host's messages arrive as calls, and each editor answers its own.<!-- /web -->

An edit in one window **reaches** the others, which nothing else would do: an
acknowledgement goes to the window whose gesture it answered. It arrives as
props — the placement, the length, the notes — and only a structural edit (a
split, a cut, an undo of one) redraws them whole, for the same reason a redefine
is not what answers a drag.

That holds for a window over a *part* of the multitrack too — a dedicated roll of one
track edits through the multitrack's history rather than opening a second one
over the same notes. What each window keeps for itself is what a window can see:
its selection, its zoom, which layer the hand is on. None of that is ever an
entry in a history, which is the same line drawn twice.

Two consequences follow, and both are the point rather than a limitation. The
**grid is applied by the crate**, not by the editor: a drag states where the
hand put it, and what comes back is where it landed — so a redo replays the
*snapped* value and cannot snap a second time. And an **inverse is an ordinary
edit**, so undoing needs no second path: it is the same intent machinery running
backwards, and the window adopts the result exactly as it adopts a snap.

### The window's verbs, from a script

Every command a window has — a menu entry, a key, a tool — is a **verb**, and
the verbs are an API: the script that opened the window asks for them the way
the hand does. `editor.verb(name)` asks the host to perform any verb of the
window on what its focus or its main view holds, through the same dispatch a
key and a tool end in, and each verb has a named member that is one line over
it:

```python
editor.select_all()          # Ctrl+A
editor.copy()                # Ctrl+C
editor.to_end()              # End
editor.paste()               # Ctrl+V
editor.verb("view_all")      # R, through the door every member is over
```

```javascript
await editor.selectAll();          // Ctrl+A
await editor.copy();               // Ctrl+C
await editor.toEnd();              // End
await editor.paste();              // Ctrl+V
await editor.verb("view_all");     // R, through the door every member is over
```

What a verb edits comes back as the edit a hand made — recorded, drawn,
undone with Ctrl+Z — and the call {{alt returns || resolves}} once the window has done it, renders and all, so the
next line reads what it edited: a selection by pitch after a split finds
both halves, and a cut after a reverse cuts the reversed take. The same
holds for a hand and a key below. A verb the window refuses (not available
now, a name it has no verb for) {{alt raises a `ValueError` || rejects with a `RangeError`}} with the reason its status
bar shows. A verb needs a window: with none open, `verb` answers {{alt `False`. || `false`.}} `docs/verbs.md` in the repository lists
every verb with the member that asks for it.

**A window's picture** is asked for the same way: `editor.capture(path)`
writes what the window shows as a PNG and answers the path once the file is
whole. It is drawn with the render the screen is drawn with, so it is the
screen's picture, and it waits for the turns before it, so what a verb or a
gesture edited is in it:

```python
editor.select_all()
editor.quantize()
editor.capture("out/tidy.png")      # the window, as a PNG
```

```javascript
await editor.selectAll();
await editor.quantize();
await editor.capture("/out/tidy.png"); // the window, as a PNG
```

The path is on the host's disk, a relative one being the script's when the host
is on this machine ([Files by their path](data.md#files-by-their-path))<!-- web -->, and in a tab the page's own storage<!-- /web -->. With no window open the call {{alt raises `RuntimeError`. || rejects.}}

**A hand** is played to the window the same way: `editor.drag(start, end)`
presses at `start`, moves along the line to `end` and releases there, and
`editor.click(x, y)` presses and releases at one point. The host hands each
event to the window's gesture machine as the mouse's own, so a scripted drag
is the drag: the grid snaps it and a constraint holds it, and what it edits
comes back as a hand's edit does. The points are in the window's device
pixels, which are a capture's, so what a script finds in the picture is where
it points:

```python
editor.snap_to_grid = False
editor.drag((450, 416), (700, 416))     # a note, a little later
editor.capture("out/dragged.png")
```

```javascript
editor.snapToGrid = false;
await editor.drag([450, 416], [700, 416]);    // a note, a little later
await editor.capture("/out/dragged.png");
```

**What a window costs** is asked for the same way: `editor.activity()`
answers what the host did for it since it opened — frame ticks, frames drawn
whole or only their live layers, the queries those ticks sent the server, the
bytes downloads brought — and `demand`, the reasons it is ticking now. A
window with nothing moving in it has an empty `demand`: an audio editor that
is stopped draws nothing and asks the server for nothing until something
changes, and a window that cannot be seen (scrolled away<!-- web -->, or in a tab in the
background<!-- /web -->) is not ticked at all. With them
come what its drawn frames cost by phase: placing the tree, drawing it into
meshes, writing them to the card, recording the pass and presenting it.
`editor.profile(seconds)` takes two readings that far apart and answers what
moved between them, and `{{api format_window_profile}}` reads it out:

```python
from clausters.gui import format_window_profile

profile = editor.profile(2.0)
print(profile["demand"], profile["live"])   # [] 0 while stopped
print(format_window_profile(profile))
```

```javascript
import { formatWindowProfile } from "clausters/gui";

const profile = await editor.profile(2.0);
console.log(profile.demand, profile.live); // [] 0 while stopped
console.log(formatWindowProfile(profile));
```

`host.activity(window)` and `host.profile(window, seconds)` ask it of any
window.

**What a quantize, a drag and a paste land on is a grid in beats**, a
sixteenth until you choose another: {{alt `editor.grid = 1.0` || `editor.setGrid(1)`}} for whole beats, `0`
for none. It is read through the structure's tempo map, so a line is a beat
wherever the tempo puts it, and what a quantize leaves is written into the
document on its beat exactly — a note quantized to the third beat is at
`3.0`, not at a second that rounds near it. The grid itself is the window's,
like its zoom: setting it is no edit.

**Snap to grid is a switch beside it**, on by default: with it off a drag, a
paste and a split land where the hand puts them, and a quantize still moves
onto the grid. G in the window, the View menu and the toolbar's magnet flip
it, the magnet drawn held while it is on, and so does {{alt `editor.snap_to_grid = False` || `editor.setSnapToGrid(false)`}}.

### What the hand marked, and what it swept

Two things on a multitrack window are marked by hand and are not edits —
nothing in the multitrack changes — and each is read in the type it is of.
**What is held** is regions: a click, Ctrl+click, Shift+click or a marquee over the boxes,
and {{alt `editor.selected` || `await editor.selected()`}} answers them as the `Region` objects of this multitrack.
**What is swept** is a time range, a Shift+drag on the ruler, over every track, and it is the
transport's: `editor.transport.span`, in seconds, the one the space bar plays
and `L` loops.

```python
editor.selected                    # [Region(...), Region(...)]
editor.select(list(track.take_lanes[0].regions))
editor.unselect()                  # hold nothing
editor.transport.loop(1.0, 3.0)    # the band drawn, the loop on
editor.transport.span              # (1.0, 3.0)
```

```ts
await editor.selected();           // [Region, Region]
await editor.select([...track.takeLanes[0].regions]);
await editor.unselect();           // hold nothing
await editor.transport.loop(1.0, 3.0);   // the band drawn, the loop on
editor.transport.span;             // [1.0, 3.0]
```

Both are the picture's state: they enter no history, and a {{alt script || page}} setting one
is drawn the way a hand setting it is. The notes editor reads the same two
words — its `selected` is events, its span the transport's — and the audio
editor's selection is samples.

What is screen state is asked for the way every other route here is: by the **placement**. A
widget id is the picture's name for a widget and is minted afresh every time the
window is redrawn, so nothing that has to outlive a redraw is keyed by one — the
same rule the history follows, one level down: identity belongs to the data,
never to the view.

### Cut and paste, and what an editor of placements may do

The host's clipboard verbs reach the editor as two more events — or a {{alt script's || page's}} `cut()` and `paste()`, the window's verbs — and it answers
them the way it answers everything else — by deciding nothing an intent could
decide:

```python
# Ctrl+X over a selection covering a clip
editor.can_undo              # True: a cut is an edit, so it inverts
```

```ts
// Ctrl+X over a selection covering a clip
editor.canUndo;              // true: a cut is an edit, so it inverts
```

A cut whose selection **covers a clip** removes that placement, through the
document, undoably. A cut running **across** one implies a new length for the
samples under it, and that one is refused with the reason travelling back, so
the window can say why rather than appearing to ignore the key.

A paste places what the clipboard holds, and the three verbs are **one
mechanism**: a block of notes copied out of a roll is written onto the roll the
paste addresses as an ordinary edit of its notes — the same call a drag on a
note goes through — so it is one entry on the pile and one undo takes the whole
block back. Where the clipboard holds *samples* the answer is a refusal, because
audio with neither a source nor a source's owner is not something an editor of
placements may invent: writing samples is the job of whoever owns them, against
a working copy, which is a different thing from placing elements in time.

The position a paste names is on the **timeline's** axis, and a roll's notes are
in its clip's own time, so a clip placed at beat 2 holds its own note 0 there —
the editor converts, and the block keeps the spread it was copied with.

## Saving: the document plus where its sources are

A document says what plays when and deliberately not where a source lives — in a
running system a source is a server buffer, a mapped file or a rendered result,
and the tree has no business knowing which. A **document file** is the document plus
that missing half:

```python
from clausters.document import Source
from clausters.gui.editing import MultitrackFile

saved = MultitrackFile(multitrack=multitrack, provenance={"script": "song.py"})
saved.sources[7] = Source.file("takes/vocal.wav", lifetime="external")

saved.save("song.json")
saved = MultitrackFile.open("song.json")
```

```ts
import { Source } from "clausters/document";
import { MultitrackFile } from "clausters/gui/editing";

const saved = new MultitrackFile();
saved.multitrack = multitrack;
saved.provenance = { page: "song.html" };
saved.sources.set(7, Source.file("takes/vocal.wav", "external"));

await saved.save("song.json");
const reopened = await MultitrackFile.open("song.json");
```

`save` writes the crate's JSON and `open` reads it back; `write` and `read` are
the same two steps without the file, for a caller that keeps it elsewhere. The
file is on the same filesystem `Buffer.read` names: the disk<!-- web -->, and in a tab the
page's own storage<!-- /web -->.

**A multitrack's file says whose it is.** Every application's file is JSON, so the
extension cannot tell them apart: the file's `metadata` names the application of
the host it belongs to, {{alt `{"application": "multitrack"}`, || `{ application: "multitrack" }`,}} and `MultitrackFile`'s
`metadata` holds it. A file written before the field existed is the multitrack's,
and `read` refuses one whose metadata names another application rather than
reading it as an empty multitrack.

A source's **lifetime** is what makes saving honest: `external` is the user's own
file, which is never written; `session` is persisted beside the document;
`temporary` is a destructive edit's working copy. Saving in the middle of such an
edit promotes the working copy (`saved.promote(id)`) and **leaves the edit
open** — a save is not an edit, and refusing to save until you decide would
block the safest habit in the program.

`provenance` is a reference to whatever produced something, carried and never
interpreted. It is what makes re-generating possible without the format knowing
how, which is the same rule the opaque generator follows one level down.

A buffer read from a file knows its `path` and is written as that file; one allocated in this run is
written **volatile** (`Source.volatile()`) — it existed only while the {{alt process || page}}
did, and a file that promised otherwise would reopen with silence where it
promised samples. A path inside the multitrack's own folder is written relative, so
the pair of files moves together, and in a project so is any path inside the
project, with a `..` for each folder up, so the project moves whole; one outside
stays absolute, because a save never claims to own the user's file.

**A sequence of events is a source too**: `Source.events(notes)` puts an
`EventSequence` in the table, and a region whose window names that source is a
window onto its beats, in seconds through its tempo map. The table holds the
handle itself, so a save writes what an editor did to it, and **writes it as a
file of its own**, as a take is one: a Standard MIDI File or a Clip File for one
written for MIDI, a `.clseq` for any other, in the multitrack's `sequences/`
folder, which the multitrack then names. A sequence read from a file with {{alt `EventSequence.open(path)` || `await EventSequence.open(path)`}}
(see [Event sequences](timelines.md#event-sequences-events-as-data)) is written
only when it was edited, and never over that file unless it is in the multitrack's
own folder (in a project, in its `sequences/`): an edit of the user's file is
saved beside the multitrack under its name, and one read from a score as a
sequence, the score left as it was. A sequence for no MIDI spec is a file when it was opened from one or saved as one; built in the script, it stays inside the
multitrack's file, which holds one whole. `saved.sequences()` hands the handles back. Such a box draws the notes it reads and plays them from the transport's event
lane, into its track: the track's fader, its curves, its mute and its meter are
over its notes as they are over a take (below, "What a multitrack is as
nodes"). And **a double click on it opens its roll** — a notes editor over the
same sequence, in the multitrack's undo order, which edits what the box draws:
both hold one sequence, and nothing is copied. `{{api editor.open_roll}}(region)` opens the same window
from the {{alt script || page}}, or finds it open, and answers its notes editor, whose
`structure` is the multitrack's sequence for the box.

Three questions a save asks the table, and each has an answer rather than an
exception: `saved.volatile()` is what is not written down anywhere,
`{{api saved.open_edits}}()` is what is still undecided, and `saved.dangling()` is
what the multitrack names and the table does not hold — **every** take lane walked, not
only the ones that play, because an alternate take names its source whether or
not anyone has chosen it yet. A file whose table does not cover its own
multitrack is reported so, rather than reopening with a take that draws nothing
saying why.

## Reopening: structures, not a description

`MultitrackFile.read` gives the multitrack and its table back, and by itself that is half a
verb: every take is a bare source number. The other half — what a source *is*
while it plays — is the multitrack application's, which resolves the table as
it opens the file:

```python
from clausters.gui.editing import MultitrackFile

saved = MultitrackFile.open(path)
editor = edit(saved)
```

```ts
import { MultitrackFile } from "clausters/gui/editing";

const saved = await MultitrackFile.open(path);
const editor = await edit(saved);
```

Each take is read from its file **once per source**, a relative path against
the folder the multitrack was opened from: two clips over one take are two windows
onto one take, never two copies that drift apart on the first edit. A **join**
is read from the takes it is made of, so it plays the spans the file states. What
is read and how is the shared crate's, so the {{alt web || Python}} client and `clausters-gui
--multitrack` open the same multitrack the same way.

A *volatile* source opens unresolved rather than as a lie -- its box drawn,
placed and silent -- and the rest of the multitrack opens: half of it is worth
opening. And a generator whose reference `defs` does not have keeps what it last
**rendered** as its floor, which is the same thing a host with no language
attached shows.

The editor's `save` waits for storage confirmation. It writes the contents
captured when the save began: an edit made while it waits remains unsaved.
Failure preserves the previous destination and checkpoint, so saving can be
tried again. A close that asks to save waits for this confirmation too.
A save or a measurement that fails publishes nothing and leaves the multitrack
free to edit at once: its work has nothing on disk to restore.

## Mixing is the multitrack's

A **track** carries its own mix: `muted`, `soloed` and `level`, the fader as
a linear gain. A muted track is silent, and while any track is soloed so is
every track off the soloed ones' path: a soloed track keeps the bus tracks it
reaches and the tracks that feed it heard, and a track marked `{{api solo_safe}}` is
never silenced by a solo. The rule is the multitrack's, applied where it is
played, and the document only marks the track; a track's own mute is kept
under a solo.

```python
bass, lead = multitrack.tracks
bass.muted = True
lead.level = 0.5
```

```ts
const [bass, lead] = multitrack.tracks;
bass.muted = true;
lead.level = 0.5;
```

They are fields of the track and are written with it, so a multitrack reopens
mixed the way it was left, and the editor's track header is drawing the
multitrack rather than remembering something of its own — pressing mute there goes through the log and
undoes like any other edit. What is *drawn* is read unmixed: a muted track keeps
its clips, its notes and its length, because a picture that emptied when the
toggle was pressed would report silence as absence.

A track's **height** is the other kind of thing and is in no document. It says
nothing about what the multitrack is; resizing a track (its header's bottom edge)
changes the view and no file.

## What a multitrack is as nodes: the channel strip, three times

A multitrack is a picture and a sound, and this is the second one. What plays it is
not a driver a script writes: it is three GraphDefs over **one** shape, the
channel strip every fixed-channel mixer has had for fifty years.

```text
in -> [pre-fader inserts] -> fader (+ mute) -> pan/width -> [post inserts] -> out
```

A **track** is that strip over what its regions read, and the **master** is
that strip over its tracks. A region's own gain, its fades and its envelope are
read with its samples -- the track's reader sums the regions under the play
position, each at its gain -- and a region's gain and a track's gain are both
real and they are different stages: the first corrects the take, the second
mixes it, which is why an envelope on a region is not another name for the
track's fader.

**A box of notes is a strip of its own.** Its notes are voices the transport's
event lane makes and frees as it plays, and each is told the bus of its box as
its `out`; the box is the same strip over that bus, into its track. So the
track's fader, its curves, its mute and its meter are
after a note as they are after a take, and the box has its own. What a note is
before that is the note's: its def, its velocity, the curves inside it. What
this asks of a def is the convention an event already has — an `out` control
that names the bus it writes, and the one after it for a second channel. The
built-in `default` has one; a def without it sounds where it was written to,
past the track. A MIDI message or a command in a box goes where it names, and
no strip reaches it — a muted track leaves those out instead.

The multitracks of it are named once, in `clausters_core::graphs::mixer`, and both clients
bind the same names: `gain`, `pan`, `width`, `mute`, and a box's own `at`,
`span` and `start`. **The knob in the header, the automation curve and a
`/node_set` all write the same port of the same instance** -- that is what makes
an automation whose target says `gain` drive the gain the header shows, rather
than a second thing spelled the same.

Two words are worth keeping apart, because confusing them is the classic mixer
bug and `pan` is one name for both:

- Over a **mono** source, `pan` is a pan: an equal-power law that puts about
  -3 dB on each side at the centre. The same signal sent to both sides instead
  would be 3 dB too loud in the middle.
- Over a **stereo** source, `pan` is a **balance**: it attenuates one side and
  leaves the centre untouched. A pan law here would take 3 dB off every strip,
  and there are three of them in a row.
- Past **two channels** there is no image to move: a track as wide as its
  widest region -- up to eight channels -- has a strip of gains, and `pan`
  and `width` move nothing on it. Its channels reach the master through a
  fixed matrix: each channel the master has reads the track's channel of the
  same number, and the track's channels past the master's are routed onto the
  master's first ones again, so a six-channel track on a stereo multitrack is
  heard whole, folded onto two. Its meter is a column per channel.

Which one applies follows from the source's width -- `Track.channels` and
`Multitrack.channels`, both fields of the document, because the width decides
the mix and reopening a multitrack has to give back the mix it was left with.
A track's fader is `Track.level`, a field for the same reason: what a multitrack
sounds like is the multitrack's, not a key one client reads out of a table it was
only meant to carry.

A strip writes an output bus of its own and a **send** carries it onward at a
gain -- one node between a track and the master. That is what lets a meter mean
something: every track writes into the master's mix, so a meter there would read
the sum and call it the track. A meter is a **slot** on a strip, so a multitrack
nobody is looking at holds none, and each one writes one control bus per channel
-- one number a block, with the fall and the peak hold applied by the engine, so
two windows cannot draw two different falls off one signal.

And the transport plays the multitrack rather than a client stepping it: each
track's reader reads the position the engine publishes, so moving a box hands
the track its regions again and a locate is no message at all.

## Effects: a chain on a track, a region and the master

The strip's `[inserts]` are a **chain** of effects, and a track, a region and
the master each have one: `Track.effects`, `Region.effects` and
`Multitrack.master.effects`, each a list of `Effect`. An effect is a def
named by its name in the server's store -- a SynthDef, a FaustDef, a
GraphDef or a hosted plugin's def alike, since to the server each of them is
a plugin -- the values of its controls, and whether it is **bypassed**.
Setting the list is one edit, which one undo puts back.

```python
from clausters.document import Effect

track.effects = [Effect("eq", values={"gain": -3.0}), Effect("verb")]
multitrack.master.effects = [Effect("limiter")]
```

```ts
import { Effect } from "clausters/document";

track.effects = [new Effect("eq", { values: { gain: -3.0 } }), new Effect("verb")];
multitrack.master.effects = [new Effect("limiter")];
```

What makes a def an effect is the convention a box of notes already uses: an
`in` control naming the bus it reads and an `out` control naming the one it
writes, in place (`ReplaceOut`), with the next bus for each further channel.
A def made for one channel on a wider track is played once per channel. Its
author may say what it is where its buses do not, in its `metadata`
(`{"kind": "effect", "tags": ["reverb"]}`), which is what the editor's
browser reads.

An effect's `id` is its chain's own, so a curve over one of its controls
names it by its owner, `fx/<id>`, and keeps naming it after a reorder. A
bypass fades the effect out so it does not click and pauses it; a removal
frees it, and what a reverb was ringing stops there. The editor's effects
panel is described in the editor's manual.

## Routing: buses, outputs, sends and folders

The session's **buses** are `Multitrack.buses`, each a `Bus` with an id, a
width and a name. A track's `output` is the bus its signal goes to (`None`,
the master); its `sends` each carry it to a bus at its own `level`, `pan`
and mute, from a **tap**: `"pre_effects"`, `"pre_fader"` (heard whatever
its fader says) or `"post_fader"`. A track whose `feed` is a bus is a
**bus track** (or a return): it plays what reaches that bus, summed. A **folder** is
a track whose `folder` is set or that has `children`: it holds them, to
show, hide, mute, solo and select them together, and carries no signal of
its own. With `{{api route_children}}` and a bus as its `feed` it **sums**
them: the output of each child that names none goes to its bus. A folder
that does not sum has no strip and plays nothing. A track whose `hidden` is
set takes no row and has no strip in the editor, nor does what it holds; it
sounds as it did. A track's `comment` is free text about it, saved with the
multitrack.

```python
from clausters.document import Send

verb = multitrack.add_bus(2, "Reverb")
returns = multitrack.tracks.add("Reverb")
returns.feed = verb.id
returns.effects = [Effect("verb")]
lead.sends = [Send(verb.id, tap="pre_fader", level=0.5)]
multitrack.master.level = 0.8
```

```ts
import { Send } from "clausters/document";

const verb = multitrack.addBus(2, "Reverb");
const returns = multitrack.tracks.add("Reverb");
returns.feed = verb.id;
returns.effects = [new Effect("verb")];
lead.sends = [new Send(verb.id, { tap: "pre_fader", level: 0.5 })];
multitrack.master.level = 0.8;
```

**A loop is allowed**: two tracks may feed each other through buses, and
the loop is heard with one block of delay, the same at every reopening,
since the tracks are made in the document's order. A loop whose gain
reaches unity grows, as in any mixer. The master is as wide as the
multitrack (`channels`, up to eight), and a narrower destination takes a
wider signal through the standard downmix. A send's id is its track's own,
so a curve over its level names it by its owner, `send/<id>`, and the
port `gain`. The editor's mixer is described in the editor's manual.

## Links and the VCA: link sets

An edit link, a mix link and a VCA are one structure, a **link set**
(`Multitrack.links`, each a `LinkSet`): member tracks and what they share.
`edit` shares the selection, so a box held on one member holds the boxes
of the others over the same time. `mix` names what a member moved moves on
the others (`"gain"`, `"pan"`, `"mute"`, `"solo"`), by the same offset when
the set is `relative` and to the same value when it is not; the rule is the
edit's that states the tracks, so a script moving one member moves the
others in the same entry of the history. A set's `vca` names a track with
no audio whose fader, mute and gain curve scale the members' gain without
moving their faders; VCAs nest, and soloing one solos what it scales.

```python
drums = multitrack.add_link([kick, snare], mix=["gain", "mute"])
vca = multitrack.tracks.add("VCA")
multitrack.add_link([kick, snare], edit=False, mix=[], vca=vca)
```

```ts
const drums = multitrack.addLink([kick, snare], { mix: ["gain", "mute"] });
const vca = multitrack.tracks.add("VCA");
multitrack.addLink([kick, snare], { edit: false, mix: [], vca });
```

A link changes no routing: it carries no signal, and summing tracks is a
bus track's.

## Where a recording lands

A `Buffer` holds a take and a `RecordingStream` follows one as it is written,
and neither puts one in a multitrack. `take` does:

```python
from clausters.form import take

song.add(take(recorded, instrument="player"), offset=8.0)
```

```ts
import { take } from "clausters/form";

song.add(take(recorded, null, null, { instrument: "player" }), 8.0);
```

It is a `Vector` whose length is the samples' own — frames over the rate they
were recorded at — which is the one line every script used to write by hand.
Without an `instrument` it is structure: it draws and it extends the multitrack, and
it emits no event, which is the `Vector` rule rather than a special case.

### Name what the file cannot carry

A document holds a **reference** to an algorithm and never the algorithm — a
generator is code, in the language of whoever wrote it. So reopening hands each
reference to whoever can resolve it and takes back whatever that caller has,
which means the reference must be something you can produce on the way back
in. A def and an
automation carry a name of their own and need nothing; a pattern does not, so
name the **element**:

```python
bass = Sequence(pbind(midinote=pseq([48, 55], 2), dur=1.0), name="bassline")
```

```ts
const bass = new Sequence(pbind({ midinote: pseq([48, 55], 2), dur: 1.0 }), null, null, { name: "bassline" });
```

A name is a label, not an identity: nothing addresses an element by it, and two
elements may share one — which is what naming *the same algorithm used twice*
looks like. An **unnamed** leaf is written with no reference at all and comes
back **frozen**: drawn, placed, silent, contributing its extent and emitting
nothing. That is not the file being lossy; it is what a multitrack means
somewhere its language is not running, and it is what a `standalone` host with
no interpreter shows for every generator in the multitrack.

The same name is what a view labels a track with, so naming a track
is worth doing before it is worth needing.
