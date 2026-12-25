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
written here first, but for what was found on 2026-12-22 by driving the
applications from a script, which the user had written here whole and in no
plan: the first entries of "Waiting on a decision". One of them leaves with the
commit that settles it. Their paths are under `crates/`.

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
`crates/clausters-apps/PLAN.md` (`X2`, `X6`, `X11`), each opened on a question rather
than on a design; the notes editor is done, and so is the score
editor; the options of it with no defined behavior yet continue in `X11`.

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
  otherwise closed, split by whether a decision comes first; and, as one list
  in the order it is taken, the widgets the applications lack.
- **Ports** — what waits for the work to reach another platform: it cannot be
  checked, or built, on the one the project runs on, and it is taken with the
  rest of that port rather than alone.

## Fixes

What using the applications on 2026-12-23 turned up, each entry
with its steps, its cause and the test it lacks in the plan named, under
"Found by use". The gravest first: what loses the way back or gives a wrong
result, what blocks a task, what misleads, what is only seen.

- ⬜ **A render leaves the notes out** *(`crates/clausters-apps/PLAN.md`)*: a
  mixdown, a stem or a freeze of a track of notes is silent.
- ⬜ **The page writes no beams** *(`crates/clausters-gui/PLAN.md`)*.
- ⬜ **A scrolled view whose edge falls inside a pixel keeps a row of the
  picture before** *(`crates/clausters-gui/PLAN.md`)*.
- ⬜ **Nothing says which channel a row of a take is**
  *(`crates/clausters-gui/PLAN.md`)*.
- ⬜ **Split and Paste land on the grid and not at the cursor**
  *(`crates/clausters-gui/PLAN.md`)*: a question first.
- ⬜ **The last tracks stay under an open band**
  *(`crates/clausters-gui/PLAN.md`)*: a question first.

## Tests and reviews pending

- ⬜ **What the explorations of the applications have not reached**: the multitrack's
  links, routing and stems, its take lanes but for a take promoted, and a time range
  over several tracks; a recording in a page, and one along a plugin that is late;
  notes recorded from a keyboard of MPE or MIDI 2.0, and with the pressure of a key
  or a bend but for one try; an effect that is a plugin, with its programs, its
  editor and its meter; a curve over a switch or a list of an effect; a region of
  the spectrum heard alone with a process in hand or over a long stretch, and one
  copied between two windows; files of another rate or format, and files dropped
  from the desktop; the history past its 256 entries; the roll's curves, channels
  and notation mode; a score opened from its own file; long work cancelled by a
  hand; the server, the clients' own surface, the pages in a browser, what is heard,
  the wheel, which `/gui_pointer` does not send, and what a partial redraw leaves
  behind, which a capture cannot show since it draws the window whole.

## Milestones left hanging

Numbered milestones whose track is otherwise closed. Each is owned and written in
its plan; the plan is where its acceptance is read.

### Waiting on a decision

Each is owned by its plan:

- ⬜ **`S24` — a buffer's summary is read like its samples** *(`crates/clausters-server/PLAN.md`, S track)*. A stateless `/buffer_summary` read beside
  `/buffer_getRange`, for a host that cannot map the engine's memory (a page,
  a remote server) to draw a server buffer standing still without reading
  every sample back. **The decision:** whether it is worth a command, and
  whether `plot` is one of its users, and which example shows it.

- ⬜ **The `N` track's other open one — a foreign score's layout**, `N7`
  *(`crates/clausters-gui/PLAN.md`, "N track — notation: the score model, and what
  is written on it")*. A **decision** before it is work: what opening
  somebody else's score should preserve of its breaks, since the reader
  stores an engraver's as though a writer had chosen them; no longer
  invisible, since the score editor opens a foreign file and lays it out in
  runs at its page breaks. Its beams are decided: read as they are written.

- ⬜ **The applications after the multitrack, `X2` and `X6`, the score editor
  continued, `X11`, and the multitrack continued, `X9`**
  *(`crates/clausters-apps/PLAN.md`, "The milestones")*. Each is written with
  what exists under it and what is open, and each opens on a decision:
  **`X2`** a buffer editor that draws a table by
  hand, where the wavetable conversion and what the hand edits are open, and
  which takes the generation `/gui_ack` carries and nothing reads; **`X11`**
  the score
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
  none inside** *(`crates/clausters-document/PLAN.md`, Found by use)*. **The
  design:** what of a note for the server an OSC score keeps.

### The widgets the applications lack

Every control and every view that a hand looks for and does not find, whether
it is a new element, a panel or a choice only a script can make today. Each is
an entry with what it has to settle, under "Future directions" of
`crates/clausters-apps/PLAN.md` unless another place is named; "GUI" is
`crates/clausters-gui/PLAN.md`. The groups are in the order they are taken, by
what each gives the next, and so are the entries of a group.

**Each widget is tried in use before its entry is closed**, by an exploration
with the `app-exploration` skill, which the user asked for on every one of
them. Its chapter of the manual is written first, since the explorers read
nothing else; the task is a musician's, one that cannot be done without the
widget and that also uses what was there before it; and where no scene of the
skill opens the situation, one is added. When the last entry of a group lands,
the group is explored whole, since its widgets are used together. What is
confirmed is fixed before the entry closes, or written in "Found by use" of
the plan that owns it. What the skill cannot see (the wheel, sound, what a
partial redraw leaves) is said in the report, not taken as checked.

6. **Waiting on the server.**
   - ⬜ "Scrub and shuttle", on "A play that runs backwards"
     (`crates/clausters-server/PLAN.md`, Future directions).

**What exploring groups 1 and 2 turned up comes before the next group.** The
entries are in "Found by use" of the plan named, each with its steps, its cause
and the test it lacks, and they are taken by what they do to a user:

1. **What sounds wrong** (`crates/clausters-apps/PLAN.md`, but for the last).
   - ⬜ "A muted box and its crossfade: the question" and "What a snapshot keeps
     of a send: the question".
   - ⬜ "A mono track fills every channel of a surround master, and its pan does
     nothing", "What an effect still had to sound is heard in the next play" and
     "The loudness range goes on after a stop", each on its question.
   - ⬜ "A loop of buses carries nothing, and once broken it leaves a route
     silent" (`crates/clausters-server/PLAN.md`), on its question.
2. **What misleads**, each on its question, which the user settles.
   - ⬜ Of the multitrack: "A box cut under another comes over it, and `layer`
     says what neither the picture nor the sound does", "A return deleted leaves
     its bus and the sends to it: the question", "What the grid's Master cell
     takes away is said nowhere", "An instrument is inserted as an effect, and
     what says it is not heard has the wrong words" and "`Alt+R` closes the
     routing grid when it is behind the mixer".
   - ⬜ Of the roll and the page: "The roll and the page disagree on how loud a
     note with only an amplitude is", "A page over a sequence writes its triplets
     as chords of eighths", "A note alone on its beat may be written as part of a
     tuplet by its end", "A page converted from a roll sounds lengths it does not
     show: the question" and "A cut inside a note ends it, and two texts say a
     cut is not heard".
   - ⬜ Of curves: "No curve over an instrument's control" and "A curve over an
     exponential control is drawn on a straight scale".

**What exploring groups 3 and 4 turned up**, in "Found by use" of the plan named,
by what it does to a user; no question stands before the first three lists but
where one is said.

1. **What loses work or writes a wrong result** (`crates/clausters-apps/PLAN.md`,
   but for the last two).
   - ⬜ "A roll keeps the history of the tune it let go of, and an undo writes it
     into the next file"; its second half, a page beside the roll, on a question.
   - ⬜ "A sound file that changed is drawn, and measured, as it was".
   - ⬜ "A track's comment is lost as soon as its field is left".
   - ⬜ "A preset's name stays for another effect, and one press writes over the
     preset".
   - ⬜ "A box's roll outlives its box, and an edit in it drops the redo that
     brings the box back" and "An effect removed leaves its curve, which the next
     one may take", each on its question.
   - ⬜ "After a track is deleted the next one is drawn held, and Delete takes it",
     on its question, and "A sweep over a minimap holds boxes it did not cross"
     (`crates/clausters-gui/PLAN.md`).
2. **What blocks a task.**
   - ⬜ "The effects' browser turns a name typed into "null" and stays empty"
     (`crates/clausters-apps/PLAN.md`).
   - ⬜ "Panels hidden and shown beside others lose or take room"
     (`crates/clausters-gui/PLAN.md`).
3. **What misleads.**
   - ⬜ `crates/clausters-apps/PLAN.md`: "The history's "saved" never leaves
     Start", "A new roll's own file is said to hold more than the roll writes",
     "With the effects' panel open, the menu of a box or a track does not open, and
     a track let go stays held", "What an effect takes away stays on its meter
     after a stop", "An undone move in a chain leaves the other effect chosen", "An
     undo or a redo of a process drops the selection", "A track frozen says nothing
     in the effects' panel until it is drawn again", ""Used" in Sources is not
     counted again after an undo", "A page over a sequence offers a Save that is
     always refused", "The history's entries do not say what was done" and "The
     panel of a process: a button lit that refuses, and values cut".
   - ⬜ `crates/clausters-gui/PLAN.md`: "Tracks folded or hidden leave the stack
     scrolled past its end", "The sum added from the peaks leaves the pan out", "A
     sound dialog describes, and plays, another file than the one chosen last", "A
     field drawn again loses its caret, and a name comes out in another order", "A
     list drawn again does not bring its current row into view", "A press on a
     list's header marks an order nobody makes", "The status line keeps an older
     text over what was just done", "The track chosen in the list comes to rest
     under an open band", "A field of several lines cuts a long one" and "Small
     things the panels and lists show wrong".
4. **On a question the user settles.**
   - ⬜ `crates/clausters-apps/PLAN.md`: "A sidechain leaves its bus and its send
     behind" (with the one on a return's bus), "What of a process in hand is in the
     history: the question", "A file imported twice is two sources: the question",
     "A group's comment cannot be written by holding its header: the question",
     "Freeze over several tracks held freezes one: the question" and "Import says
     nothing of how a file is brought in while the multitrack has no file".
   - ⬜ `crates/clausters-gui/PLAN.md`: "Whether the level a file is heard at is
     one for every dialog: the question", and "Whether a panel's list keeps the
     letters: the question", which now asks it of `Home` and `End` too.
   - ⬜ Two that are missing and not wrong, in "Future directions" of
     `crates/clausters-apps/PLAN.md`: "A box of notes made from nothing" and "A
     gain that raises, among the audio editor's processes".

**What exploring group 5 turned up**, the tempo, the metronome and the recording,
in "Found by use" of `crates/clausters-apps/PLAN.md` but where another plan is
named, by what it does to a user.

1. **What loses work or writes a wrong result.**
   - ⬜ "A take under way is lost by a close, and an undo takes the edit before it",
     with "A recording dropped with its file leaves its red span, in another
     multitrack too", the other half of the same letting go.
   - ⬜ "A recording with a pre-roll, or begun from a pause, lands too long and late".
   - ⬜ "The tempo and the meters of a sequence are lost by its files and its
     conversions", with what was found of a file with no tempo in "A new roll's own
     file is said to hold more than the roll writes".
   - ⬜ "A note written where a tempo mark stands takes the mark away".
   - ⬜ "A tempo change moved by its place lands on another bar", "A meter lands a bar
     early with the cursor on a bar, or the panel is left on another change" and
     "After a tempo change the roll's cursor is in two places".
   - ⬜ "A tempo moved onto the first one erases it", whose other half is a question.
   - ⬜ "Boxes a tempo moves are not settled: no crossfade, and their curves stay".
   - ⬜ "A sound file that changed is drawn, and measured, as it was", in the list
     above, which is played as it was too where it had been played: its reader is one
     more to tell, on a question.
   - ⬜ "A mono track records two channels: the question".
   - ⬜ "Record Inputs takes what it cannot do".
2. **What blocks a task.**
   - ⬜ "The `L` of a track's header answers nothing".
   - ⬜ "The tempo's panel beside another loses its list and is drawn over it", and "A
     tempo widens the clock and pushes the window's side out of it"
     (`crates/clausters-gui/PLAN.md`).
3. **What misleads.**
   - ⬜ "A recording whose track is no longer armed is not ended by Record", with a
     question, "A recording begun with a punch stops the transport at its end", "A
     track lets go of its arming and takes it again by itself", "The meter of an input
     stays where it was when the track is disarmed", "Nothing says which timebase a
     track has, or that it is armed or record safe" and "A key pressed as a take lands
     may be refused".
   - ⬜ "Tempos typed one after another are one step of the history", "The numbers of
     the tempo's panel are not the ones typed or held", "A box recorded and moved is
     written as a trim", "The score's meters: six in the menu, and a selection that
     outlives one", "An import that is refused leaves its file in the sources" and "The
     browser of defs lists the metronome's click".
   - ⬜ `crates/clausters-gui/PLAN.md`: "A meter stated makes the ruler number bars
     alone" and "A submenu opened from a menu a key had scrolled sends the menu back".
4. **On a question the user settles.**
   - ⬜ "What a recording and a tempo do in the cases nobody wrote: the questions", with
     what the manual is to say, and "An `I` saved in a file is lit and sounds nothing:
     the question".
   - ⬜ "A number just pressed leaves its keys to the document: the question"
     (`crates/clausters-gui/PLAN.md`).
   - ⬜ One that is missing and not wrong, in "Future directions": "The punch and what
     is recorded, in sight".

**What exploring group 6 and the notes recorded turned up**, an edit on some of a
take's channels, a region of its spectrum edited, heard alone and copied, and notes
recorded on a track and into a roll, in "Found by use" of
`crates/clausters-apps/PLAN.md` but where another plan is named, by what it does to a
user.

1. **What loses work or writes a wrong result.**
   - ⬜ "A paste past the end of the take, on a channel after the first, writes
     silence".
   - ⬜ "An erase of a region leaves a hole where the background should stay"
     (`crates/clausters-server/PLAN.md`) and "A fill of exactly what is missing does
     nothing, and says it did".
   - ⬜ "The whole take is heard as the next region is drawn, with Hear Region Alone on";
     and on its question, "A region processed in a file of its own and mixed back lands a
     window late".
   - ⬜ "A controller read from MIDI goes to its next value a point early"
     (`crates/clausters-document/PLAN.md`), of every MIDI file and every recording.
   - ⬜ "A gain curve stays drawn over another file, or is not drawn over its own"
     (`crates/clausters-gui/PLAN.md`) and "A gain curve not applied does not follow a
     cut or a paste".
   - ⬜ Of what a wheel, a key or a pedal does as it is recorded into a roll: "A wheel
     moved in an earlier pass of the loop is lost", "A wheel recorded over a curve drawn
     by hand makes a second lane of the same name" and "The pressure of one key is
     recorded at another time"; and on a question, "A pedal held as the recording ends is
     never let go".
   - ⬜ Each on its question: "The sustain pedal holds no note of the server's
     instruments" and "A chord read from a performance has the dynamic of its first note"
     (`crates/clausters-document/PLAN.md`).
2. **What blocks a task, or spends the machine at rest** (`crates/clausters-gui/PLAN.md`).
   - ⬜ "Copy and Cut are refused with the pointer over the time ruler" and "Copy and Cut
     are refused with the pointer over a spectrogram under its waveform".
   - ⬜ "A waveform shown after the spectrogram, and zoomed, asks for columns without
     end", which makes "A file's spectrogram shows another file's sound at its beginning".
3. **What misleads.**
   - ⬜ `crates/clausters-gui/PLAN.md`: "A zoom in frequency is given to the waveform when
     both are shown", "The selection is drawn over the channels left out", "The status bar
     cuts what it says of a region of the spectrum, and the reason of a refusal over it",
     "The status bar says the reach of the picture's window and not of the edit's",
     "The clock is wrong over a file of another rate than the engine's", "The undo of a
     paste throws the view to the end of the take" and "The status bar's menu lists Server
     twice".
   - ⬜ "A roll closed while it is armed leaves the MIDI input open", "Arm is not in the
     roll's Transport menu, and nothing shows a roll armed", "A press on the take that
     plays promotes it again", "The audio editor's history names some edits by their
     verb", "Edit > Edit Channel does not say which channels are chosen", "The panel's Hear
     Region Alone is not dimmed with no region to hear" and "Small things the recording and
     the sources say wrong".
4. **On a question the user settles.**
   - ⬜ "What an edit of some channels, a region and notes recorded do in the cases nobody
     wrote: the questions", with what the manual is to say.
   - ⬜ "After a time is entered, the keys of the spectrogram's tools go to its field: the
     question" (`crates/clausters-gui/PLAN.md`), with the one of a number just pressed.

### The near work

- ⬜ **A file is edited in one format and written back by rules: the sequence is
  the pivot** *(`crates/clausters-apps/PLAN.md`, Future directions)*. The
  roll's files, decided with the user; the two fixes of the conversion to
  notation come before it.

- ⬜ **`multitrack-editor.html` fails once in a while under Firefox**
  *(`clients/web/PLAN.md`, Found by use)*. Either of its two failures may be
  one a reader of the page meets.

- ⬜ **`X81` - the applications' engine booted again with another
  configuration** *(`crates/clausters-apps/PLAN.md`, "The applications'
  engine is booted again with another configuration")*. Two questions
  settle first, written in the milestone.

- ⬜ **The multitrack's open entries that are no widget**. "The chain of
  sections played live" *(`crates/clausters-apps/PLAN.md`, Future
  directions)* is the one to take. Two wait on something named: "An undo
  pressed in a plugin's own editor is the plugin's"
  *(`crates/clausters-apps/PLAN.md`, Found by use)*, on its question; and "A
  UGen over the stretch tiers" *(`crates/clausters-server/PLAN.md`, Future
  directions)*, on a use.

- ⬜ **A lane takes its notes whole** *(`crates/clausters-apps/PLAN.md`, Found
  by use)*. Not scheduled: it waits on a sequence of thousands of notes edited
  by hand while something else needs the time.

- ⬜ **The transport's commands, applied where the transport is** *(`crates/clausters-server/PLAN.md`, Future directions)*. To evaluate, not scheduled: the one
  `match` has a value of its own.

- ⬜ **A VST3 plugin's gain reduction, read in decibels**
  *(`crates/clausters-server/PLAN.md`, Future directions)*. Not scheduled: the
  meter it feeds is there, and shows a CLAP plugin's.

- ⬜ **An edit waited for in one turn of the threads**
  *(`clients/web/PLAN.md`, Future directions)*. To evaluate, not scheduled: it
  is felt by a script that waits for each of its edits, never by a hand.

- ⬜ **From a performance to a page, the `Q` track**
  *(`crates/clausters-notate/PLAN.md`)*. A module of its own: beats,
  quantization, meter, voices and spelling as separate operations, today's
  reading as the assembler and its heuristics as the baselines. `Q0` (the
  module's documentation, with its bibliography) and `Q1` first; the roll's
  conversion (`X35.7`) uses the baselines until a method beats them.

- ⬜ **The P track's phase B — the patcher becomes an editing surface**
  *(`docs/history/plans/gui.md`, "P track")*. Phase A is complete at both levels: a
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

- **The remaining "Future directions"** of each plan. Every one of them
  carries its own checkbox in its own plan:
  - **the server's**: release builds tuned for size, never at the cost of
    speed; a UGen's builder never takes the name of a client function;
    per-output and intra-SynthDef latency; the def selector over persistent
    plugin bindings; a silent track that costs nothing; MIDI 2.0 from outside
    the server; a GraphDef that carries its buffers; plugin formats after the
    Linux reference host, whose other platforms are under Ports; a generic
    editor that carries the node's own verbs; a buffer position wider than a
    signal, which `Phasor` into `BufRd` and `BufWr` still needs; a group
    processed in blocks larger than the engine's, ahead of the playhead;
  - **the GUI's**: one style of what is selected across the looks; the
    platforms' own file dialogs as a second presenter; subpixel antialiasing
    of text where the desktop asks for it; a Tauri wrapper, only a
    possibility; a selected staff edited by its line count; a paste that could
    make tracks; a box of the patcher named by what it is, which waits on the
    patcher's editing surface;
  - **the web client's**: type-safe GuiDef/def schemas; a remote-server
    standalone page; native plugins and the in-page engine; a native host's
    client leg to a server reached by a WebSocket;
  - **the Python client's** open questions, in its "Found by use";
  - **the document crate's**: an interpreter inside a standalone host; what
    replaces the refused join over overlapping boxes; the host keeping the
    pile; a model of instruments; a document file that names the defs it plays
    and can carry them; and, among its open decisions, what a version means
    across a load;
  - **the applications'**: crash recovery and persistent undo; the files a
    document uses, gathered into a folder; what a bare window leaves to its
    handle; the score editor's editing rules as modules; what a score editor's
    hand expects and this one has not; dynamics as a model of the instrument
    and of hearing; a glissando that arrives without a new attack; a window's
    settings saved with its file; a script's own section of preferences; a
    plot of notes or of a symbolic score as a view, not an editor.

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
