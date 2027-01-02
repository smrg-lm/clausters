# What each core ABI version changed

`CORE_ABI_VERSION` is refused on mismatch rather than negotiated, so what a number means is written down here rather than beside the constant.

v2 added
the `clausters_ws_*` WebSocket client transport; v3 the `clausters_core_peaks_*`
peak-pyramid cache builder; v4 the `clausters_core_window` smoothing windows
(shared with the server's FFT chain for bit-identical analysis); v5 the seam
audit pass -- the `clausters_sched_*` beat queue, the `clausters_clocksync_*`
sample-clock model, the `clausters_rng_*` value stream, NTP timetag packing,
`quant_delay` and `degree_to_midinote` -- so no value/time logic remains
per-language; v6 `clausters_rng_next_u64` (child-stream seed derivation for
the per-routine random context); v7 the `clausters_core_correlation` /
`clausters_core_lissajous` stereo-field measurements (shared with the GUI
phasescope so a headless client reads the identical numbers); v8 the
`clausters_core_peaks_multi_*` multichannel peak-pyramid cache (one cache
resource per buffer, all channels -- the editor-grade waveform's format);
v9 the ruler/axis scalars -- `clausters_core_hz_to_mel`/`_mel_to_hz`/
`_hz_to_bark`/`_bark_to_hz` (perceptual frequency scales, shared with the
GUI spectrogram axis) and `clausters_core_bar`/`_beat_in_bar` (the bar:beat
read of a quant grid, the display complement of `quant_delay`); v10 the
`clausters_registry_*` finite-resource id registry (node ids, buses,
buffers -- every client's allocator and the server's reserved ranges share
the one occupancy-map model, internally locked per handle); v11 the
`clausters_core_patch_compile` cord->bus pass (a directed patch JSON in, its
GraphDef wiring JSON out -- the GUI patcher's translation, shared so every
client compiles a patch identically); v12 the notation surface
(see `clausters_notation`) -- the pure
`clausters_core_svg_to_display_list` and `clausters_core_voice_to_mei`,
plus, behind `verovio`, the editable
`clausters_score_*` handle, so a client binds the notation layer instead of
reimplementing it; v13 the `clausters_core_bundle_*` component-bundle pass
(a manifest's requirements, one mounted instance's resolution, and the
writers' pre-flight -- shared so a bundle authored in any language mounts
identically in a tab, on the desktop and over loopback); v14
`clausters_core_stats`, the peak/RMS of one channel of an interleaved
buffer (what a render reports back, so no client writes the loop); v15 the
document surface -- `clausters_document_apply` and
`clausters_document_resolve` -- which is how every client binds one
implementation of what an edit *means* instead of three: the document and
the intent cross by value and the new document comes back, rather than each
client holding handles into a Rust object graph; v16 the undo log
(`clausters_log_*`), which crosses as a **handle** where the document
crosses by value -- a bulk inverse leaves the log on purpose, so sending one
by value would carry every spilled span on every call, which is the cost
spilling exists to avoid. (v32 renamed these `clausters_history_*`; see
below.) **v19 is a format rather than a symbol**: the peak
cache the `clausters_core_peaks_*` builders emit is CLPK v3, which carries a
mean square beside each bucket's min/max, so a cache built by this surface is
longer than a v18 one and a reader that predates it cannot parse it (the
converse holds: v1 and v2 caches still load). v21 the shared-memory segment
(`clausters_core_shm_*`): a peer maps the file in its own language and asks
here for every offset and count, for the directory's seqlock, for the ring
framing and for a region file's name -- the numbers a binding used to
transcribe, which is how one of them came to declare 1024 control buses
against a server that had 16 384. **v21 also carries**
`clausters_core_peaks_multi_write_buckets`, the receiving half of
`/buffer_stream`: a run of buckets somebody else measured, folded into a
cache in place, so a client that cannot map the memory a recording is
filling still draws it. **v23 the score model** -- `clausters_core_sheet_apply`,
`clausters_core_sheet_to_mei` and `clausters_core_sheet_ops`: notation as
data a client holds and operations as data it sends, so one implementation
of what an edit to a score *means* serves every client and, more to the
point, serves a standalone host that has no client language in the process
at all. It is the same by-value shape the document surface took at v15, for
the same reason. The verbs are **not** symbols -- they ride inside the
payload -- so the catalog is what says which exist, and adding one moves
nothing here. **v24 the interpreter** -- `clausters_core_sheet_perform` and
`clausters_core_interpretation`: the path back out of the score, reading
what the symbols *mean* into sounding notes, and the default reading a
caller starts from when it wants another one. Two symbols rather than one
because an override has to be able to read the defaults before editing them,
and a client that wrote those numbers down for itself would play the same
score at a different amplitude than the other client does. **v25 the
reader** -- `clausters_core_mei_to_sheet`: a *document* back into the model,
which is the other return path and the one that makes a score opened from
typed text editable at all. One symbol for every notation format there is,
because the engraver normalizes whatever it loaded to MEI before this sees
it. **v26 the score's edit path** -- `clausters_score_apply` and
`clausters_score_sheet`: an open document is edited through the *model's*
verbs rather than through the engraver's editor, so there is one
implementation of what an edit to a score means and a standalone host
performs the same one. The engraver's editor stays as the escape hatch for a
document that has no model behind it. **v27 which item a page element is** --
`clausters_core_item_id`: the step between a selection on the page and a
model verb, answered by the emitter that spelled the element rather than by
each client working the spelling out again. **v28 a take's length is
seconds** -- `clausters_document_resolve` takes `frames_per_second` beside
`frames_per_beat`, because the document now measures a placement in beats
and what it places in the unit of that element's own data, so one ratio can no
longer answer both questions. **v29 the multitrack's time map** --
`clausters_tempomap_*`: a beat is a logical coordinate and the tempo that
turns it into a second can change along the multitrack, so the conversion stops
being a scalar and becomes an integral. Additive: the affine functions stay
exactly as they were, and a one-segment map computes their expression.

**v30 a tempo curve has a shape** -- `clausters_tempomap_segment` writes
**seven** `f64` instead of six (the seventh is the curvature), and
`clausters_tempomap_shaped`/`_env` write a shaped ramp and a whole finite
envelope. Breaking rather than additive: the segment payload widened, and
its fourth number is now an envelope shape number rather than a flag, so a
reader that does not know shape 2 or 5 misreads a segment it can see.

**v31 the map is a value** -- `clausters_tempomap_version`, `_dump` and
`_load`: the edit counter a holder of a *shared* map compares, and the map
written out as its breakpoints and read back through the ordinary writers.
Additive, and the counter still moves: the ctypes binding declares every
symbol eagerly, so a staged library missing these fails at load -- with
*"speaks ABI v30, this binding v31"* rather than an `AttributeError` on a
name nobody was looking at.

**v32 the log became a history**, and the rename is the honest part of a
breaking change: the handle no longer holds one document's undo but one
*editing context* -- the structures registered in it and one ordered pile
over them -- so `clausters_log_*` became `clausters_history_*`, with
`clausters_history_register` minting a structure's identity and every call
that names one taking it. `undo` and `redo` lost their document argument and
apply nothing: a history holds structures this surface cannot reach, so they
hand back each payload with the structure it belongs to (`{"inverses": ...}`,
`{"edits": ..., "remaining": ...}`) and the caller applies them through whatever
door each domain has. `record` gained the coalesce **key**, because "the
same thing done the same way" is a sentence in a vocabulary the pile does
not read.

**v33 an entry is a transaction.** `clausters_history_record` takes the
whole entry as one JSON request -- a label, a coalesce flag and a list of
legs, each naming its structure -- because a gesture may touch more than one
structure and has to undo as one step, and a leg at a time would let half a
transaction land. `clausters_document_inverse` came with it: a caller
recording its own entry needs the inverse read *before* the edit lands, and
only the arrangement can state one for the arrangement.

**v34 what a history refuses to promise.** A leg may carry no `backward`:
an act with no inverse is recorded, marked, and walked past in both
directions, so `clausters_history_undo`/`_redo` now answer with the entry's
`label` and the `skipped` labels beside the payloads. Deleting a structure
is `clausters_history_forget`, which invalidates the entries naming it and
defers the free -- undoing a deletion has to be able to give the data back --
with `clausters_history_released` saying when the last entry holding it has
retired. And the save mark is the pile's: `clausters_history_mark_saved`,
`_dirty` and `_saved_reachable`.

**v35 the vocabularies are named once.** `clausters_domain_coalesce_key`
answers the coalesce sentence for any domain the crate speaks -- the
arrangement, a curve, a span of samples, a timeline -- because a caller
recording its own entry has to state a key the pile cannot compute, and
spelling four vocabularies' rules again in ctypes and again in TypeScript is
the divergence `clausters_document_coalesce_key` was given a door to
prevent. Additive, and the counter still moves for the reason v31 states:
the ctypes binding declares every symbol eagerly, so a staged library
missing this one fails at load with a version mismatch rather than an
`AttributeError` on a name nobody was looking at. One behaviour moved with
it and is not additive: an **empty** `writesamples` -- the inverse the
document can state for a destructive edit -- now bumps the source's
generation instead of applying as a no-op, so a reader's copy is marked
stale by an undo as it is by the edit.

**v36 a domain inverts its own edits.** `clausters_domain_edit` applies a
payload to a structure held as its own state -- a curve's points, a
timeline's events -- and answers with what it now is *and* the payload that
puts it back, both in one call because the inverse has to be read before the
edit lands. It is the other half of v35's argument: the coalesce sentence
and the inverse are the same vocabulary's rule, and a client computing the
second itself is the divergence the first was given a door to prevent. Two
domains are deliberately not served: the arrangement's tree, which needs a
version to check against and a grid to snap to and has
`clausters_document_apply` of its own, and a span of samples, whose frames
live in a buffer rather than in a value. Additive, and the counter moves for
v31's reason.

**v37 a score can be put back.** `clausters_score_load` (`JsScore.load` in a
page) loads a MEI state into an engraved score and clears the shared layer's
own stack, which is what an undo of a page needs once the history is the
editing context's rather than the engraver's: one score, one order.

**v38 a curve's axis is not the view's to invent.**
`clausters_core_curve_axis` answers what a break-point curve is *drawn*
against -- its range with a tenth of headroom, and, given the axis already in
hand, only widened where the data stopped fitting inside it. It is a drawing
rule rather than a signal one, and it is here for the reason the project
gives for all of them: it was written twice, once per client, and was about
to be written a third time for the standalone curve editor. Recomputed per
redraw it makes an edit rescale the picture, so the two clients agreeing
about it is the difference between one curve drawn one way and one curve
drawn two. Additive, and the counter moves for v31's reason.

**v39 a widget id names what it draws.** `clausters_widgetids_*` is the GUI
namespace with two doors over one occupancy map: the anonymous lease a
hand-built tree takes, and a **keyed** id asked for by naming the structure,
the role and which one it is -- the same name getting the same number for as
long as it keeps being drawn. It is here rather than in each client because
a leased id is what makes an edit-back in flight across a redraw land on the
wrong widget, and a table written twice would agree about that in one
language and not the other. `_begin`/`_retire` are the draw cycle: what was
not asked for is taken back, ascending, so two clients free the same widgets
in the same order. Additive, and the counter moves for v31's reason.

**v40 a redraw is the difference.** `clausters_gui_difference` answers what
to send so a host drawing one picture draws another: one `/gui_set` per
widget whose props moved, or the word that says the shape changed and the
tree has to go whole. A redefine frees the old subtree, so it takes every
widget's screen state with it and drops what the host had pending -- and a
walk deciding when that is necessary is a rule, not a convenience, which is
why it is here rather than once per client. Additive, and the counter moves
for v31's reason.

**v41 a change of shape costs a subtree, not the window.**
`clausters_gui_difference` answers `{whole, redefine, sets}` where it
answered `{define}` or `{sets}`: `/gui_def` names any widget, so a clip that
appeared in one lane is that lane's definition and every other lane keeps
the zoom, the scroll and the selection it had. **Not additive** -- the same
symbol answers a different document -- which is exactly why the counter has
to move: a staged library one version behind would otherwise be read as
saying "nothing changed" for every redraw.

**v42 the difference goes, because the host reconciles.**
`clausters_gui_difference` is removed. It answered *what to send so a host
drawing one picture draws another*, which is only a question a caller
holding a copy of the host's picture can ask -- and no caller can hold one:
the host mutates on its own (a drag writes an offset per frame, a wheel
writes a window, a marquee writes a mark) and screen state is reported by
nothing, correctly. A `/gui_def` now means *make it look like this*: the
host walks the tree it was handed beside the tree it draws, matches widget
to widget by the id that names what it draws, and keeps what is its own. So
the decision moved to the only place that has the true copy, and it did not
move as this symbol -- it is a comparison of a document with a **widget
tree**, not of two documents. **Removing a symbol**, so the counter moves and
a caller of it fails to link rather than diffing against a picture nobody is
drawing.

**v43 a multitrack's picture is the crate's.** `clausters_multitrack_picture`
answers the rows and boxes a multitrack draws as, and
`clausters_multitrack_read` answers what a report of those boxes *means* in
the multitrack's own vocabulary. Both are in beats and seconds, because the shape
is the format's and the time is `tempomap`'s; a caller crosses to its own
axis with the calls it already binds. **Additive**, and the reason the
counter moves at all is that a client which cannot find them has no way to
draw a multitrack without writing the mapping again -- which is the thing
they exist to prevent.

**v44 the routing table is the crate's.** `clausters_view_not_an_edit`
answers the `/gui_event` tags that are screen state rather than edits, which
each client held as its own literal list. **Additive**, and the counter
moves for the same reason v43 did: a client that cannot find it writes the
list again, which is the divergence the symbol exists to end.

**v45 the catalogue views are the crate's.** `clausters_view_props` answers
the widget a waveform, a curve or a roll is and what is on it, from the
facts a caller states -- one door with the kind named, so a view the crate
learns to draw needs no new symbol. **Additive**, and it moves the counter
because a client that cannot find it assembles the picture itself, which is
the third implementation this ends.

**v46 a history walk is one door.** `clausters_history_walk` takes the
direction and answers the legs already gathered per structure, replacing
`clausters_history_undo` and `clausters_history_redo`. **Removing symbols**,
so a caller of the old pair fails to link rather than keeping its own copy
of the two rules that moved: which side of an entry a direction reads, and
which legs a structure owns.

**v47 a multitrack's curves are in its picture, and a report of them is read
here.** `clausters_multitrack_picture` answers `curves` (a track's
automations, each a row of its own) and `layers` (a region's, each inside
its box) beside the rows and boxes, and `clausters_multitrack_read_points`
answers what a report of every curve *means* -- one `SetAutomation` per
curve whose break-points moved. **Additive**, and the counter moves for the
reason v43's pair did: a client that cannot find them writes the mapping
again in its own language.

**v48 a report of a multitrack's rows is read here too.**
`clausters_multitrack_read_rows` answers what a report of every row *means*
-- one `SetTracks` whatever changed, so adding a track, removing one with
its boxes, reordering the stack and moving a fader are one verb and one
entry. **Additive**, and the counter moves for the reason the other two
readers did: the client that could not find it was writing the mixer's half
of this mapping in its own language already, and the half it did not have
(a track added, a track gone) is exactly where two clients drift.

**v50 a projection is bound, not re-derived.** `clausters_editing_*` is the
first door onto `clausters-editing`: what an editable structure owes its
three endpoints -- the props a host draws it with, and in time the payloads
an edit becomes and the operations that make a server sound it. The first of
them is a break-point curve's props, which is deliberately the smallest
payload there is: what it establishes is that a *projection* crosses here at
all, beside the *rules* that already did. A projection written once per
client is one no compiler and no test reads against its twin, and that is
where a page and a script come to draw one curve two ways. **Additive**, and
the counter moves for v31's reason.

**v51 a multitrack's props are one answer.** `clausters_editing_multitrack_props`
hands back the rows, the boxes, the automations over both, their
break-points, which are hidden and which boxes loop -- everything a multitrack
has from the document alone. It was written three times before it was
written here, and the third was already in Rust: a standalone host draws the
same picture with no client in the process, so `crates/clausters-gui` linked its own
copy of the same sextuple, the same septuple and the same row height.
**Additive**, and the counter moves for v31's reason.

**v52 a gesture is read once, for every domain there is.**
`clausters_editing_intake` is the second projection: a tag and a flat list
of values become payloads in a structure's own vocabulary -- a curve's
points, a stroke over samples, a roll's two lanes, a multitrack's boxes, rows and
break-points. There were sixteen small readers before this, eight per
language, each able to disagree with its twin about what a septuple means;
it is **one** door for all four because a host reports every gesture the
same way, which is also what keeps a client from quietly growing a fifth
vocabulary. **Additive**, and the counter moves for v31's reason.

**v53 what is sounding is one reconciler.** `clausters_editing_instance_*`
is the third projection and the one with state: it holds what was made of
the last plan and answers the **difference** as a list of operations --
send this def, add this slot, set these ports, free that node. It opens no
socket, awaits nothing and allocates nothing, which is what makes it
testable with no server in the room and identical under NRT; an operation
names what it acts on by a handle rather than by a node id, a bus index or a
buffer number, because those are a running session's facts and the client's
to allocate. A handle rather than a function, for the same reason
`clausters_history_*` is one. **Additive**, and the counter moves for v31's
reason.

**v54 the conversation is one algorithm.** `clausters_editing_conversation_*`
is the protocol every editor speaks whatever it edits: what a message from
the host *is* (a close, a history step, an edit made against a picture that
is gone, or an edit to route), and what to answer it with. The floor and the
staleness rule are in it, which is where the version defects were, and the
envelope crosses rather than the payload -- what a report means already
crosses once through `clausters_editing_intake`. Pure, both of them: the
conversation's whole state is two integers, so a client keeps the pair and
hands it back. `clausters_editing_multitrack_names` goes with them, the
minting correction's half that is a fact about the multitrack. **Additive**, and
the counter moves for v31's reason.

**v55 the superseded readers go, and the format is askable.** The four
superseded doors -- `clausters_multitrack_picture` and the
three `clausters_multitrack_read*` -- are **removed**: the view is
`clausters_editing_multitrack_props` and the reading is
`clausters_editing_intake`, both clients call those instead, and
a door that answers half of what its replacement answers is a door that
invites the wrong call. `clausters_session_format` arrives in their place,
so a client can ask what format the crate writes instead of only knowing.
**Breaking**: a caller of the four is a caller of symbols that no longer
exist.

**v56 an editor's window is one composition.** `clausters_apps_multitrack_*`
is the first door of the applications crate: the window the multitrack
editor opens -- the time ruler above the multitrack, the multitrack, the transport row
-- and the props any widget of it is corrected with. Each client composed it
for itself and the standalone host composed a third, which had no ruler and
no transport at all. **Additive**, and the counter moves for v31's reason.

**v57 the editor is a handle.** `clausters_apps_multitrack_editor_*` holds
the multitrack editor between messages -- the conversation's floor, the
window's ids, the cursor -- and answers every turn: a gesture read and
applied with its inverse, the entry to record, the acknowledgement and the
corrections. Its verbs cross through one JSON door (`_call`), and it composes
the window itself, so the two stateless v56 doors are **removed** --
**breaking** for a caller of those two.

**v58 steps are carried out once.** `clausters_editing_runner_*` holds the
queue a playback's answers are walked through: the messages that may go out
now, the one awaited last, and what a reply releases. Each client walked
the steps its own way and the standalone host had a third walk, which could
not order a join's reads before its stitch. **Additive**, and the counter
moves for v31's reason.

**v59 one transport.** `clausters_editing_playback_new` takes only `chunk`:
the playback makes the transport's group at the top, binds it and makes the
multitrack inside it, the same for every endpoint. A client used to bind the
multitrack's own graph and the GUI host a group of its own, and said which by
passing `target` and `bind_transport`. **Breaking**: a caller of the
three-argument door is a caller of a signature that no longer exists.

**v60 a session is loaded once.** `clausters_editing_load` plans the reads
and the stitches that put a saved session's sources into a server, as steps
for the runner. Only the GUI host could open a session and sound it; a
client loaded each take by hand and could not load a join at all.
**Additive**, and the counter moves for v31's reason.

**v61 the samples editor's window is the crate's.**
`clausters_apps_samples_editor_*` holds a take, the measures its picture
stacks and the window's chrome, and composes and corrects the window; each
client composed it for itself. `clausters_apps_samples_measures` checks a
measure stack. **Additive**, and the counter moves for v31's reason.

**v62 one undo order across applications.** `clausters_apps_editing_*` holds
an editing context: the history, the version and the editors opened in it,
whose turns and history steps it takes. A verb runs once across its sizing
and filling calls, since a history is not copied for a sizing pass.
**Additive**, and the counter moves for v31's reason.

**v63 a take's step is its writes.** `clausters_apps_editing_new` takes no
argument: a step hands a take's writes back as payloads, which the member
turns into steps with the bound of the server the take is on, so a context
carries no bound of its own. An open answers the structure, and `record`
takes `coalesce` and answers the version. **Breaking** for a caller of the
one-argument door.

**v64 an editor is only a member.** `clausters_apps_multitrack_editor_*` and
`clausters_apps_samples_editor_*` are **removed**: both clients open their
editors in an editing context (`clausters_apps_editing_*`), which holds the
history they share. **Breaking** for a caller of the editor handles.

**v65 true peak.** `clausters_core_true_peak` measures the *reconstructed*
peak of one channel of an interleaved buffer -- the ITU-R BS.1770-4 Annex 2
filter at 4*, which is what makes a reading dBTP -- where
`clausters_core_stats` reports the largest sample. **Additive**, and the
counter moves for v31's reason.

**v66 loudness.** `clausters_core_loudness` measures an interleaved buffer
as ITU-R BS.1770 and EBU R 128 do: the gated integrated loudness, the
loudness range and the maximum momentary and short-term loudness.
**Additive**, and the counter moves for v31's reason.

**v67 the multitrack is in seconds.** A region, a fade, a curve point, a
marker and a span are seconds, so nothing that plans, draws or reads a
multitrack takes a tempo: `clausters_multitrack_plan`,
`clausters_editing_multitrack_props` and
`clausters_editing_instance_reconcile` lose `default_bpm`, a playback's
`locate` and `cue` take seconds, `clausters_editing_playback_beats_to_samples`
and `_samples_to_beats` become `_secs_to_samples` and `_samples_to_secs`, and
`clausters_editing_default_bpm` becomes `clausters_editing_default_tempo`, in
beats per second, which only a ruler reads. `clausters_session_migrate` reads
a session written in an older format as this one writes it. **Breaking**.

**v68 the structure is named, and a refusal says why.** The editing request
and outcome key `piece` is `multitrack`, the instance handle a playback
makes is `"multitrack"`, the mixer's graph is `clausters.multitrack.N`, and
the multitrack window's transport controls are `transport_rewind`,
`transport_play`, `transport_stop` and `transport_clock`.
`clausters_view_props` answers `{"error": reason}` for a kind it does not
draw or facts that will not read, where it answered nothing -- which both
clients stamped into a widget with nothing on it. **Breaking**.

**v69 a server has several transports.** `Shape` grows `transports` and
`transport_stride`, appended; its two transport offsets are transport 0's,
and transport `i`'s are `i * transport_stride` further on. The editing
playback's transport commands carry the transport id first, as every
`/transport_*` command now does. **Breaking**.

**v70 the audio editor's playback.** `clausters_editing_audio_playback_new`,
`_free` and `_call`: the audio editor as it is playing, every verb through
one JSON door. **Additive**, and the counter moves for v31's reason.

**v71 an event's keys are the core's.** `clausters_core_degree_to_midinote`
takes `alter` after `degree` and reads a fractional degree as an
alteration; the `clausters_core_pitch_*`, `_level_*`, `_split_degree`,
`_midinote_to_degree`, `_event_delta` and `_event_sustain` doors are new.
**Breaking**.

**v72 an event renders in the core.** `clausters_core_event_synth`,
`_event_midi` and `_event_of_midi`: a note's synth messages, an event's
MIDI messages, and MIDI bytes as the event that plays them back.
**Additive**, and the counter moves for v31's reason.

**v73 a sequence of events.** `clausters_document_sequence_new`, `_free` and
`_call`: the document's `EventSequence`, every verb through one JSON door.
**Additive**, and the counter moves for v31's reason.

**v74 the notes editor.** `clausters_apps_editing_open_notes` opens one over
a sequence handle, and the context's `openNotes` verb over data.
**Additive**, and the counter moves for v31's reason.

**v75 the notes editor's playback.** `clausters_editing_notes_playback_new`,
`_free` and `_call`. A blob in a step that is not samples travels as
`{"x": hex}`. **Additive**, and the counter moves for v31's reason.

**v76 the transport plays event lanes.** The notes editor's playback is an
event lane on its transport: `clausters_editing_notes_playback_call`'s
`replan` verb is gone (an edit is `update`, and nothing asks for the
transport's clock). New: `clausters_editing_playback_notes`, the
multitrack's notes regions as its lane's data, and
`clausters_apps_editing_bind_sequence`, a multitrack member's source bound
to a sequence handle. **Not additive** -- a verb went.

**v77 where a pass ends.** `clausters_editing_playback_set_stop_at_end` and
`_stops_at_end` are replaced by `clausters_editing_playback_set_end` and
`_end`, whose JSON says `null` (the transport rolls on), `"contents"` or an
end marker; the notes editor's playback takes the same through its `end`
verb and no longer marks the sequence's end on every play. New:
`clausters_editing_playback_play_pass`, the space bar's pass over a time
range or the loop switch, which the notes editor's `play` verb takes as
`range` and `loop`. **Not additive** -- two symbols went.

**v78 a note's curves are heard.** `clausters_editing_playback_notes`
takes the id spaces after `placed`, since the graphs a sequence's curves
play through allocate nodes, buses and buffers; `placed` is the events and
the lanes over their channels (a bare list of events is still read).
New: `clausters_editing_playback_set_loop`, the loop switch while the
multitrack plays. **Not additive** -- a signature moved.

**v81 an event's curves are sent by the client.**
`clausters_editing_event_curves`: the `/node_set`s a played event's curves
come to, one window at a time. Additive.

**v82 the notation keys are one table.**
`clausters_core_event_notation_keys`: what an event says about the page it
is written on, each key with what it holds, its unit and which way it is
read; and `clausters_core_event_written_midinote`, the MIDI note a
`pitches` value sounds. Additive. An event that states no sounding pitch
now sounds the first of its `pitches`, and `pitches`, `value`, `staff` and
`voice` no longer reach a synth as controls.

**v83 a score renders into a sequence.**
`clausters_core_sheet_render_events`: a sheet as the sequence that plays
it -- events with their notation keys, a channel to a voice, the dynamics
as lanes, the `notation` section. Additive. The interpretation gained
`dynamics_as` and `dynamics_cc`, which a caller that sends neither does not
notice.

**v84 a client writes a spectrogram cache.**
`clausters_core_stft_cache_size` and `clausters_core_stft_build`: the
short-time Fourier transform the GUI host draws a spectrogram from, as the
cache it maps. The analysis moved to the core from the host, which read
a format nothing else could write. Additive.

**v85 a sequence is read into a score.**
`clausters_core_sheet_read_events`: the way back from v83's render -- a
sequence's events read into a sheet, what they do not say decided by the
transcription that crosses with them. Additive. The render's `notation`
section gained `controls`, `marks` and `groups` and writes each staff as
it is written; a sequence with one curve of a note's own and one line is
now named MPE where it was named MIDI 2.0.

**v86 a score editor opens over a sequence.**
`clausters_apps_editing_open_score_over`: the score editor on the page a
sequence is read into, its edits written back to the sequence and
recorded as the sequence's. Additive.

**v87 a multitrack editor is handed an engraver.**
`clausters_apps_editing_bind_engraver`: the score a multitrack editor
engraves its boxes of notes with, each drawn as its page. Additive.

**v88 a selection is resolved against a tempo map.**
`clausters_document_resolve` takes a tempo-map handle where it took a
frames-per-beat ratio, so a selection may cross a tempo change. Breaking:
one parameter changed type.

**v89 a gesture is applied as one.** `clausters_domain_edit_all`: the
edits one gesture came to, all of them or none, with the payload that puts
each back. Additive.

**v90 the plugin catalog.** `clausters_core_plugin_catalog`,
`clausters_core_plugin_search` and `clausters_core_plugin_reference`: a
catalog read from scan rows, searched, and a plugin def's reference built
with its ports routed. Additive.

**v91 a note plays at a node, and event buses are allocated.**
`clausters_core_event_node_note`: a note event whose instrument is a node
(`{"node": id}`) rendered as the `/node_event` messages of one note,
identified by the caller. `clausters_ids_new` takes the server's event-bus
count after its transports, and space 5 is the event buses below the MIDI
bindings' half. Breaking: one parameter added.

**v92 a node's generic editor.** `clausters_core_node_editor`: the GuiDef of
a node's controls, generated from their description as `/def_query`
reports it, searched and paged. Additive.

**v93 an editor's working folder.** `clausters_core_workspace_create`,
`_path` and `_free`: a folder under the user's cache, on disk, held by a lock
while the handle lives and removed when it is freed, or by the next editor to
open when its process ended without freeing it. Additive.

**v94 the clients' audio coordinator goes.** The audio editor's application
moved into the GUI host, so `clausters_editing_audio_playback_new`, `_free`
and `_call` (and the wasm `AudioEditorPlayback`) and
`clausters_core_workspace_create`, `_path` and `_free` have no client to
call them, and are removed. Breaking: six symbols gone.

**v95 the context's door with id spaces goes.** No client runs the audio
editor's coordinator any more: the GUI host's application drives it in its
own process. `clausters_apps_editing_call_ids` (and the wasm `callIds`) had
no caller, and are removed. Breaking: one symbol gone.

**v96 the multitrack over a client's server goes.** The multitrack is the
GUI host's application, which reads its takes from their files and plays
them on an engine of its own; a script is its handler. So what a client
needed to load a session onto its own server and play it there has no
caller: `clausters_editing_load` and `clausters_editing_stitch` (wasm
`editingLoad`, `editingStitch`), the multitrack's playback
`clausters_editing_playback_*` and instance `clausters_editing_instance_*`
(wasm `MultitrackPlayback`, `Instance`), `clausters_multitrack_plan` (wasm
`multitrackPlan`), and the context's doors that opened a multitrack member
over a client's handle and bound it a sequence or an engraver,
`clausters_apps_editing_open_multitrack`, `_bind_sequence` and
`_bind_engraver` (wasm `openMultitrack`, `bindSequence`, `bindEngraver`).
Breaking: thirty-one symbols gone.

**v97 a voice's joins stop being read as a page.** A pattern's render
writes its joins and nothing of a page, and a join of one pitch is two
notes, not a tie; what keeps the joins and a page's slurs in agreement is
the document's (`events::articulation`, the sequence's `join` and
`unjoin` edits). So the rule that made ties and slurs of a voice's joins
has no caller: `clausters_core_articulation` (wasm `articulation`) is
removed. Breaking: one symbol gone.

**v98 a peak cache says what it is.** `clausters_core_peaks_info`: a
cache's frames, channels, base bucket and levels, read from its bytes --
the four facts the web client's pyramid answers, so the Python client's
`Peaks` answers them too without reading the format itself. Additive.


**v99 OSC is written and read once.** `clausters_core_osc_encode_message`
(a message from its address and its arguments as typed flat data: the tags,
one letter each, and the values little-endian at their OSC widths),
`clausters_core_osc_encode_bundle` (a bundle of packets already encoded, at
a timetag's 64 bits), `clausters_core_osc_decode_packet` (every message of a
packet with the time of the bundle that held it, in the same flat form) and
`clausters_core_osc_score` (an OSC score file of encoded bundles, in the
order of their times): the Python client's codec and score writer are the
core's, as the web client's already were. Additive.

**v100 the server's replies are read once.** `clausters_core_reply_read`: a
reply's kind (`node`, `tree`, `def`, `buffers`, `ugen`) and its arguments as
JSON in, its record out (`clausters_core::wire::replies`), the reader the GUI host
calls and both clients' records are built over. And
`clausters_core_config_user_path`, the user's configuration file by the
rule the server and the GUI host follow, which the Python client asks
rather than resolving the platform's folders again. And
`clausters_core_midi_parse`, a MIDI 1.0 message taken apart by the core's
one reader into its kind, channel and data, which both clients' responders
read. And `clausters_core_bundle_write`, a component bundle written from what
its author declared (its manifest, its GuiDef record, every file as canonical
JSON), which both clients' bundle writers hand their declarations to.
And `clausters_document_value`, a value of the document (a fade, a content,
a curve, a tempo, a meter, a span, a source, a session file) read whole or
written by the crate, which both clients' document modules read and write
through (and a multitrack session's dangling sources, `{"dangling": ...}`, its
views and its end); the multitrack handle's lookups also take `"whole": true`, an
addition to a request the call already carried. And the
`clausters_core_timeline_*` handle, a timeline's items kept by beat with the
pass a timeline plays by, and `clausters_core_playhead_anchor`, `_tail` and
`_end`, the line both clients' `PlayheadSync` draws. Additive.

**v101 a score has one history.** `clausters_score_undo`,
`clausters_score_redo`, `clausters_score_can_undo` and
`clausters_score_can_redo` are removed, with the stack of MEI snapshots
they walked: no client read it, since both walk the editing context's
pile and put a state back through `clausters_score_load`, and every edit
still kept a copy of the page on it. Breaking: four symbols gone.

**v102 a file is a document file.** `clausters_session_format` and
`clausters_session_migrate` are `clausters_document_format` and
`clausters_document_migrate`, and the kind of value `clausters_document_value`
reads and writes is `file`, where it was `session`: a session is a running
one, and this is a file. `sequence_files` takes and answers `file` too, and
writing a file that names no application is refused. The JSON of a file does
not change. Breaking: two symbols renamed.

**v103 the project.** `clausters_core_project`, which folder is the project of
a program, by the rule the server and the GUI host follow, and the nearest
`clausters.toml` (`clausters_core::formats::project`). Additive.

**v104 timecode.** `clausters_core_timecode`, the timecode of an instant at a
frame rate (`HH:MM:SS:FF`, drop frame where asked), and
`clausters_core_timecode_secs`, the second a written one starts at
(`clausters_core::timing::timecode`). Additive.

**v105 a client's queue.** `clausters_editing_moot`, which of the reports
waiting in a client's queue a newer one of the same parameter makes moot, by
the rule the host's applications read theirs by
(`clausters_editing::parameter`). Additive.

**v106 the inputs of a server.** `clausters_ids_new` takes `inputs` after
`outputs`: a client's audio buses start above both, where they started on the
first input. Breaking: one signature.

**v107 a theme's file.** `clausters_core_theme_file`, a theme of the GUI host
read from the text of its file and written as it
(`clausters_core::formats::theme`). Additive.

**v108 a server of another shape.** `clausters_ids_reshape`, a client's id
spaces taken to another server shape by the share they have, keeping what is
held (`clausters_core::wire::ids`): what a client does when its server is
booted again on a device of another width. Additive.

**v109 a file named by the time.** `clausters_core_file_stamp`, the local date
and time as a file name carries them (`clausters_core::platform::dates`).
Additive.
