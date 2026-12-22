# Roadmap — what is open, sorted by what kind of work it is

*Rewritten 2026-08-26. The previous sequence was two numbered phases and a list
of what they deliberately left out; what it stopped describing is the tree as it
stands, where almost nothing pending is a phase and most of it is either a small
gap found by use or a milestone left hanging at the edge of a closed track. So
the order is no longer by date but **by kind**: what is a fix, what is a review
somebody has to sit through, what is an unfinished milestone, and what is a
track nobody has opened. A rewrite **drops what is done** and reorganizes what
is left: this file is not a record of anything, and the record of what shipped
is the git history and each plan's own checkbox.*

**This file is temporary, and it defines nothing.** It is a working index over
pending work that lives, already written, across several `PLAN.md` files —
milestones with their own labels, and entries in a plan's "Found by use",
"Future directions" or "Open decisions" lists. A line here says only *what kind
of thing* an entry is and *what it is related to*; the content, the decisions
and the acceptance are read in the plan that owns it, and if the two disagree
the plan wins and this file is stale, which is the normal way for it to be
wrong. When what it holds is exhausted the file goes away; nothing is ever
written here first, but for the faults found on 2026-12-22, which the user had
written here whole ("Fixes", and the first entries of "Waiting on a decision").

**The destination this order serves**, restated 2026-09-06 when the arrangement
stopped being a projection: **the three classic applications over one document**
— an **audio editor**, a **multitrack editor** and a **score editor**, each
built on the session in `crates/clausters-document` (source, region, lane,
track, automation), each programmable from the GUI host and driven identically
from every client, on a model **usable and correct at real sizes** rather than
at an example's.

**What that replaced**, so the change is not silently absorbed: the destination
used to be "a composition built in Python, drawn as a multitrack editor". The
model under it was `clausters.form`, a client-side tree with the multitrack
*projected* out of it, and a projection has nowhere to keep the state a
multitrack actually has — which track a thing is on, its order, its placement,
its identity. That state ended up in the widget tree, which is drawn, and
drawing frees. `FormEditor` was removed on 2026-09-06 with its examples, its
tests and the book chapter built on it; `clausters.form` is retained frozen as a
small set of data structures with no view. The design that replaces it is
`crates/clausters-document/PLAN.md`, "The turn: the arrangement stops being a
projection" (`O21`-`O24`).

**Taken first, and everything below is read against it**: `O21`-`O23` closed
2026-09-06 and 2026-09-07, and of **`O24` — the three applications** the
**multitrack editor** is done: `O25`-`O33` put its projections, its
conversation, its playback and the application itself in the shared crates, run
by the standalone host and bound by both clients, and a saved session opens and
sounds from all three. **The application-scope track is closed**
(`crates/clausters-gui/PLAN.md`, AP track): the samples editor is the second application
in `crates/clausters-apps`, and the undo order over both is the crate's editing
context, in both clients and the standalone host. The applications after the
multitrack — a buffer editor, the notes editor, the score
editor, and which composed views get one — are milestones of
`crates/clausters-apps/PLAN.md` (`X2`-`X6`, `X11`), each opened on a question rather
than on a design; the notes editor is done but for its recording, and the
score editor is done, and its options whose behavior is not defined yet
continue in `X11`.

Where the work lives:

| Track | File | What it is |
|---|---|---|
| `Ox` | `crates/clausters-document/PLAN.md` | the document: tree, intents, log, session, bindings |
| `Xx` | `crates/clausters-apps/PLAN.md` | the applications over the document, each written once |
| `Dx`, `Hx`, `Ax`, `Kx`, `Ex`, `Gx`, `Lx`, `Px`, `Nx`, `Vx`, `Yx` | `crates/clausters-gui/PLAN.md` | the GUI host: gestures, undo from the hand, measured layers, the widget API, the patcher, the score model, the host seen and driven by a script, the parameter |
| `Cx` | `clients/python/PLAN.md` | the Python client |
| `Wx` | `clients/web/PLAN.md` | the web client |
| `Mx`, `Sx`, `Tx`, `Rx`, `Bx`, `Ux`, `Jx` | `crates/clausters-server/PLAN.md` | the server, its engine in the browser (`Bx`), and third-party plugins (`Jx`) |
| `APx` | `crates/clausters-gui/PLAN.md` (AP track) | the application scope: the window set, the derived widget id, the reconcile, one undo order |
| `Qx` | `crates/clausters-notate/PLAN.md` | from a performance to a page: beats, quantization, meter, voices, spelling |

Entries that carry no label are **plan entries, not milestones** — they are named
by their own title and by the plan that holds them. **A pointer names the plan
and the section, and quotes the entry's title verbatim**, so it is found by
searching for the title rather than by reading the plan through. If a search
comes up empty, this file is stale and the plan is right — that is the normal
failure, not a sign the work vanished.

**What gets written down, here or in a plan: what is still open, and nothing
else.** A bug found and fixed in the same pass is **not** an entry — its story
(what was wrong, why, how it was fixed) belongs in the **commit message**, which
is the record of what shipped. What may survive it is the *general* thing it
exposed: a class of problem nothing covers, a rule nobody stated, a decision
nobody took. That is written down, as an open item, and the bug is not. Closing
a checkbox that was **already** open is the other case and stays right: that
entry was pending, and it keeps the record of what was wrong.

The sections, in this order, and the line between them. A section is here
while it holds an entry and goes when its last one does; the headings carry no
number, so one coming or going moves none of the others.

- **Fixes** — something is wrong, missing or duplicated, and what to do about
  it is already known. No decision stands in front of the work.
- **Tests and reviews pending** — work that is not a change to the tree at
  all: somebody has to run something and watch it. It is separate because it
  is the one kind of work nothing in CI does and nothing in a plan's checkbox
  implies.
- **Milestones left hanging** — numbered milestones in a plan whose track is
  otherwise closed, split by whether a decision comes first.
- **Ports** — what waits for the work to reach another platform: it cannot be
  checked, or built, on the one the project runs on, and it is taken with the
  rest of that port rather than alone.

## Fixes

Faults found on 2026-12-22 by driving the applications from a script, each
confirmed in a fresh session, and the change of rule the user decided that day,
which is taken first. **These are the exception to this file's rule: they are
written here whole and in no plan**, by the user's decision, with the cause and
the test of each. A fixed one leaves this list, and its story goes in the
commit that fixes it. Paths are under `crates/`.

### Taken first, the two in one change

- ⬜ **In MIDI mode a hand changes what a note sounds, and only that**
  *(2026-12-22, decided by the user)*. What is written may differ from what
  sounds: `dur` is the written length, the time between attacks that a pattern
  states, and `sustain` is what sounds, which in MIDI ends at the note off. An
  edge dragged on a roll in MIDI mode, and a note cut there by monophonic
  editing, change `sustain` alone; what is written is changed in notation mode,
  and an edit made for a file format follows that format's rules. Today
  `set_sounding` (`clausters-editing/src/notes.rs`) moves `dur` too where the
  two were equal, so shortening a quarter of a pattern writes an eighth and a
  rest with a legato of 1 and stays a quarter with 0.8 or 1.1. **What it
  takes:** the rule in `set_sounding` and in its test, the roll's table in
  `docs/app-behavior.md`, and the decision in `docs/decisions/notation.md`. It
  lands with the entry after this one, without which a last note drawn and then
  shortened is written as long as it was.

- ⬜ **A note holds a written length only where one was written** *(2026-12-22,
  decided by the user)*. A note drawn on the roll in MIDI mode and a note read
  from a MIDI clip (`clausters-document/src/events/midi.rs`) are given a `dur`
  that copies their `sustain`, and nothing tells it from one a pattern stated.
  They hold `sustain` alone, and the page, which already reads `sustain` where
  there is no `dur`, writes them from what sounds. **What it takes:** every
  reader that takes a missing `dur` for a beat: the list of events
  (`length_of`, `clausters-document/src/events/rows.rs`) and the `Event` of
  both clients, whose default of 1 reaches a page written from pairs of a beat
  and an event. **What it leaves:** a sequence saved before with the two equal
  still holds the copy, and its last note, shortened, is written as long as it
  was; no reading tells those from a pattern with a legato of 1.

### They lose work or write something else

- ⬜ **A group dragged without being held first is put back by the next edit**.
  Dragging a box of a group that is not selected moves the whole group in the
  document and that one box in the window; the next edit of any box writes the
  window's old places back, and a file saved after it has lost the move. The
  group follows in `clausters-document/src/multitrack/picture.rs`, and the
  answer to the hand leaves the followers out: `clips` is not among the props
  of `DERIVED` (`clausters-apps/src/multitrack/editor/landing.rs`). **Test:** a
  `clips` report that moves one member is answered with the others' places.

- ⬜ **Inserting a measure beside a change of meter moves the music across the
  barlines**. Insert Before on the first bar of a score in 3/4, or on a bar
  that carries a change, and Insert After on the bar before one.
  `insert_measures` (`clausters-notation/src/operators.rs`) measures the new
  rest with the meter of the bar it pushes, and `shift_grid` then moves that
  meter along with the bar. **Test:** the rest is as long as the new bar and
  every later note keeps its beat.

- ⬜ **Insert Before and then Remove takes the bar of notes as well**. A measure
  selection names its bar by number and its items by id; after the insert the
  number is the new bar's and the ids the old one's, and `ops_over`
  (`clausters-apps/src/score/verbs.rs`) acts on both. A design error: one
  selection with two identities. The precedent is in `docs/app-behavior.md`, a
  cut or a paste that moves the frames clears the selection. **Test:** select a
  measure, insert before, remove, and the notes remain.

- ⬜ **A field of the inspector gives its keys to the document behind it**.
  While a number is typed in the multitrack's inspector, Ctrl+A selects every
  box and Enter writes the number to all of them, Delete removes the box held
  and Ctrl+Z undoes the document. The number element
  (`clausters-gui/src/host/elements/number.rs`) answers copy and paste alone,
  and the rest falls through to the window's work; the text element answers
  them all. **Test:** with a number being typed, select all, delete, cut and
  undo leave the boxes alone.

- ⬜ **A click on a box leaves the track held**. A header clicked, then a box,
  then Delete twice: the second removes the track. The track in hand is kept in
  two fields, and the click clears `held_tracks` and not `track`
  (`clausters-gui/src/host/elements/multitrack/hand.rs`), which drawing, Delete
  and paste read. **Test:** after the two clicks, no track is held and Delete
  with no box held removes none.

- ⬜ **A point added to a curve is added twice**. Ctrl and a click on a curve of
  the multitrack leaves two points on one spot once the curve is edited again.
  Read from the code and not traced: the owner answers with the point on a
  whole frame, `stands_with` (`clausters-gui/src/host/structures/points.rs`)
  allows a millionth of one, and `adopt` (`clausters-gui/src/host/held.rs`)
  puts the hand's own back beside it. A regression of `5ef5951a5`; the roll's
  lanes share the path and need checking. **Test:** press, state the list with
  that point on its frame, release, and one point was added.

- ⬜ **An undo writes a dynamic nobody wrote**. After an undo the page is read
  again from the sequence, and a note comes with an mf: the accent its place in
  the bar gives is stored in `amp`, and `levels_read`
  (`clausters-document/src/events/transcription.rs`) reads it back as a
  dynamic. **Test:** over a sequence, the page after an edit and the page read
  again from the sequence are one page.

- ⬜ **A tie is lost by undo and redo**. Two tied notes are stored as one event
  of the whole length, by the rule of `clausters-document/src/events/score.rs`,
  while the page that made the tie goes on showing its own two; an undo and a
  redo read the page again and it shows one longer note. The sound is the same.
  **Test:** the one of "An undo writes a dynamic nobody wrote".

### They keep something from being used

- ⬜ **A take drawn in no window holds back every waveform after it**. A
  multitrack opened for the first time can show no waveforms, and neither does
  any window opened after it until the host starts again. When a list of takes
  is replaced, `forget` (`clausters-gui/src/host/fetch.rs`) drops their
  requests and not their entries in `owed`, and those hold the places of
  `PEAKS_IN_FLIGHT` for good. The page shares the code and was not tried.
  **Test:** more takes owed than places, a new list, and only the new ones are
  asked for.

- ⬜ **Play over a range loops with the key and plays once with the button**.
  With the loop on, Space repeats and the Play button stops after one pass. The
  button's `Toggle` (`clausters-apps/src/editing/multitrack_runs.rs`) reads the
  loop of the last pass, and `set_pass` ignores the switch while stopped.
  **Test:** the loop turned on while stopped, then `Toggle`, is a pass that
  loops.

- ⬜ **Freeze is refused in a track's menu while no box is held**. The header's
  Freeze and Unfreeze are grey with nothing held, and with a box held they read
  that box's track rather than the one under the pointer. `freeze:<track>`
  borrows the state of the Process menu's `freeze`
  (`clausters-gui/src/host/actions.rs`), which needs a box (`actions`,
  `clausters-apps/src/multitrack/editor/picture.rs`). **Test:** with nothing
  held, a track's Freeze is enabled.

- ⬜ **Open Recent is refused with no file open**. In the multitrack and in the
  score editor. Each `allows_empty`
  (`clausters-apps/src/editing/multitrack_action.rs`, `score/editor.rs`) keeps
  its own list of what needs no file, without it, beside the shared
  `NEEDS_NO_FILE` (`chrome.rs`), which has it. The two lists go and the shared
  one is read. **Test:** every verb of the shared list passes each
  application's gate with no document.

- ⬜ **Every effect with a control takes the scroll from its panel**. Once a
  chain holds an effect the panel no longer scrolls and what is past the pane
  cannot be reached. Each control's row (`clausters-apps/src/effects.rs`) is a
  layout with no height and no `hug`, which leaves the whole column without a
  natural height. **Test:** with one effect, the panel's content is taller than
  its pane.

- ⬜ **The note just written is taken for the rest written before it**. A note
  entered after empty time, or as the first of a voice in a later bar, comes
  with rests that fill the gap, and `write`
  (`clausters-apps/src/score/editor.rs`) takes the first new item for the note.
  The accidental chosen is given to the rest and lost, the rest is left
  selected, and the octave and chord keys are refused. **Test:** enter after a
  gap with an accidental chosen: the note has it and is what is selected.

- ⬜ **A dialog taller than its window, and a panel shorter than its bar**. The
  score editor's Page Text dialog does not fit the size the editor opens at:
  its title and its buttons are cut and nothing scrolls (`modal_size`,
  `clausters-gui/src/host/layout.rs`). And a palette opened beside others can
  be left a sliver with its bar cut (`measure`,
  `clausters-gui/src/host/dock.rs`). Both lack what gives way when the height
  runs out. **Tests:** a dialog keeps its buttons inside its window, and no
  open panel is shorter than its bar.

- ⬜ **Reset of the view on the roll hides its notes**. `R` sets the vertical
  back to its whole range and the notes leave the window. `reset_timelines`
  (`clausters-gui/src/host/gestures/keys.rs`) fits the rows of the multitrack
  alone. **Test:** after `R` on a roll its notes are in view.

- ⬜ **A press on a toolbar's choice keeps the arrow keys**. After an accidental
  or a note value is pressed in the score editor's toolbar, the arrows change
  the choice and not the page. `press_takes_focus`
  (`clausters-gui/src/host/elements/choice.rs`) exempts the combobox alone,
  against the rule that a tool takes no focus. **Test:** press a segment, and
  an arrow reaches the page.

### They mislead

- ⬜ **A meter stays on the old bus after an edit changes its track's width**. A
  mono box moved to a track of another width leaves that track's meter still
  until its panel is shown again.
  `clausters-apps/src/editing/multitrack_runs.rs` stores the new meters and
  only a change of the curves' buses has the window composed again. **Test:**
  the outcome of such a move states `meters`.

- ⬜ **Closing a file leaves its cursor and what was held in the window**. After
  Close File and Open, the position cursor stands where it was and the play
  cursor at the start, and the box held is held still.
  `clausters-apps/src/multitrack/editor/document.rs` resets the editor's cursor
  and range without telling the window. **Test:** close and open, and the
  window's cursor is at the start with nothing held.

- ⬜ **A verb with nothing to act on says it was done**. Split, Join, Delete and
  Copy in the multitrack with no box held change nothing and name themselves on
  the status line, and the Edit menu offers them. `docs/app-behavior.md` asks
  for a reason. The conditions are `actions`
  (`clausters-apps/src/multitrack/editor/picture.rs`). **Test:** with nothing
  held and no range, each is refused with why.

- ⬜ **A folder is offered as the owner of an effects chain**. A folder has no
  strip, so its chain has nothing to work on;
  `clausters-apps/src/multitrack/editor/effects_panel.rs` lists every track.
  **Test:** the owners offered leave out a folder that does not sum.

- ⬜ **Undo leaves the entry cursor ahead, and a long rest shows it still**. In
  note entry an undo takes the note away and not the cursor's step, so the next
  note lands late: `recorded` stores the page alone and `apply_step` loads it
  without moving `place` (`clausters-apps/src/score/editor.rs`). Apart from
  that, inside the rest that fills a bar the cursor is drawn after the last
  note whatever its time (`shown_by`, `score/entry.rs`). **Tests:** write,
  undo, write, and the second note starts where the first did; two times inside
  the filling rest are drawn apart.

- ⬜ **A score's play ends at its last note, and never where it has none**. The
  rests after the last note are not played, and a score of rests rolls without
  end. `end_of` (`clausters-editing/src/notes_playback.rs`) looks at the notes
  alone. **Test:** a score's pass ends at its last barline, with notes and
  without.

- ⬜ **Smaller faults of the score editor**. A change of meter over empty bars
  leaves whole rests split across the new barlines, where a full bar is an
  `mRest`. A flat chosen right after a rest goes to the rest, which is
  selected, and is refused (`tool`, `clausters-apps/src/score/editor.rs`). The
  status line shows an edit's marks as JSON and an item by its number
  (`describe`). The Dynamic menu writes its marks with a capital.

- ⬜ **The roll's ruler is wider than its grid while a panel is shown**. The
  notes editor docks its panels around the roll alone, so the ruler keeps the
  whole width and its labels stand off the notes; the multitrack hands
  `dock_work` both (`clausters-apps/src/notes/editor.rs`). By the code the
  Display panel does the same. **Test:** with a panel shown, the ruler and the
  roll have one x and one width.

- ⬜ **A dialog put over a window sends its cursor to the start**. Opening a
  marker's card or the Preferences leaves the position cursor at the start and
  the play cursor where it was, and a split is then refused. `put_over`
  (`clausters-gui/src/host/define.rs`) has `sync_timeline_groups` seed the time
  axis again from the def, keeping the zoom and the selection and not the
  cursor. **Test:** place the cursor, put a dialog over, and it stands.

- ⬜ **A group dropped by its header is drawn under its own tracks**. The
  document has the right order and the window does not until the next
  statement. `place_carried`
  (`clausters-gui/src/host/elements/multitrack/props.rs`) moves the carried row
  again after the owner's answer, to a place counted without the group's
  children. **Test:** release a carried group, state the owner's order, and
  that is the order drawn.

- ⬜ **The first context menu over a box not held is grey**. Its Region entries
  read as refused, and are right the second time. `context`
  (`clausters-gui/src/host/gestures/popups.rs`) reads what the verbs answer in
  the same step that tells the owner what is held. **Test:** with an owner
  attached, a context press on a box not held offers its verbs.

- ⬜ **A panel hidden and shown again comes back at another width**. The
  multitrack's inspector dragged to a width returns at half its window, against
  `docs/app-behavior.md`. `show_leaf` (`clausters-gui/src/host/dock/within.rs`)
  discards the place kept for a panel beside the work. A regression of
  `74d04c006`. **Test:** resize, hide, show, and the share is the same.

- ⬜ **Toolbar buttons are left blank in a narrow page**. At a width of 969 the
  score editor's toolbar draws buttons with no face: the padding is taken
  twice, in `caption_floor` and in `button_face`. **Test:** a button given its
  floor draws its face.

- ⬜ **The status line names a nested menu's entry by its verb**. An entry
  inside a submenu says `Toggle panel:mixer`, or an action's JSON, in place of
  its label: `of_event` (`clausters-gui/src/host/status.rs`) searches the top
  of the menu alone. **Test:** the entry of a nested menu says its label.

- ⬜ **The pointer's help reads what is under an open menu**. With a menu open
  the help names the button behind it, and over a header's controls it says
  nothing (`clausters-gui/src/host/frame/draw.rs`; `reading`,
  `clausters-gui/src/host/elements/multitrack/mod.rs`). **Tests:** a menu over
  a button reads nothing of the button, and each control of a header has its
  reading.

## Tests and reviews pending

- ⬜ **What the exploration of 2026-12-22 did not settle or reach**. Random
  walks over the multitrack that compare the window with its document, opened
  again from a copy, end in small differences in boxes and their crossfades
  that nobody has explained (seeds 405, 408, 412, 413 and 414 of
  `target/explore/walk.py`, which git does not hold). Not reached: the audio
  editor, the server, the clients' own surface, the pages in a browser, what is
  heard, the wheel, which `/gui_pointer` does not send, and what a partial
  redraw leaves behind, which a capture cannot show since it draws the window
  whole.

## Milestones left hanging

Numbered milestones whose track is otherwise closed. Each is owned and written in
its plan; the plan is where its acceptance is read.

### Waiting on a decision

Found with the faults above, and written here whole as they are:

- ⬜ **One note written on a page makes its sequence notation**. With a roll and
  a page over one sequence, a note entered on the page gives that note a
  `value`, and `written_as_notation` (`clausters-document/src/events.rs`) then
  answers yes for all of it. The roll changes mode, and a click on it writes
  the lengths and levels of every note again, in one undo step. It breaks the
  rule of `docs/app-behavior.md` that nothing changes a sequence's format but a
  conversion into a copy. **The decision:** what an edit on a page writes into
  a sequence that is not notation.

- ⬜ **A tuplet cannot be filled from the window**. The first note becomes a
  triplet with two rests, and every way of writing over those rests is refused:
  entry has no notion of a tuplet, so it writes the plain value over a slot
  that is shorter (`written`, `clausters-apps/src/score/editor.rs`). **The
  decision:** whether entry takes the slot's own value inside a tuplet or is
  told of one.

- ⬜ **The score editor has no copy and paste, and its manual lists the
  clipboard**. Its Edit menu has none, the keys do nothing without saying so,
  and `clausters-editor/docs/score.md` names the clipboard. **The
  decision:** what a paste of notes does to the measure it lands in; until then
  the manual and the readings of the verbs say what there is. Nor is there a
  verb that adds a staff, which the manual does not promise.

- ⬜ **What a click on a box does to the position cursor is written two ways**.
  The manual and `docs/gui-protocol.md` say a click places the cursor whatever
  is under the pointer; in the multitrack a click on a box selects it and
  leaves the cursor, on purpose by the code and its tests. **The decision:**
  which of the two holds. The manual has two more sentences to settle with it:
  that `Ctrl` and a click adds a point anywhere in a curve's row, where only
  the line takes it, and that Delete Time carries the curves along only with
  Ripple All Tracks, where a range always holds them. It also names two
  different keys for a range selected on the ruler.

- ⬜ **A header in a group loses controls without saying so**. One level of
  nesting drops the automation button and two the width dial as well:
  `header_parts` (`clausters-gui/src/host/graphics/track.rs`) leaves out what
  does not fit. **The decision:** what gives way as the nesting takes the
  header's width.

The rest are owned by their plans:

- ⬜ **`S24` — a buffer's summary is read like its samples** *(`crates/clausters-server/PLAN.md`, S track)*. A stateless `/buffer_summary` read beside
  `/buffer_getRange`, for a host that cannot map the engine's memory (a page,
  a remote server) to draw a server buffer standing still without reading
  every sample back. **The decision:** whether it is worth a command, and
  whether `plot` is one of its users, and which example shows it.

- ⬜ **The audio editor's Edit menu names one entry per kind of edit**
  *(`crates/clausters-apps/PLAN.md`, Future directions)*. Apply gain envelope
  does not scale to a second process, and several effects per file need
  identity; a design first.

- ⬜ **The `N` track's other open one — a foreign score's layout**, `N7`
  *(`crates/clausters-gui/PLAN.md`, "N track — notation: the score model, and what
  is written on it")*. A **decision** before it is work: what opening
  somebody else's score should preserve, since the reader stores an
  engraver's beams and page breaks as though a writer had chosen them; no
  longer invisible, since the score editor opens a foreign file, lays it
  out in runs at its page breaks and changes its rhythms.

- ⬜ **The applications after the multitrack, `X2`-`X6`, the score editor
  continued, `X11`, and the multitrack continued, `X9`**
  *(`crates/clausters-apps/PLAN.md`, "The milestones")*. Each is written with
  what exists under it and what is open, and each opens on a decision:
  **`X2`** a buffer editor that draws a table by
  hand, where the wavetable conversion and what the hand edits are open, and
  which takes the generation `/gui_ack` carries and nothing reads; **`X3`**
  the notes editor, done but for its recording (`X3.10`), which waits for
  `T10` and is skipped for now; **`X11`** the score
  editor's options whose behavior is not defined yet, each defined before it
  is fixed (none known now); **`X6`** which composed views (scope, plot, waveform,
  spectrogram) get an application, and with it whether the heavy families
  become features a build can drop; and **`X9`**, the multitrack editor
  continued, whose first part is the clone (`X9.1`: a new sequence made from a
  clip or a stretch of one), postponed by the user until the multitrack's
  development resumes and waiting on `O21`(a).

- ⬜ **`T3` — classification is once, at drain** *(`crates/clausters-server/PLAN.md`, T track)*. A
  bundle scheduled before `/transport_group` binds stays on the device queue even
  if its target becomes governed. It is documented behaviour today.
  **The decision:** whether to accept it as the contract or pay for re-classifying,
  which means rewriting a queue on the audio thread — an RT-safety cost against a
  case nothing currently hits.

- ⬜ **`C18` — cross-platform precise MIDI timing via in-band MIDI 2.0**
  *(`docs/history/plans/python.md`, "Future milestones")*. **The decision is already taken, with the user,
  and it is to defer:** live OS MIDI output stays best-effort, and the
  UMP-over-our-own-transport direction has no date. It is listed so that
  "unscheduled" reads as a decision rather than an oversight.



- ⬜ **An OSC score is a source, as a sound file is, and a session holds
  none inside** *(`crates/clausters-document/PLAN.md`, Found by use)*, **with
  `T10`, the server records MIDI** *(`crates/clausters-server/PLAN.md`, T
  track)*, whose file the session points at by `O38`'s rule. **The design:**
  what of a note for the server an OSC score keeps; and for `T10` its
  commands and the tempo of the file's ticks. The notes editor's recording
  (`X3.10`) waits on `T10` and is skipped for now.

### The near work

- ⬜ **`multitrack-editor.html` fails once in a while under Firefox**
  *(`clients/web/PLAN.md`, Found by use)*. Either of its two failures may be
  one a reader of the page meets.

- ⬜ **`X81` - the applications' engine booted again with another
  configuration** *(`crates/clausters-apps/PLAN.md`, "The applications'
  engine is booted again with another configuration")*. Two questions
  settle first, written in the milestone.

- ⬜ **The multitrack's open entries, each with the pass that touches it**
  *(`crates/clausters-apps/PLAN.md` and `crates/clausters-document/PLAN.md`,
  Future directions and Found by use)*. The multitrack's milestones are
  done (its two tracks closed, "The multitrack whole: what the field's
  editors agree on" and "The multitrack editor, whole"). What is left is
  taken next: **the timeline's drawing**, what `X66` left for later, the
  apps plan's Future directions "The chain of sections played live",
  "The loudness of a master past stereo, and its integrated reading", "A
  group's sum and its minimap, views of one track" and "A track's send to
  its parent, turned off"; and what the
  field's editors have and this one does not, each to be designed:
  "Recording into the multitrack", "The tempo and meter maps edited by
  hand", "A metronome and a count-in", "A track's instrument chosen by
  hand" and "An effect fed by another track: the sidechain".

  Not in the sequence, each waiting on something named: the apps plan's
  Found by use "An undo pressed in a plugin's own editor is the
  plugin's", on its question; and the server plan's Future direction "A UGen
  over the stretch tiers", on a use.

- ⬜ **A lane takes its notes whole** *(`crates/clausters-apps/PLAN.md`, Found
  by use)*. Not scheduled: it waits on a sequence of thousands of notes edited
  by hand while something else needs the time.

- ⬜ **The transport's commands, applied where the transport is** *(`crates/clausters-server/PLAN.md`, Future directions)*. To evaluate, not scheduled: the one
  `match` has a value of its own.

- ⬜ **An edit waited for in one turn of the threads**
  *(`clients/web/PLAN.md`, Future directions)*. To evaluate, not scheduled: it
  is felt by a script that waits for each of its edits, never by a hand.

- ⬜ **From a performance to a page, the `Q` track**
  *(`crates/clausters-notate/PLAN.md`)*. A module of its own: beats,
  quantization, meter, voices and spelling as separate operations, today's
  reading as the assembler and its heuristics as the baselines. `Q0` (the
  module's documentation, with its bibliography) and `Q1` first; the roll's
  conversion (`X35.7`) uses the baselines until a method beats them.

- ⬜ **The D track's spectral half — the hand that edits data**
  *(`crates/clausters-gui/PLAN.md`, "D track")*. `D1`–`D4` and `D8` shipped (the grabbable
  sample, the draw mode, the two-axis marquee, copy/cut/paste, the editor opening
  an element as a signal view). What is left is spectral: the selection the
  `select_box` step already declines to answer, the lasso, and spectral drawing
  and resynthesis — the last of which is **experimental** in the `G20f` sense,
  promoted or dropped on what it sounds like. It needs the A track's descriptors,
  which shipped with that track (`crates/clausters-gui/PLAN.md`, A track) and are what
  the spectral half is read against.

- ⬜ **The P track's phase B — the patcher becomes an editing surface**
  *(`crates/clausters-gui/PLAN.md`, "P track")*. Phase A is complete at both levels: a
  `GraphDef` and a `SynthDef`/`FaustDef` each have an autonomous read-only view,
  decoded headlessly, laid out by the host. Phase B is two milestones that are
  **deliberately not designed yet** — the editing and authoring surface, and where
  a patch lives when the window closes — and the plan records what the E track
  changed under them (there is no `patch` type any more; the gestures ride the
  shared machine; the eye pass is part of closing it) plus the third persistence
  option the host grew while the track was paused.

- ⬜ **The free arrangement plane (the blueprint view)** *(`crates/clausters-gui/PLAN.md`,
  Future directions)*. A **second kind of multitrack**, explicitly not a milestone
  of the one that shipped: it shares characteristics with the lane stack and its
  model differs structurally, so it is still to be defined and planned.

- ⬜ **More than one owner of the same document**
  *(`crates/clausters-document/PLAN.md`, Future directions)*. A track of its own
  if it is ever opened, and recorded so that the single-owner assumption reads as
  a deliberate floor rather than an oversight — it is what keeps operational
  transformation and CRDTs out of a design that does not have the problem they
  solve. **Related:** "Staleness per node rather than per document" in the same
  list is its seam, and gives nothing until this exists.

### The larger questions, and the plans' own Future directions

Named, not enumerated: each is written where it belongs and is read there.

- **The remaining "Future directions"** of each plan — the server's (release builds tuned for size, never at the cost of speed; a UGen's builder never takes the name of a client function; a long take
  played out of the pool -- a seek, and a join over files; a play that
  runs backwards; per-output
  and intra-SynthDef latency; the def selector over persistent plugin
  bindings; a silent track that costs nothing; MIDI 2.0 from outside the server; a GraphDef that carries
  its buffers; plugin formats after the Linux reference host, whose other
  platforms are under Ports;
  a generic editor that carries the node's own verbs; a buffer position
  wider than a signal, which `Phasor` into `BufRd` and `BufWr` still needs),
  the GUI's (subpixel antialiasing of text where the desktop asks for it;
  a steady goniometer; a Tauri wrapper, only a possibility; the page's clipboard
  reaching the browser's; a selected staff edited by its line count; a paste
  that could make tracks), the web client's (type-safe GuiDef/def schemas, a
  remote-server standalone page, native plugins and the in-page engine), the
  Python client's three open questions, the document crate's (an interpreter
  inside a standalone host; what replaces the refused join over overlapping
  boxes; the host keeping the pile; a document file that
  names the defs it plays and can carry them; and, among its open
  decisions, what a version means across a load), and the applications'
  (a process edited in
  a panel of its own, the gain envelope first, which
  needs planning to be general; what a bare window leaves to its handle; a
  roll's tempo and barlines as
  parameters; the score
  editor's editing rules as modules; what a score editor's hand expects and
  this one has not; dynamics as a model of the instrument and of hearing; a
  glissando that arrives without a new attack; a window's settings saved with
  its file; a script's own section of preferences; the grid chosen from the
  toolbar; a plot of notes or of a symbolic score as a view, not an
  editor). Every one of them carries its
  own checkbox in its own plan.

## Ports

Each waits for a port to another platform to start, and is one of the things
that port does: none of it can be done or checked on Linux, the one platform
the project runs on.

- ⬜ **The trash has not run on Windows or on macOS**
  *(`crates/clausters-gui/PLAN.md`, Found by use)*. The first thing a port to
  either runs, before the platform is supported (`AGENTS.md`, "Deleting what a
  reader has").
- ⬜ **Native plugin hosting on macOS and Windows**
  *(`crates/clausters-server/PLAN.md`, Future directions, "Third-party plugin
  formats and native platforms after the Linux reference host")*. Hosting a
  plugin and packaging its editor on each, Audio Units on macOS among them,
  through the same format interface and client surface as on Linux.
- ⬜ **The parallel workers' timing is measured on Linux and x86 alone**
  *(`crates/clausters-server/PLAN.md`, Found by use)*. The memory orders on
  ARM, the spin and the wake, and the workers' priority, checked on each
  platform before its default count of workers is more than none.

---

## Revising this file

Reordering and re-sorting is expected and is the point: an entry moves between
sections when a decision is taken, when a review turns a design into a fix, or
when a track is opened. What must not happen is content migrating here — a
milestone that grows a decision grows it **in its plan**, and this file keeps
naming it. **A rewrite erases what has been done**: closed work leaves no line
here, because the plan's checkbox and the git history already say it shipped, and
the only thing this file is for is what is still ahead.
