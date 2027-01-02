# The shared core's binding surface

`clausters-core` is the single source of truth for the value- and time-level
computations the server and every client must agree on. Three bindings carry it
outward, and **only the first is checked by a compiler**:

| Binding | What it is | How it is kept honest |
|---|---|---|
| `clausters-ffi` | the C ABI (`extern "C"`, flat data) | cargo — a core signature that moves breaks the build |
| `clausters-core-web` | the wasm/JS surface (`wasm_bindgen`) | cargo, against core — but nothing ties it to the C ABI |
| `clausters/_native.py` | the ctypes declarations over the C ABI | `clients/python/tests/test_native_parity.py`, against the header the crate generates |

The Python leg needs no table: it must cover the C ABI **entirely**, so its test
compares the two sets directly and fails on anything the binding never declared.
It compares the **types** too: `crates/clausters-ffi/include/clausters_ffi.h` is
the C ABI's header, generated from the crate by cbindgen and kept equal to it by
`crates/clausters-checks/tests/c_header.rs` (regenerate it with
`CLAUSTERS_BLESS=1 cargo test -p clausters-checks --test c_header`), and every
declared parameter and return type is held against it through a fixed table of
equivalents, so a width that disagrees fails before a number comes back wrong.

The two crates have **one shape**: `clausters-core-web` is split into the same
modules by subject as `clausters-ffi` (`registry`, `time`, `tempomap`, `event`,
`document`, `history`, `notation`, ...), so a row of the table below is read
file against file. What only one side has is a module of its own there:
`osc` and `midi` in wasm; `shm`, `ws` and `out` (reading a caller's string,
filling its buffer) in C.

The wasm leg is different, and this file exists because of that difference. It is
**not** obliged to mirror the C ABI, and pretending otherwise would make the
check unreadable: a browser already has WebSocket, `libverovio` is not built for
wasm, JavaScript has no `u64`, and wasm frees by `Drop` where C needs an explicit
`_free`. So the two surfaces legitimately differ — which means the interesting
question is never "are they equal" but **"is each difference one somebody
decided?"**

That is what the table below records, and what `crates/clausters-checks/tests/bindings.rs` enforces:
every symbol either appears in a row, or the test fails. Adding a function to
one binding and not the other is allowed; adding it and *not saying why* is not.

The `plugin_shm` audio plane is native host infrastructure, with no C/wasm client
exports. Both clients discover plugins through the same OSC command:
`Server.scan_plugins(*dirs, timeout=...)` / `server.scanPlugins(dirs, timeout)`.
The variadic Python directories versus a TypeScript array are `idiom`; both
return the JSON rows specified in [native plugin discovery](schemas.md#native-plugin-discovery).

## How to read a row

The note column carries one of three verdicts, and they mean different things:

- **`idiom`** — the same capability, shaped for the language. Nothing to do.
- **`n/a`** — deliberately absent, with the reason. Nothing to do.
- **`gap`** — present on one side, missing on the other, and **nobody has
  decided**. These are the rows worth reading: each is either work waiting or a
  decision waiting to be written down. They are not failures — the test passes
  with gaps in it — because a manifest that forbade them would just be lied to.

When you add a core function and bind it, add its row. When you bind it on one
side only, say which verdict applies. If the honest answer is "I have not
thought about the other side", write `gap` — that is what it is for.

## How a C call hands bytes back

Two conventions, one per library, and every call follows its library's.

**`clausters-ffi` sizes and fills, in one function.** The caller passes a buffer
and its capacity; the call returns the byte count the answer needs and writes
only when the answer fits, so a null or short buffer is a sizing pass and the
caller repeats the call with a buffer that fits. Most calls simply compute the
answer twice. Two keep it between the passes, for different reasons, and so keep
different things:

- **`clausters_document_snapshot`** is a pure read that is the size of the
  document, so it keeps the serialized bytes rather than serializing twice. It
  needs no key: any edit drops them.
- **`clausters_apps_editing_call`** runs a verb that changes a history, which
  must not run twice, so it keeps the answer *with the request* and hands it
  over only to the same request again.

A mutating call that keeps nothing commits only when the bytes are written, so
its sizing pass changes nothing (see [the document](#the-document)).

**`clausters-midi` allocates.** A writer returns a buffer Rust allocated and its
length through an out pointer, and the caller frees it with
`clausters_midi_free`. It is its own library with its own cdylib, and a file
writer's answer is produced once and kept by the caller, which is the ordinary C
shape for that. **Its symbols are exported by that library alone**: they are
the crate's `cabi` feature, a default, and every crate that links it into a
binary of its own and calls it from Rust (the server, the GUI host, the wasm
cores) leaves the feature off, since a cdylib exports every `no_mangle`
function of every crate it links.

In wasm neither applies: a call returns the bytes or the string.

## What a panic becomes

A verb that panics has a bug, and the two bindings answer it differently
because the two platforms do.

**Through the C ABI, a panic is an answer.** An unwind that reaches an
`extern "C"` function aborts the process, and the process is the caller's: an
interpreter with an unsaved session in it. So the doors that run a verb and
answer JSON (`clausters_apps_editing_call` and the other doors of the
applications, the document's, the runner's and the playback's) catch it and
answer `{"error": "internal: ..."}`, which a client raises as it raises any
refusal; the calls that answer a value through a handle (the history, the
registries, the id tables) answer what they answer for a null handle. A
handle's lock is taken whether or not an earlier panic poisoned it, so the next
call on that handle still answers. The doors that edit a copy and commit it
lose nothing; a context caught in the middle of an edit keeps what the verb had
done, which is what `internal` warns of.

**In a page, a panic ends the module.** wasm aborts on a panic and a module that
trapped cannot be called again, so there is nothing to answer with. What the
wasm core does is write the panic's message and location to the console as it
goes, where the bare trap would say only `unreachable`. This is `n/a` rather
than a gap: recovery would need the engine rebuilt with unwinding, and the page
reloads.

## Numbers, signals and measurement

| C ABI (`clausters-ffi`) | wasm (`clausters-core-web`) | Note |
|---|---|---|
| `clausters_core_unary` | `unary` | |
| `clausters_core_binary` | `binary` | |
| `clausters_core_list` | `list` | `idiom` — the list functions (`normalize`, `integrate`, `resamp1`, `asrandomtable`, `mirror`, `stutter`, `pyramid`, …): C writes into a buffer the caller sized from the op's output length, wasm returns the list |
| `clausters_core_list_len` | — | `n/a` — how long a list function's result is, which C needs to size the buffer it hands `clausters_core_list`; wasm returns the list, whose length is its own |
| `clausters_core_blendat` | `blend_at` | `idiom` — the read method is a `BoundOp` number in C and its name in wasm |
| `clausters_core_calc` | `calc` | `idiom` — the numeric functions that are not operators (`degrad`, `erf`, `snap`, `bilin`, …), in `f64`; C takes the function by number, wasm by name |
| `clausters_core_scale_calc` | `scale_calc` | `idiom` — the same for the four that read a scale or a sorted list (`degkey`, `keydeg`, `nearestinscale`, `nearestinlist`) |
| `clausters_core_bound` | `bound` | `idiom` — `clip`/`wrap`/`fold` between two bounds; the same sequence-against-one-value split as `unary`/`binary` |
| `clausters_core_map` | `map` | `idiom` — the range maps (`linlin`, `linexp`, `lincurve`, …). C takes a whole sequence and writes it through an out pointer, as it does for the op tables above; wasm maps one value, and the client loops — the same split `unary`/`binary` already have, for the same reason (a ctypes call is worth batching, a wasm-bindgen call is not) |
| `clausters_core_whitenoise` | — | **gap** — `JsRng` steps values one at a time; there is no buffer fill, so a browser cannot reproduce a server noise stream in one call |
| `clausters_core_window` | — | **gap** — the FFT smoothing windows. Nothing in the browser transforms anything: a spectrum is a view and the GUI host draws it, reaching `spectrum` and `window` as a Rust caller of the core |
| `clausters_core_true_peak` | `true_peak` | both — the **reconstructed** peak of one channel of an interleaved buffer, where the row below reports the largest sample. The ITU-R BS.1770-4 Annex 2 filter at 4×, which is what makes a reading dBTP; C and wasm both return the amplitude, there being one number to return |
| `clausters_core_loudness` | `loudness` | `idiom` — the **loudness** of an interleaved buffer as ITU-R BS.1770 and EBU R 128 measure it: integrated, range, and the maximum momentary and short-term readings. C writes the four through an out pointer and takes the weights as a nullable pointer; wasm returns them as an array and takes the weights as an optional one — the split `clausters_core_stats` makes. The streaming `LoudnessMeter` has no door on either side: a live meter runs in the host, a Rust caller of the core |
| `clausters_core_stats` | `channel_stats` | `idiom` — the peak and RMS of one channel of an interleaved buffer; C writes the pair through an out pointer, wasm returns it as a two-element array |
| `clausters_core_correlation` | `correlation` | |
| `clausters_core_shape_value` | `shape_value` | `idiom` — one envelope segment's level at a position, SuperCollider's shape numbers, what `EnvGen` plays and `pseg` reads; the same five scalars on both sides |
| `clausters_core_curve_axis` | `curve_axis` | `idiom` — the axis a break-point curve is *drawn* against: its range with a tenth of headroom, held and only widened once a view has one. C reads the kept axis out of the same `out` pointer it writes (a flag says whether to), wasm takes it as two optional arguments and returns the pair — the same split `clausters_core_stats` makes, and for the same reason. It is a **drawing** rule in the core because it was already written twice, and a range recomputed per redraw makes an edit rescale the picture |
| `clausters_core_lissajous` | `lissajous` | |
| `clausters_core_hz_to_mel` | `hz_to_mel` | the perceptual axes a spectrogram labels. Both clients spell the pair `cpsmel`/`melcps`, following SuperCollider's `<from><to>` conversions (`midicps`, `cpsoct`) — the core keeps the `hz_to_*` names because that is what the GUI host's ruler calls |
| `clausters_core_mel_to_hz` | `mel_to_hz` | |
| `clausters_core_hz_to_bark` | `hz_to_bark` | as above, spelled `cpsbark`/`barkcps` |
| `clausters_core_bark_to_hz` | `bark_to_hz` | |

## Time and the beat grid

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_beats_to_secs` | `beats_to_secs` | |
| `clausters_core_secs_to_beats` | `secs_to_beats` | |
| `clausters_core_secs_to_samples` | `secs_to_samples` | |
| `clausters_core_samples_to_secs` | `samples_to_secs` | |
| `clausters_core_timecode` | `timecode` | `idiom` — the timecode of an instant at a frame rate, `HH:MM:SS:FF`; C fills a buffer and answers 0 for a rate that is none, wasm returns the string and throws for one |
| `clausters_core_file_stamp` | `file_stamp` | `idiom` — the local date and time a file is named by, `20270101-153012`; C fills a buffer, wasm returns the string |
| `clausters_core_timecode_secs` | `timecode_secs` | the second a written timecode starts at; NaN on both sides for text that is not one |
| `clausters_core_unix_to_sample` | `unix_to_sample` | |
| `clausters_core_quant_delay` | `quant_delay` | |
| `clausters_core_bar` | `bar` | |
| `clausters_core_beat_in_bar` | `beat_in_bar` | |
| `clausters_core_unix_to_ntp` | `unix_to_ntp` | |
| `clausters_core_ntp_timetag` | — | `n/a` — wasm packs the timetag inside the bundle encoders (`osc_encode_bundle` from Unix seconds, `osc_encode_score_bundle` from render seconds); nothing on that side holds a raw NTP value |
| `clausters_core_degree_to_midinote` | `degree_to_midinote` | |

## An event's keys

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_midinote_to_degree` | `midinote_to_degree` | `idiom` — C writes `[degree, alter]` into an out array; wasm returns it |
| `clausters_core_split_degree` | `split_degree` | `idiom` — the same out array against a returned pair |
| `clausters_core_pitch_resolve` | `pitch_resolve` | `idiom` — the same out array against a returned pair |
| `clausters_core_pitch_set` | `pitch_set` | `idiom` — C rewrites the six keys in place; wasm returns them rewritten |
| `clausters_core_level_resolve` | `level_resolve` | `idiom` — the same out array against a returned pair |
| `clausters_core_level_set` | `level_set` | `idiom` — C rewrites the three keys in place; wasm returns them rewritten |
| `clausters_core_amp_of_velocity` | `amp_of_velocity` | |
| `clausters_core_velocity_of_amp` | `velocity_of_amp` | |
| `clausters_core_event_delta` | `event_delta` | |
| `clausters_core_event_sustain` | `event_sustain` | |
| `clausters_core_event_synth` | `event_synth` | `idiom` — C reads `{"event", "node"}` as one JSON request and fills a buffer; wasm takes the event's JSON and the node as two arguments and returns the string |
| `clausters_core_event_node_note` | `event_node_note` | `idiom` — C reads `{"event", "note"}` as one JSON request and fills a buffer; wasm takes the event's JSON and the note id as two arguments and returns the string |
| `clausters_core_event_midi` | `event_midi` | `idiom` — the same request/argument split, with the channel |
| `clausters_core_event_of_midi` | `event_of_midi` | `idiom` — C reads `{"bytes"}` as JSON; wasm takes the bytes as a `Uint8Array` |
| `clausters_core_event_notation_keys` | `event_notation_keys` | |
| `clausters_core_event_written_midinote` | `event_written_midinote` | |

## Randomness

| C ABI | wasm | Note |
|---|---|---|
| `clausters_rng_seed` | `JsRng.new` | `idiom` — C mixes a seed into a state the caller then steps; wasm wraps the state in an object |
| `clausters_rng_next_f64` | `JsRng.next_f64` | |
| `clausters_rng_next_below` | `JsRng.next_below` | |
| `clausters_rng_next_u64` | — | `n/a` — JavaScript has no `u64` to hand back; the float reads are the surface there |
| `clausters_rng_draw` | `JsRng.draw` | `idiom` — the distributions (`rand`, `rrand`, `exprand`, `linrand`, `coin`, `irand`, `gauss`, …): C takes the distribution by number, wasm by name |
| `clausters_rng_windex` | `JsRng.windex` | |
| `clausters_rng_tablerand` | `JsRng.tablerand` | |
| `clausters_rng_scramble` | `JsRng.scramble` | `idiom` — C writes the permutation through an out pointer, wasm returns it |
| `clausters_rng_sputter` | `JsRng.sputter` | `idiom` — C writes the indices into a buffer of `maxlen` and returns how many, wasm returns them |
| — | `JsRng.spawn` | **gap** — a child stream, the reproducible-substream primitive |

## The beat queue

| C ABI | wasm | Note |
|---|---|---|
| `clausters_sched_new` | `JsScheduler.new` | |
| `clausters_sched_free` | — | `idiom` — wasm frees by `Drop` |
| `clausters_sched_push` | `JsScheduler.push` | |
| `clausters_sched_peek_time` | `JsScheduler.peek_time` | |
| `clausters_sched_pop_due` | `JsScheduler.pop_due` | |
| `clausters_sched_remove` | `JsScheduler.remove` | |
| `clausters_sched_len` | `JsScheduler.len` | |
| `clausters_sched_clear` | `JsScheduler.clear` | |
| — | `JsScheduler.is_empty` | `idiom` — `len == 0`, spelled the way a JS collection is read |

## The tempo map

The beat↔second map under a tempo that changes as it goes — the integral
of `1/tempo`, which is what makes a length in beats meaningless without a
position. One implementation, every client bound to it.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_tempomap_new` | `JsTempoMap.new` | |
| `clausters_tempomap_anchored` | `JsTempoMap.anchored` | |
| `clausters_tempomap_free` | — | `idiom` — wasm frees by `Drop` |
| `clausters_tempomap_clone` | `JsTempoMap.copy` | `idiom` — `clone` is taken by JS object semantics, so the method says `copy` |
| `clausters_tempomap_secs_at` | `JsTempoMap.secs_at` | |
| `clausters_tempomap_beats_at` | `JsTempoMap.beats_at` | |
| `clausters_tempomap_tempo_at` | `JsTempoMap.tempo_at` | |
| `clausters_tempomap_span_secs` | `JsTempoMap.span_secs` | |
| `clausters_tempomap_span_beats` | `JsTempoMap.span_beats` | |
| `clausters_tempomap_push` | `JsTempoMap.push` | |
| `clausters_tempomap_ramp` | `JsTempoMap.ramp` | |
| `clausters_tempomap_shaped` | `JsTempoMap.shaped` | |
| `clausters_tempomap_env` | `JsTempoMap.env` | `idiom` — C takes four parallel arrays and a length, wasm takes four `Vec`s |
| `clausters_tempomap_truncate_from` | `JsTempoMap.truncate_from` | |
| `clausters_tempomap_len` | `JsTempoMap.len` | |
| `clausters_tempomap_segment` | `JsTempoMap.segment` | `idiom` — C writes seven `f64`s into a caller buffer, wasm returns the array |
| `clausters_tempomap_last` | `JsTempoMap.last` | `idiom` — as above, three `f64`s |
| `clausters_tempomap_version` | `JsTempoMap.version` | `idiom` — a getter in JS; `f64` there rather than `u64`, so a caller compares with `!==` instead of carrying a BigInt across the boundary |
| `clausters_tempomap_dump` | `JsTempoMap.dump` | `idiom` — the map's breakpoints as JSON. C writes into a caller buffer and returns the size it needs (the `clausters_core_bundle_*` convention); wasm returns the string |
| `clausters_tempomap_load` | `JsTempoMap.load` | `idiom` — C takes pointer and length and answers null; wasm takes the string and answers `undefined` |
| `clausters_tempomap_from_changes` | `JsTempoMap.from_changes` | a map from a document's **authored** tempo entries plus the tempo a document that never said one leaves to its reader. Three decisions a reader of a document would otherwise take again per language: a ramp reaches the *next* entry (a stored breakpoint carries its far end so a segment answers without looking forward, and an entry a person edits cannot), the default is prepended when the first entry is past beat 0 (a map anchored there puts beat 0 at a negative second), and no entries at all is the default alone. The document crate cannot hold this — it depends on serde and nothing else, so it states what a document *says* about tempo and never what that means in time |
| — | `JsTempoMap.is_empty` | `idiom` — always false (a map holds a segment), spelled as `JsScheduler` does |

## The sample-clock model

| C ABI | wasm | Note |
|---|---|---|
| `clausters_clocksync_new` | `JsSampleClockModel.new` | |
| `clausters_clocksync_free` | — | `idiom` — wasm frees by `Drop` |
| `clausters_clocksync_add_anchor` | `JsSampleClockModel.add_anchor` | |
| `clausters_clocksync_sample_at` | `JsSampleClockModel.sample_at` | |
| `clausters_clocksync_local_time_of` | `JsSampleClockModel.local_time_of` | |
| `clausters_clocksync_drift_ppm` | `JsSampleClockModel.drift_ppm` | |
| `clausters_clocksync_rate` | `JsSampleClockModel.rate` | |
| `clausters_clocksync_span` | `JsSampleClockModel.span` | |
| `clausters_clocksync_slope` | — | **gap** — the raw fit coefficient; wasm exposes only the derived reads |
| `clausters_clocksync_intercept` | — | **gap** — as above |
| — | `JsSampleClockModel.len` | **gap** — the anchor count |
| — | `JsSampleClockModel.is_empty` | `idiom` — `len == 0` |

## Id registries

| C ABI | wasm | Note |
|---|---|---|
| `clausters_registry_new` | `JsRegistry.new` | |
| `clausters_registry_free` | — | `idiom` — wasm frees by `Drop` |
| `clausters_registry_alloc` | `JsRegistry.alloc` | |
| `clausters_registry_release` | `JsRegistry.release` | |
| `clausters_registry_contains` | `JsRegistry.contains` | |
| `clausters_registry_in_use` | `JsRegistry.in_use` | |
| `clausters_registry_capacity` | `JsRegistry.capacity` | |
| `clausters_registry_clear` | `JsRegistry.clear` | |
| `clausters_registry_node_partition` | `node_id_partition` | |
| `clausters_registry_graph_audio_reserved` | `graph_bus_reserved` | `idiom` — C answers one number per call, wasm returns the pair |
| `clausters_registry_graph_control_reserved` | `graph_bus_reserved` | `idiom` — as above |
| `clausters_ids_new` | `JsIdSpaces.new` | `idiom` — **a client's id spaces**, sized from the server and sliced by a share: the node table's client range, the audio buses above the server's own outputs and inputs, both bus spaces clear of their GraphDef windows, the buffers, and the transports above the one addressed by number. One constructor with a `score` flag in C; two in wasm, because a constructor that cannot fail and one that can are two JS shapes. The policy every endpoint used to restate over its own registries, and had drifted on (two output buses by default against the server's output count) |
| `clausters_ids_new` | `JsIdSpaces.score` | `idiom` — the **offline score**'s spaces, whose node space never runs out: C passes `score` non-zero to the one constructor, wasm has a second one |
| `clausters_ids_free` | — | `idiom` — wasm frees by `Drop` |
| `clausters_ids_alloc` | `JsIdSpaces.alloc` | `idiom` — the space is a small integer in C and its name in wasm; exhaustion is `-1` in C and a thrown error in wasm |
| `clausters_ids_release` | `JsIdSpaces.release` | `idiom` — a double free is `-1` in C and a thrown error in wasm |
| `clausters_ids_narrow` | `JsIdSpaces.narrow` | `idiom` — **a narrower share, keeping what is held**: what a client does when a second client arrives on its server after it has allocated (a script opening a GUI host once its takes are loaded). Refused whole when a held id lies in the other half; `-1` in C, a thrown error in wasm |
| `clausters_ids_reshape` | `JsIdSpaces.reshape` | `idiom` — **another server shape, keeping what is held**: what a client does when its server says it is of another shape than it was, an engine booted again on a wider device. Refused whole when a held id lies outside it; `-1` in C, a thrown error in wasm |
| `clausters_ids_node_ended` | `JsIdSpaces.node_ended` | a node the server reports gone, taken back if it was this client's |
| `clausters_ids_contains` | `JsIdSpaces.contains` | `idiom` — as `alloc` for the space |
| `clausters_ids_in_use` | `JsIdSpaces.in_use` | `idiom` — as `alloc` for the space |
| `clausters_ids_share_of` | `share_of` | `idiom` — C writes the pair into an out-array, wasm returns it |
| — | `JsRegistry.unbounded` | **gap** — the capacity-less constructor |
| — | `JsRegistry.is_allocated` | **gap** — per-id occupancy read |
| — | `JsRegistry.base` | **gap** — the range's first id |

## The widget-id table

The GUI namespace's two doors over one occupancy map: the anonymous lease a
hand-built tree takes, and the **keyed** id a view asks for by naming what it
draws — the structure's identity in the history, the role the widget plays and
which one it is. A keyed name keeps its number for as long as it keeps being
drawn, which is what stops an edit-back in flight across a redraw from landing
on the wrong widget. It is one table rather than one per door because two id
spaces kept apart by arithmetic are two spaces that eventually overlap.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_widgetids_new` | `JsWidgetIds.new` | |
| `clausters_widgetids_free` | — | `idiom` — wasm frees by `Drop` |
| — | `JsWidgetIds.unbounded` | **gap** — the capacity-less constructor, as `JsRegistry.unbounded` |
| `clausters_widgetids_owner` | `JsWidgetIds.owner` | a drawer's identity, handed out by the table — one table serves a whole host, and a drawer each client invented for itself would eventually collide |
| `clausters_widgetids_alloc` | `JsWidgetIds.alloc` | |
| `clausters_widgetids_release` | `JsWidgetIds.release` | |
| — | `JsWidgetIds.alloc_block` | `n/a` — a contiguous run of anonymous ids, for the widgets of a bundle a **page** mounts, so that they come from the same table the page's `GuiHost` names its windows from. No C caller mounts a bundle: natively the host mounts it itself, in Rust, from its own table |
| `clausters_widgetids_id_for` | `JsWidgetIds.id_for` | `idiom` — C takes each string as pointer + length and answers -1 for "no id"; wasm takes `&str` and answers `undefined` |
| `clausters_widgetids_id_of` | `JsWidgetIds.id_of` | `idiom` — as above |
| `clausters_widgetids_forget` | `JsWidgetIds.forget` | `idiom` — as above |
| `clausters_widgetids_begin` | `JsWidgetIds.begin` | |
| `clausters_widgetids_retire` | `JsWidgetIds.retire` | `idiom` — C writes the ids through an out pointer and refuses (-1, retiring nothing) when the buffer is too small, since retiring is destructive and an under-sized buffer must be caught before the ids are gone; wasm returns the array |
| `clausters_widgetids_named` | `JsWidgetIds.named` | the bound a C caller sizes its `retire` buffer with |
| `clausters_widgetids_in_use` | `JsWidgetIds.in_use` | |
| `clausters_widgetids_contains` | `JsWidgetIds.contains` | |
| `clausters_widgetids_clear` | `JsWidgetIds.clear` | |

## Peak pyramids

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_peaks_build` | `JsPyramid.build` | `idiom` — wasm has one builder, which takes a channel count |
| `clausters_core_peaks_multi_build` | `JsPyramid.build` | `idiom` — as above |
| `clausters_core_peaks_cache_size` | — | `idiom` — C sizes the buffer, then fills it; wasm returns the bytes |
| `clausters_core_peaks_multi_cache_size` | — | `idiom` — as above |
| `clausters_core_peaks_multi_update` | `JsPyramid.update_range` | both — the span an edit touched, re-summarized; C rewrites the caller's cache bytes in place, wasm mutates the handle it already holds |
| `clausters_core_peaks_multi_empty` | `JsPyramid.empty` | both — the summary of a take allocated and not yet recorded into, so a client that will fill it from the stream does not allocate the take in silence to summarize it |
| `clausters_core_peaks_multi_write_buckets` | `JsPyramid.write_buckets` | both — the receiving half of `/buffer_stream`: buckets somebody else measured, folded in at an offset. Same split as the row above, and it is on both sides for the same reason the command is — a page cannot map the memory a recording fills, and a headless client that only listens cannot either |
| `clausters_core_stft_build` | `stft_cache` | both — the spectrogram cache of a mono take: the transform the GUI host draws from, as the bytes it maps. On both sides because the host reads the format on both — a mapped file natively, fetched bytes in a page — and until this nothing but the host's own crate could write it |
| `clausters_core_stft_cache_size` | — | `idiom` — C sizes the buffer, then fills it; wasm returns the bytes |
| — | `JsPyramid.from_bytes` | `idiom` — the two sides consume a cache differently: through the C ABI the pyramid is a byte blob whoever mapped it reads, while wasm keeps it as an object. The readers below are that object's face, and they answer **what the cache is** — never what it says: reading a cell, picking a level for a zoom or laying a row of columns is drawing, which is the GUI host's on both sides |
| — | `JsPyramid.to_bytes` | `idiom` — as above |
| `clausters_core_peaks_info` | `JsPyramid.frames` | both — **what a cache is**: its frames, channels, base bucket and levels. C reads all four from the bytes at once, into the four slots the caller gives it; wasm answers each as a getter of the object it holds. It is what lets both clients' `Peaks` answer the same four questions |
| — | `JsPyramid.channels` | `idiom` — the second of the four facts `clausters_core_peaks_info` reads at once |
| — | `JsPyramid.base_bucket` | `idiom` — as above |
| — | `JsPyramid.num_levels` | `idiom` — as above |

## Bundles and patches

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_bundle_requirements` | `bundle_requirements` | |
| `clausters_core_bundle_resolve` | `bundle_resolve` | |
| `clausters_core_bundle_validate` | `bundle_validate` | |
| `clausters_core_bundle_write` | `bundle_write` | `idiom` — **a bundle written from what its author declared**: the manifest, the GuiDef record or every file of the directory as canonical JSON text (`clausters_core::formats::bundle::write`). Both clients' `Bundle` keep only the declarations. C sizes and fills a buffer from a JSON request; wasm takes the request's JSON string and returns the answer's |
| `clausters_core_patch_compile` | `patch_compile` | the cord→bus pass, one bus per connected net. Reached from a page since the multitrack editor was ported: a logical aggregate draws as a directed patch, and a cord drawn there is compiled by this rather than by a second answer written in TypeScript |

## Native plugins

What a plugin is as data, its catalog and a plugin def's reference
(`clausters_core::graphs::plugin_catalog`). Each door is one JSON request and one JSON
answer in both bindings, the same documents: a client reads and searches a
catalog and builds a reference through these, so the vocabulary, the search
and the port rule are the core's.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_plugin_catalog` | `plugin_catalog` | `idiom` — C fills a buffer from a JSON request; wasm takes the request's JSON string and returns the answer's |
| `clausters_core_plugin_search` | `plugin_search` | `idiom` — the same |
| `clausters_core_plugin_reference` | `plugin_reference` | `idiom` — the same |
| `clausters_core_node_editor` | `node_editor` | `idiom` — the same |

## The document

One implementation of what an edit *means*, bound by every client rather than
re-derived per language. **The tree stays in Rust and only the intent and the
outcome cross**: a caller opens a document, applies intents to it, and asks for
the JSON when it actually wants the JSON.

That is not the shape this started with, and the change was forced by a
measurement rather than by taste. The first binding passed the whole document in
and took the whole new one back, on the reasoning that a handle would make every
accessor a tree has — and a tree has dozens — a call to design, bind and keep in
step. What that reasoning did not do was price "a serialization per edit": **205
ms** for one placement on a 10240-event multitrack (3.3 MB of JSON), against 6
ms on the 320-event one an example builds — linear in the whole document and
independent of the edit, so a destructive stroke touching fifty samples paid the
same as a clip drag.

The objection was to *accessor* handles, not to pointers, and this is not one:
it is the same three verbs the by-value binding had. What is preserved is the
property the decision was protecting — a client's document **is** the crate's
document rather than a parallel structure synchronizing with it — and it is
preserved more strictly than before, since there is now only one copy. A client
that wants the by-value convenience builds it in its own language out of open →
apply → snapshot → free, and pays the serialization where it asked for it.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_document_open` | `JsDocument.new` | `idiom` — a constructor where C mints a handle |
| `clausters_document_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_document_sequence_new` | `JsEventSequence.new` | `idiom` — C returns a handle; wasm wraps the sequence in an object |
| `clausters_document_sequence_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_document_sequence_call` | `JsEventSequence.call` | `idiom` — C fills a buffer size-then-fill; wasm returns the string |
| `clausters_apps_editing_open_notes` | `JsEditing.open_notes` | `idiom` — C takes the two handles and fills a buffer size-then-fill; wasm takes the sequence object and returns the string |
| `clausters_apps_editing_open_score` | `JsEditing.open_score` | `idiom` — C takes the two handles and fills a buffer size-then-fill; wasm takes the score object and returns the string. The score is the one the caller opened (`clausters_score_open`, `JsScore.new`), shared with the editor, so a script reads every edit through it |
| `clausters_apps_editing_open_score_over` | `JsEditing.open_score_over` | `idiom` — C takes the three handles and fills a buffer size-then-fill; wasm takes the score and the sequence objects and returns the string. The score is loaded with the sequence read, and an edit on its page is an edit of the sequence, in the order a roll over it records in |
| `clausters_document_multitrack_new` | `JsMultitrack.new` | `idiom` — C returns a handle; wasm wraps the multitrack in an object |
| `clausters_document_multitrack_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_document_multitrack_call` | `JsMultitrack.call` | `idiom` — C fills a buffer size-then-fill; wasm returns the string |
| `clausters_document_apply` | `JsDocument.apply` | |
| `clausters_document_resolve` | `JsDocument.resolve` | |
| `clausters_document_snapshot` | `JsDocument.snapshot` | the one call still the size of the document, and asked for rather than paid per edit |
| `clausters_document_version` | `JsDocument.version` | `idiom` — a getter |
| `clausters_document_inverse` | `JsDocument.inverse` | the edit that would put a node back, read before anything lands — what a caller recording its **own** entry needs |
| `clausters_document_coalesce_key` | `JsDocument.coalesce_key` | `idiom` — a free function in C, a static on the class in JS; it is the *multitrack's* sentence for "the same thing done the same way", so it lives with the document and not with the history. The Python client offers **both** spellings (`document_coalesce_key` and `Document.coalesce_key`, as it does for `inverse`), so a reader who learned one client's shape finds it in the other |
| `clausters_domain_coalesce_key` | `domain_coalesce_key` | the same sentence for **any** vocabulary the crate speaks — the multitrack, a curve, a span of samples, a timeline. Free in both, since a caller across either seam holds no structure to ask: a curve, a span of samples and a timeline live in the caller's own memory and only their *vocabulary* is the crate's. An unknown domain, or a payload not written in that one, answers nothing (`0` in C, `""` in JS) |
| `clausters_domain_edit` | `domain_edit` | applying a payload to a structure held **as its own state**, answering what it now is and the payload that puts it back — both in one call, since the inverse has to be read before the edit lands. The other half of the row above: the coalesce sentence and the inverse are one vocabulary's rule, and a client computing the second itself is what the first was given a door to prevent. Two domains answer nothing on purpose — the multitrack's tree (it needs a version and a grid, and has `clausters_document_apply`) and a span of samples (a borrowed view whose frames are in a buffer, never in a string) |
| `clausters_domain_edit_all` | `domain_edit_all` | the edits one gesture came to, applied **as one: all of them or none**, with the payload that puts back each that landed. The rule is the crate's so no handler spells it: an edit refused, or unreadable, refuses the whole gesture and hands the state back unchanged, and a gesture half applied is never left standing. The same two domains answer nothing |
| `clausters_document_format` | `document_format` | the document file format this build writes (the crate's `file::FORMAT`). Both clients keep the number as a literal, because a `DocumentFile` is plain data and writing one must not need a native load or an `await loadCore()` — so what keeps the two literals the crate's is a **test** in each client that asks this and compares. That check did not exist when joins moved the format to 2 and both clients went on stamping 1 onto files that could carry a source whose samples are spans of other sources |
| `clausters_core_timeline_new` | `JsTimelineOrder.new` | `idiom` — C returns a handle; wasm wraps the order in an object. **A timeline's items, kept by beat** (`clausters_core::timing::timeline::Order`), each under the id its client gave it, in the order a pass meets them; both clients' `Timeline` keep the items and hand the order here |
| `clausters_core_timeline_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_core_timeline_insert` | `JsTimelineOrder.insert` | |
| `clausters_core_timeline_remove` | `JsTimelineOrder.remove` | |
| `clausters_core_timeline_move` | `JsTimelineOrder.move_to` | |
| `clausters_core_timeline_clear` | `JsTimelineOrder.clear` | |
| `clausters_core_timeline_replace` | `JsTimelineOrder.replace` | `idiom` — C takes two pointer and length pairs; wasm two arrays |
| `clausters_core_timeline_quantize` | `JsTimelineOrder.quantize` | |
| `clausters_core_timeline_entries` | `JsTimelineOrder.entries` | `idiom` — C sizes then fills two buffers in one read, a lock held across it since a client edits from another thread; wasm returns the pairs interleaved |
| `clausters_core_timeline_first_unreached` | `JsTimelineOrder.first_unreached` | the entry rule: the first item a pass at a beat has not reached |
| `clausters_core_timeline_beat_of` | `JsTimelineOrder.beat_of` | `idiom` — C answers found and writes the beat; wasm returns it or `undefined` |
| `clausters_core_timeline_onset` | `JsTimelineOrder.onset` | `idiom` — the next onset's beat and ids: C sizes and fills, wasm returns `[beat, id, ...]` |
| `clausters_core_timeline_next_due` | `JsTimelineOrder.next_due` | `idiom` — what a pass meets next, its next onset or its loop's end, in seconds of the tree's axis: C answers the kind and writes two numbers, wasm returns them in an array |
| `clausters_core_timeline_wrap_origin` | `timeline_wrap_origin` | where a timeline's beat 0 falls after its pass wraps |
| `clausters_core_playhead_anchor` | `playhead_anchor` | the sample-clock value a pass's beat 0 maps to, the latency included: what both clients' `PlayheadSync` anchors the line by |
| `clausters_core_playhead_tail` | `playhead_tail` | where the line stands while the last item still sounds |
| `clausters_core_playhead_end` | `playhead_end` | `idiom` — whether a pass whose scan ran out has ended, and where it parks: C answers the verdict and writes two numbers, wasm returns them in an array |
| `clausters_document_value` | `document_value` | `idiom` — **a value of the document, read or written by the crate** (`clausters_document::value`): a fade, a content, a curve, a tempo, a meter, a span, a source or a document file, read **whole** (every field whose default is a value written out, so a client defaults nothing) or written with every default left out, or refused naming the field. Both clients' value classes keep their fields and hand the reading and the writing here. Answered by `clausters_apps::values`, which adds what an application's file carries beside the document (a multitrack file's dangling sources, its regions' and its tree's; its three views and where a pass over it ends, read whole or written; a sequence's file read from its bytes or written as them, and which of a document file's sequences its save writes as files, and where) and passes every other request on. C sizes and fills a buffer from a JSON request; wasm takes the request's JSON string and returns the answer's |
| `clausters_document_migrate` | `document_migrate` | a document file written in an older format, as this build writes it — the crate's `file::migrate` over the document file's JSON. Format 2 placed the multitrack in beats and 3 places it in seconds, so each client's `DocumentFile.read` calls this for an older file and every reader opens it through one migration. C sizes and fills a buffer where wasm returns the string |
| `clausters_view_not_an_edit` | `view_not_an_edit` | the `/gui_event` tags that are **screen state** rather than edits of the structure — what a view is looking at, and where the hand is. A client routes an event by its tag, answers these generically and lets nothing else near a domain; which tags they are was a literal list in each client's editor until this row existed, and a table that small is exactly the kind that drifts unread, since a tag missing from one client makes it *edit* with a gesture the other one merely looks at. What a client does with them stays the client's — screen state is each window's by the four-layer rule and the crate holds none of it. Read once and kept, never called per event: it answers a constant |
| `clausters_view_props` | `view_props` | the widget a **catalogue view** is, and what is on it: `"waveform"` is a `signal` drawn as a `trace` with the sample editor's three-gesture plan, `"bpf"` is a `curve` on the axis it is handed, `"pianoroll"` is `notes` with the pitch window fitted to them; a kind it does not draw, or facts that do not read, answer `{"error": reason}` naming the field, and both clients raise it. Each was assembled three times — once per client and once more in the standalone host — and the three agreed only because they were written to. One door with the kind named rather than one symbol per view, as `domain_edit` names its vocabulary, so a view the crate learns to draw needs no new symbol. The answer carries no `id`: which number a widget gets is the caller's, and nothing here knows it |
| `clausters_mixer_defs` | `mixer_defs` | the defs a multitrack of these widths is **played by** — the reader, the channel strip, and the clip, track and multitrack graphs that are that strip over readers, over clips and over tracks. One shape three times, which is why a clip's gain and a track's gain are both real and are different stages. Here rather than per client for the reason `multitrack_picture` is: two clients writing their own channel strips is two mixers, and the same multitrack would sound different in two places with nothing to point at. The lists come back in send order, because a graph naming one that has not been sent is a failure in another process at instantiation time. A width past stereo answers nothing on purpose — a downmix is a table, and which table is a decision |
| `clausters_mixer_ports` | `mixer_ports` | **the channel strip's ports** and what each is: its value domain (continuous, stepped, toggle), its unit, its range and its initial value, in the order a header shows them. Every port of the strip is a curve target, and what a curve of it may be (a toggle's only steps) and the range a control of it turns through are this table's, read by both clients rather than written in each |

**Size-then-fill needs two rules here**, because the surface mutates. A mutating
call commits **only when the bytes are written**, so a sizing pass changes
nothing and repeating one is harmless — which matters more now than it did, since
the tree is no longer the caller's to compare against. A **pure read caches**
between the pair instead: `snapshot` keeps what the sizing pass serialized and
the fill copies it out, so a document is serialized once per pair rather than
twice. Caching a mutating call that way would be wrong — the mutation would land
on the sizing pass, and a caller that sized and then gave up would have edited
without knowing.

The **history** crosses as a handle too, for its own reason: a bulk payload
*leaves* the pile for its spill store on purpose, so passing one by value would
carry every spilled span on every call, which is the cost spilling exists to
avoid. One handle is one editing context — the structures registered in it and
one ordered pile over them — so what a caller decides by choosing a handle is
what shares an undo order. `register` mints a structure's identity and every
call that names one takes it.

Three things the pile refuses to promise, and says so rather than pretending:
an act with **no inverse** is recorded with no `backward`, kept, marked, and
walked past in both directions with the walk naming it in `skipped`; deleting a
structure (`forget`) invalidates the entries that name it and **defers the
free**, since undoing a deletion has to be able to give the data back —
`released` is what says the last entry holding it has retired; and the **save
mark** (`mark_saved`, `dirty`, `saved_reachable`) is the pile's, because a save
is an event of the whole editing context.

`apply` is the multitrack's door alone, and takes the document handle: it is
the one state this surface can reach, and applying and recording are one call
because the inverse has to be read before the edit lands. Everything else —
a destructive write, and every domain that is not the multitrack — is applied
by the caller and recorded through `record`. `undo` and `redo` apply nothing and
take no document: they hand back the payloads with the structure each belongs
to, in the order they must be applied.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_history_new` | `JsHistory.new` | `idiom` — a constructor where C mints a handle |
| `clausters_history_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_history_register` | `JsHistory.register` | |
| `clausters_history_apply` | `JsHistory.apply` | |
| `clausters_history_record` | `JsHistory.record` | `idiom` — C returns 0/-1, wasm a boolean. One call carries the whole entry, legs and all: several legs are one transaction, and half of one is worse than none |
| `clausters_history_walk` | `JsHistory.walk` | one step of the pile, **routed**: the legs each structure has to apply, in order, and what only its owner can re-run. One door with the direction named rather than an `undo` and a `redo`, because what a caller was writing per client was two rules and not plumbing — which side of an entry a direction reads, and which legs a structure owns. Four callers wrote both (two editing clients and both document logs). The order kept is the order *within* a structure, since a caller applies through one vocabulary at a time |
| `clausters_history_can_undo` | `JsHistory.can_undo` | `idiom` — a getter |
| `clausters_history_can_redo` | `JsHistory.can_redo` | `idiom` — a getter |
| `clausters_history_undo_label` | `JsHistory.undo_label` | `idiom` — a getter returning a string, where C sizes and fills |
| `clausters_history_redo_label` | `JsHistory.redo_label` | `idiom` — as above |
| `clausters_history_len` | `JsHistory.len` | `idiom` — a getter |
| — | `JsHistory.is_empty` | `idiom` — `len == 0`, as `JsScheduler` and `JsRegistry` already spell it |
| `clausters_history_forget` | `JsHistory.forget` | the data behind a structure is gone; the answer says whether its memory may go now |
| `clausters_history_released` | `JsHistory.released` | `idiom` — C sizes and fills a JSON array, wasm returns one. Drains: each is reported once |
| `clausters_history_mark_saved` | `JsHistory.mark_saved` | |
| `clausters_history_dirty` | `JsHistory.dirty` | `idiom` — a getter |
| `clausters_history_saved_reachable` | `JsHistory.saved_reachable` | `idiom` — a getter |
| `clausters_history_clear` | `JsHistory.clear` | |

## The projections

What an editable structure owes its three endpoints, out of `clausters-editing`:
the props a host draws it with, the payloads an edit becomes, the operations
that make a server sound it. One implementation, so a page and a script send
the same props for the same structure — a projection written twice is how one
curve comes to be drawn two ways, and it is not a difference any compiler or
test sees.

**The rule and the projection are different layers and both are here.**
`clausters_core_curve_axis` above answers what a curve is *drawn against*;
`clausters_editing_points_props` assembles the whole payload a `bpf` widget is
set with, axis included. The rule stays in the core because it serves views
that are not projections (a clip's curve body); the assembly is a projection and
sits over it. Neither client's points editor calls either door any more: the
editor is the crate's application (`clausters_apps::points`), which calls the
projection itself, so both doors are kept for a caller drawing a curve of its
own.

| C ABI (`clausters-ffi`) | wasm (`clausters-core-web`) | Note |
|---|---|---|
| `clausters_editing_conversation_read` | `conversation_read` | `idiom` — **what one message from the host is**: a close, a history step, an edit made against a picture that is gone, or an edit to route. Takes the conversation's two integers and the event's *envelope* — never the payload, which crosses once through the intake — and hands back the turn and the two integers as they now stand. Pure, so a client keeps the pair and nothing else |
| `clausters_editing_conversation_answer` | `conversation_answer` | `idiom` — **what to answer the host with**: `silent`, `ack` or `push`. There is no success flag in it — applied, transformed and refused are one message, and a refusal is simply the previous value among the corrections |
| `clausters_editing_multitrack_names` | `multitrack_names` | `idiom` — what a multitrack calls its rows, its boxes and its **curves**, by the names the wire carries them under. The minting correction's half that is a fact about the multitrack: a host that made a track or split a box minted the *word* while the document minted the *id*. The curves are the other half of the same fact and were missing from it: an automation the **owner** made is one the host cannot have drawn, so a toggle asking a track for its gain curve changed nothing on screen until the next gesture that added a row happened to fire the correction |
| `clausters_editing_default_tempo` | `editing_default_tempo` | `idiom` — the tempo, in beats per second, a multitrack that states none is drawn at: what its ruler reads, and nothing it places; a plain function on both sides |
| `clausters_editing_runner_new` | `JsStepRunner.new` | `idiom` — C hands back an opaque pointer, wasm a class; **steps being carried out**: the one queue a playback's answers are walked through, whatever waits on the reply |
| `clausters_editing_runner_free` | `n/a` | wasm frees by `Drop` |
| `clausters_editing_runner_call` | `JsStepRunner.call` | `idiom` — **one verb of the runner**, as JSON: `push` steps for a server, what is `ready` to go out (the awaited message last, with what it awaits), a `reply` offered back, whether it is `idle`, and `retire` to drop what a walk given up on left unsent. **One door rather than one per verb**, as the editor's. A script blocks on the last message's reply and a page awaits it; both hand the reply back the same way. C sizes and fills a buffer where wasm returns the string |
| `clausters_editing_notes_playback_new` | `JsNotesPlayback.new` | `idiom` — C returns a handle; wasm wraps the playback in an object. It takes the transport, negative for one of its own, which its `open` verb or its first play takes from the id spaces and its `close` gives back — one playback per sequence, so two sequences sound together |
| `clausters_editing_notes_playback_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_editing_notes_playback_call` | `JsNotesPlayback.call` | `idiom` — the notes editor's playback, every verb as steps over the sequence handed in; C fills a buffer size-then-fill, running on a copy so the sizing pass changes nothing, and wasm returns the string |
| `clausters_editing_intake` | `editing_intake` | `idiom` — **what a gesture means**, in a structure's own vocabulary: a tag and a flat list of values become the payloads an edit is. One door over all four domains (`points`, `samples`, `events`, `multitrack`), because a host reports every gesture the same way — and because a fifth vocabulary then has nowhere to grow. Both take the domain, the tag and one JSON request; C sizes and fills a buffer where wasm returns the string |
| `clausters_editing_moot` | `editing_moot` | `idiom` — **which reports waiting in a client's queue are moot**: a value of a parameter is, when a newer one waits behind it with no act of that parameter between, and an act never is. The host's applications leave out the same ones by the same rule, so a handler slower than the hand is given the newest value whichever end it is on. Both take the queue as JSON; C sizes and fills a buffer where wasm returns the string |
| `clausters_editing_event_curves` | `editing_event_curves` | `idiom` — **a played event's curves, as the values a client sends**: the `/node_set`s of every instant of one window, for the notes that sound and the channels' curves over them. An event a client plays has no lane to read its curves on the server, so the client sets the controls they drive, and what each value is — a note's own curve over a channel's, a bend adding the two onto the note's frequency, a channel's curve glided as the lane's reader glides it — is this one function's rather than each client's. A curve reaches a note from its start to its off, the last instant a client knows the node is there. Stateless: a channel's glide goes out in the answer and comes back in the next request. Both take the request as JSON; C sizes and fills a buffer where wasm returns the string |
| `clausters_editing_multitrack_props` | `multitrack_props` | `idiom` — a multitrack as the props its widget is drawn with: the rows, the boxes, the automations over both, their break-points, which are hidden and which boxes loop. Both take the multitrack and the source table as JSON; C sizes and fills a buffer where wasm returns the string. It takes **the same source table the instance plan does** rather than a second one shaped for drawing — what a box is drawn from and what it is played from are the same samples |
| `clausters_editing_points_props` | `points_props` | `idiom` — the props a break-point curve is drawn with. C sizes and fills a JSON buffer and takes the kept axis as a flag plus two `f64`s; wasm returns the JSON string and takes the kept axis as optional arguments — the same split `clausters_core_curve_axis` makes, and for the same reason |

## The applications

What an editor opens and what it answers, out of `clausters-apps`. A projection
is a function of one structure; an application is what puts a structure beside
the controls that act on it — the window, and the props every widget of it is
corrected with. Each client composed that window for itself and the standalone
host composed a third, so one editor looked three ways.

| C ABI (`clausters-ffi`) | wasm (`clausters-core-web`) | Note |
|---|---|---|
| `clausters_apps_editing_new` | `JsEditing.new` | `idiom` — **an editing context**: one undo order over every editor opened in it. No application holds a history of its own; one opened alone is a context of one. It carries no transport bound: a step hands a take's writes back as payloads, and the member turns them into steps with the bound of the server the take is on |
| `clausters_apps_editing_free` | `n/a` | wasm frees by `Drop`; freeing a context frees the editors opened in it |
| `clausters_apps_editing_call` | `JsEditing.call` | `idiom` — **one verb of the context**, as JSON: open a multitrack or an audio editor under a key and answer its member and structure (a second member with the same key is the same structure, and a client names that structure's widgets by it), take in an `external` structure the crate does not apply, read and record a member's `event`, `step` the history, `record` an external member's entry, limit the `bytes` of takes only the history holds, reach a `member`'s own verbs, and read the `state`. A turn and a step answer the takes nothing reaches any more as `freed`, under the member whose server they are on. **C runs a verb once** across its sizing and filling calls, keeping the answer between them, because a history is not copied for a sizing pass the way an editor is; wasm returns the string |

The context also answers `invalidate` through that same JSON door: it forgets one server incarnation without freeing its reused ids. `openAudio` accepts `server: {connection, generation}`, and audio history effects include `file: {id, display, channels, frames, rate, preview}`, so a step updates the edited object's playback even when another file is viewed. These extend the existing JSON payload; C and wasm still call the same Rust implementation. Retaining sources, releasing them and the clipboard's exchange are the application's, in process: the GUI host's application holds the editor and calls them typed, so the door carries no verb for them and neither client keeps a table of service handles.

| `clausters_apps_samples_measures` | `samples_measures` | a **visual layer stack, checked**: names or objects (`draw`, `visible`, `solo`, `alpha`, `y`), returned in canonical array form, or the reason it is refused. The existing door also checks that different domains do not claim one axis. A stack is written by hand, so a typo is a layer that quietly does not appear. C sizes and fills a buffer where wasm returns the string |

The audio member's existing JSON call door also carries `layer` (active edit
body), and `window` accepts a caller-named `pane` id. These use the same
correction/Outcome path as visual `layers`; no binary symbol is added.

Audio `binding` also answers a stable instance-local file `id`, distinct from
its `display` buffer, and a view-binding `generation`. File-list entries and
`focus_file`/`close_file` use the object id; their public client methods still
accept file-list indices. Both clients use the id for playback association.
The existing `playing` JSON verb accepts the playback's `file` and `meters`
and answers corrections for the playhead, file mark and meter shape. No C
signature or wasm export changes.


## OSC

Every byte of OSC either client writes or reads is the core's: the encoder,
the one decoder (`clausters_core::wire::osc::decode_packet`, the door every reader
of the wire goes through), a bundle of packets already encoded and an OSC
score file (`clausters_core::wire::osc::score`). What each client keeps is its
language's half -- which OSC type a value of its own is sent as -- and the
shape its arguments cross in: tagged pairs as JS values in wasm, and in C a
**typed flat buffer**, the tags one ASCII letter each and the values packed
little-endian at their OSC widths, which one call of the language's own
packer writes and reads (`clausters.base._osclib` over `struct`).

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_osc_encode_message` | `osc_encode_message` | `idiom` — C takes the address and the arguments as typed flat data and sizes and fills a buffer; wasm takes `[tag, value]` pairs and returns the bytes |
| `clausters_core_osc_decode_packet` | `osc_decode_packet_timed` | `idiom` — every message of a packet with the time of the bundle that held it (`clausters_core::wire::osc::timed_messages`, the rule both clients' responders read): C answers it in the typed flat form, `NaN` for no time, and wasm as `{addr, args, time}` objects. A boolean is itself, a timetag Unix seconds, and an array or a type this wire never carries (infinitum, a char, a color, a MIDI message) is one nil |
| — | `osc_decode_packet` | `n/a` — the page's untimed read; C has the one timed door, and a reader that wants no time drops it |
| `clausters_core_osc_encode_bundle` | `osc_encode_score_bundle_of` | `idiom` — a bundle of packets already encoded, framed as they are (`clausters_core::wire::osc::bundle_of`). C takes any timetag's 64 bits, which the Python client packs through `clausters_core_unix_to_ntp`, `clausters_core_ntp_timetag` or as the immediate tag, and bundles every packet it sends that way; JavaScript has no `u64`, and the page's one bundle of packets it already holds is the score carrier's wrapping of a raw packet, at a score's time |
| — | `osc_encode_bundle` | `n/a` — the page's bundles are of messages, in one crossing: this one at a wall-clock instant, the next two at the immediate tag and at a score's time; C bundles the packets the Python client encoded (`clausters_core_osc_encode_bundle`) |
| — | `osc_encode_immediate_bundle` | `n/a` — as above |
| — | `osc_encode_score_bundle` | `n/a` — as above; the NRT score's epoch (seconds from the render's start) |
| `clausters_core_osc_score` | `osc_score` | an OSC score file of bundles already encoded, each after its byte count, in the order of their times (`clausters_core::wire::osc::score::frame`). C sizes and fills a buffer; wasm returns the bytes |

## The server's replies

What the server answers about its resources -- a node's record, the node
tree, a def's control surface, a UGen kind, the buffer list -- is read once,
by `clausters_core::wire::replies`, which the GUI host calls typed and both clients
reach through one JSON door: the reply's kind and its arguments in, the
record out. The records each client keeps (`defs/info.py`, `defs/info.ts`)
are built over that answer. A number JSON cannot write crosses as its
JavaScript spelling (`"NaN"`, `"Infinity"`, `"-Infinity"`), both ways.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_reply_read` | `reply_read` | `idiom` — C sizes and fills a buffer from a JSON request; wasm takes the request's JSON string and returns the answer's |

## The configuration file

Where the user's configuration file is -- `$CLAUSTERS_CONFIG`, else
`clausters/config.toml` in the platform's configuration folder -- is the
core's rule (`clausters_core::formats::config::user_config_path`, over
`clausters_core::platform::folders`), which the server and the GUI host follow; the
Python client asks it rather than knowing the platforms itself.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_config_user_path` | — | `n/a` — a page reads no configuration file; C sizes and fills the path's bytes, `0` when the platform names no configuration folder |

## A theme's file

A theme of the GUI host is a file both clients and the host read by one parser,
`clausters_core::formats::theme`.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_theme_file` | `theme_file` | `idiom` — `{"parse": text}` answers the theme and `{"text": theme}` its file's text. C sizes and fills a buffer from a JSON request; wasm takes the request's JSON string and returns the answer's |

## The project

Which folder is the project of a program, what its file says and where the
nearest `clausters.toml` is are `clausters_core::formats::project`, which the
server, the GUI host and the code editor call. A native client asks it whole. A
page's own thread cannot wait for its storage, so its client is told which files
to read and what they mean, and reads them.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_project` | — | `idiom` — C finds, makes and reads a project by one JSON request, on the disk |
| — | `project_candidates` | `idiom` — the paths a project is looked for at, the nearest first; C's `find` walks them itself |
| — | `project_text` | `idiom` — the text of a new project's file; C's `create` writes it itself |
| — | `project_problem` | `idiom` — what is wrong with a project's file that was read; C's `find` says it |

## Notation

The engraver used to be the one part of the core a browser could not have, and
the reason was packaging rather than design: `libverovio` is C++ and nothing
here built it for wasm. That changed on 2026-08-21. The pinned sources are now
compiled twice — natively by `third_party/build-verovio.sh` and by Emscripten
through `third_party/build-verovio-wasm.sh`, **with the same importer options** —
and the score model moved into `clausters_notation` over an `Engraver`
port, so both clients run one state machine over one engraver
(`docs/decisions.md`).

What that leaves in this table is a shape difference and nothing else: C hands
out an opaque handle and takes it back to every call, and wasm has a class.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_svg_to_display_list` | `svg_to_display_list` | |
| `clausters_core_voice_to_mei` | `voice_to_mei` | |
| `clausters_core_voice_to_sheet` | `voice_to_sheet` | `idiom` — the envelope-versus-throw difference below. The bridge from the v1 wire form to the model: the reduction to slots stays in each client, because it reads client-native types, and everything above the slot is one implementation |
| `clausters_core_sheet_apply` | `sheet_apply` | `idiom` — C answers in an envelope (`{"ok": …}` / `{"error": …}`), wasm throws. Same behaviour, and a refusal keeps its reason either way. **One symbol for every operation there will ever be**: the verb is inside the payload, so the table below cannot see the verbs — that is what `clausters_core_sheet_ops` is contrasted against |
| `clausters_core_sheet_to_mei` | `sheet_to_mei` | `idiom` — the same envelope-versus-throw difference |
| `clausters_core_sheet_ops` | `sheet_ops` | the operation catalog. **The verbs it lists are not symbols and are not in this table**: each client offers one helper per catalog entry, named in that language's spelling — `set_meter` is `setMeter`, and `delete` is `del`, since it is a reserved word in JavaScript. Casing is idiom; the one renamed verb is written into each client's own contrast test so a *missing* verb still fails. the operation catalog. It exists **because** this table is blind to a data-carried verb: each client is read against this list, so an operation that reaches only one of them fails a test there instead of drifting |
| `clausters_core_mei_to_sheet` | `mei_to_sheet` | `idiom` — the same envelope-versus-throw difference. The **other** return path: `sheet_perform` turns a model into sound, this turns a *document* into a model, which is what a score opened from typed text needs before any verb can touch it. One input format rather than four, because the engraver normalizes whatever it loaded to MEI |
| `clausters_core_sheet_perform` | `sheet_perform` | `idiom` — the same envelope-versus-throw difference. The path back out of the score: what the symbols *mean*, read into sounding notes. Each note carries **two lengths** (`dur` written, `sustain` heard) and the `staff`/`voice` it came from, which is what a caller binds an instrument to — the notation does not say what plays it |
| `clausters_core_sheet_render_events` | `sheet_render_events` | `idiom` — the same envelope-versus-throw difference. A sheet as the sequence that plays it, one way: events with their notation keys, a channel to a voice, the dynamics as lanes, and the `notation` section. |
| `clausters_core_sheet_read_events` | `sheet_read_events` | `idiom` — the same envelope-versus-throw difference. The way back: a sequence read into a sheet, with which item each event became. What the events do not say is decided by the transcription that crosses with them as data — its fields are not symbols, and every one left out keeps its default |
| `clausters_core_item_id` | `item_id` | which **model item** an engraved element belongs to: `n7`, `n7-2` (a pare split across a barline) and `n7-p1` (one pitch of a chord) are all item 7. It is the step between a page's selection and a model verb, and it is a symbol rather than a line of each client because the answer is the emitter's — a client spelling it out again would disagree the first time the emitter spelled a split differently. `-1` where the element was not written from a model |
| `clausters_core_interpretation` | `interpretation` | the default reading, and **the parity surface for it**. Its fields are not symbols and are not in this table: they ride inside the payload `sheet_perform` takes, so nothing structural notices if one client's idea of `mf` drifts from the other's. Both clients are read against this value instead. It is also why neither writes those numbers down — a client with its own copy of the dynamics table plays the same score at a different amplitude |
| — | `engrave_options` | `idiom` — the engraver's options JSON. A native caller builds it from `EngraveOptions` inside `clausters-verovio`, which is where its resource path also lives; a page has no such struct and calls the core's builder directly, so both configure verovio identically |
| `clausters_score_open` | `JsScore.new` | `idiom` — a constructor where C mints a handle. The engraver is built by the binding either way: natively from a resource path, in a page from the loaded module |
| `clausters_score_free` | — | `n/a` — wasm frees by `Drop` |
| `clausters_score_display_list` | `JsScore.display_list` | |
| `clausters_score_mei` | `JsScore.mei` | |
| `clausters_score_transpose` | `JsScore.transpose` | |
| `clausters_score_transpose_to` | `JsScore.transpose_to` | the absolute form, and the one an edit travels in: `transpose` is verovio's relative call and stays for a caller that has the delta |
| `clausters_score_edit` | `JsScore.edit` | |
| `clausters_score_apply` | `JsScore.apply` | the **edit path**: one model operation as one edit. It is not the engraver's editor, because there is one implementation of what an edit to a score means and it is the vocabulary both clients already bind — a standalone host holding a sheet performs the same operation through the same code |
| `clausters_score_sheet` | `JsScore.sheet` | `idiom` — the envelope-versus-throw difference. The open document as the model, or a refusal when it could not be read into one, which is a state rather than a failure: the page still draws and still plays |
| `clausters_score_load` | `JsScore.load` | the door for an owner that keeps the order **somewhere else**: a client whose editing context holds one history over several structures records a score's edit as the MEI it produced and puts a previous one back through here, which is the same absolute, idempotent shape every other editable structure has, and the only history a score has |

**The engraver itself is not in this table and cannot be**: it is not a core
symbol but a C++ library, reached through `tools/c_wrapper.h` in a process and
through `cwrap` over the same exports in a page. What holds *those* two together
is not this file but the pin: one commit, one set of build options, and
`clients/web/tests/notation-parity.test.ts`, which engraves the Python client's
fixtures in the browser stack and compares the drawing primitive by primitive.

## A MIDI message

A MIDI 1.0 channel-voice message is taken apart once,
`clausters_core::wire::midi::Message::parse`: the reader the server's live input,
its plugins, the MPE decoder and the MIDI files share, and the one both
clients' responders and their sequences read a message with. It crosses as
four integers (`Message::flat`): the kind, the channel and the data.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_midi_parse` | `midi_parse` | `idiom` — C writes the four into a caller's `i32[4]` and answers whether there was a message; wasm (`midiParse` in JavaScript) returns them as an array, empty for none |

## MIDI files

The one section whose C counterpart is **not in `clausters-ffi`**: the MIDI file
writers live in `clausters-midi`, a cdylib of its own with its own ABI counter,
because the Python client loads them separately and because half that crate
(`live`, a virtual OS port over midir) has no business inside the core's door.
The left column is therefore empty on both rows and the C symbols are named here
instead: `clausters_midi_write_smf`, `clausters_midi_write_smf_tempo`,
`clausters_midi_write_clip`, `clausters_midi_write_clip_ump`,
`clausters_midi_read_smf` and `clausters_midi_read_clip`, argument for
argument the same call.

What a page needs is exactly the half that is pure Rust. It has no virtual port
to open — Web MIDI hands out the ports that already exist and lets a page create
none — but it does have a score to write, so `MidiServer` over an NRT interface
accumulates `(beat, message)` and writes the file in the tab. The alternative was
a TypeScript SMF writer, which is a second implementation of a byte format, and
the whole point of a shared core is not having one.

The outgoing half of **MPE** crosses the same way and for the same reason: which
member channel a note of a zone goes on, and the bytes a zone and a note's
expression are written as, are rules, and a `MidiServer` that is a zone has to
put the same pattern on the same channels from a page and from a script.

| C ABI (`clausters-ffi`) | wasm (`clausters-core-web`) | Note |
|---|---|---|
| — | `midi_write_smf` | `idiom` — `clausters-midi`'s `clausters_midi_write_smf`, not `clausters-ffi`'s, so this table's left column cannot name it. Same flat arguments (n ticks, 3n bytes, ppq); C returns a malloc'd buffer freed by `clausters_midi_free`, wasm returns the bytes and JS sees it as `midiWriteSmf` |
| — | `midi_write_clip` | `idiom` — `clausters_midi_write_clip` on the same terms, `midiWriteClip` in JS |
| — | `midi_write_smf_tempo` | `idiom` — `clausters_midi_write_smf_tempo`: the writer with the file's tempo marks, as two flat arrays (ticks, microseconds per quarter), and its markers and meters as JSON (`[tick, "text"]` and `[tick, count, unit]`, which C takes as bytes and a length and wasm as a string); `midiWriteSmfTempo` in JS |
| — | `midi_read_smf` | `idiom` — `clausters_midi_read_smf`: a file read back as JSON, which C hands over in a malloc'd buffer and wasm as a string; `midiReadSmf` in JS |
| — | `midi_write_clip_ump` | `idiom` — `clausters_midi_write_clip_ump`: a MIDI 2.0 clip from UMP packets, flat as ticks, sizes and words; `midiWriteClipUmp` in JS |
| — | `midi_read_clip` | `idiom` — `clausters_midi_read_clip`: a clip read back as JSON, on the terms of the row above's reader; `midiReadClip` in JS |
| — | `mpe_zone_messages` | `idiom` — `clausters-midi`'s `clausters_mpe_zone_messages`: the messages that declare a zone. C fills a caller's buffer and returns the byte count; wasm returns the bytes, flat, three per message; `mpeZoneMessages` in JS |
| — | `mpe_expression_messages` | `idiom` — `clausters_mpe_expression_messages`: a note's bend, pressure and timbre ahead of its note-on, on the terms of the row above. C spells a dimension the note does not state as a negative number, wasm as an absent argument; `mpeExpressionMessages` in JS |
| — | `JsMpeAssigner.new` | `idiom` — `clausters_mpe_assigner_new`: which member channel an outgoing note goes on. C hands back a pointer freed by `clausters_mpe_assigner_free`; wasm wraps the assigner in an object (`MpeAssigner` in JS) and frees it by `Drop` |
| — | `JsMpeAssigner.note_on` | `idiom` — `clausters_mpe_assigner_note_on`: C answers a negative number for a zone of no members, wasm `undefined` |
| — | `JsMpeAssigner.note_off` | `clausters_mpe_assigner_note_off` |
| — | — | `clausters_mpe_decoder_*` and `clausters_mpe_bend_message` are bound by neither client: the decoder reads an MPE stream *coming in*, which is the server's and the host's work, and the bend is one of the three messages `mpe_expression_messages` already writes |

## The shared-memory segment

A peer maps the segment in its own language — that part is the language's — and
then needs to know where everything is. These are the numbers and the small
parts of *logic* it would otherwise transcribe, which is how one binding came
to declare 1024 control buses against a server that had had 16 384 for months:
wrong, unused, and invisible to every test.

Nothing here reaches wasm, and the reason is the same for every row: **a browser
cannot map a file**. A page has no segment to attach to, so it keeps talking OSC
over the WebSocket carrier and fetching what it needs to draw — the same split
every bulk path already has, recorded in `docs/ipc.md`.

| C ABI | wasm | Note |
|---|---|---|
| `clausters_core_shm_abi_version` | — | `n/a` — the segment layout version; a page has no segment to check it against |
| `clausters_core_shm_shape` | — | `n/a` — every count and byte offset in one call, so a binding stops carrying half the layout |
| `clausters_core_shm_segment_size` | — | `n/a` — how big a segment with these counts is, for a peer sizing a file to create one |
| `clausters_core_shm_init` | — | `n/a` — writes a fresh header, for a peer that **creates** a segment rather than attaching; the editor's arrangement makes that ordinary, since whoever owns the samples owns the segment |
| `clausters_core_shm_buffer_info` | — | `n/a` — the buffer directory's row, read under its seqlock |
| `clausters_core_shm_region_suffix` | — | `n/a` — the name a buffer's region file carries; three processes name that file |
| `clausters_core_shm_push` | — | `n/a` — the command ring's framing (length, peer tag, padding) |
| `clausters_core_shm_pop` | — | `n/a` — the same, inbound, including the resync a malformed frame forces |

## Transport and versioning

| C ABI | wasm | Note |
|---|---|---|
| `clausters_ws_connect` | — | `n/a` — the browser provides WebSocket; this exists so a browser-less binding does not re-implement the framing per language |
| `clausters_ws_send` | — | `n/a` — as above |
| `clausters_ws_recv` | — | `n/a` — as above |
| `clausters_ws_close` | — | `n/a` — as above |
| `clausters_ws_last_error` | — | `n/a` — as above |
| `clausters_core_abi_version` | — | `n/a` — the cdylib is loaded by a client built separately, so it answers a version handshake (`CORE_ABI_VERSION`); the wasm module ships inside the npm package and is rebuilt with it, so there are never two versions to reconcile |


### What each core ABI version changed

`CORE_ABI_VERSION` is refused on mismatch rather than negotiated, so what each
number means is written down, version by version, in
[`docs/core-abi-versions.md`](core-abi-versions.md); a change that bumps the
counter adds its entry there in the same commit.


## The client surface: one capability, two shapes

The tables above are the core's doors. This section is the other half of the
same rule, one level up: **the two clients have one surface**, and where a
language needs a different *shape* for the same capability, the difference is
written here as `idiom` rather than discovered by reading both. A difference of
*capability* is not idiom; it is a gap, and goes in a plan.

The shapes repeat, so they are grouped by cause.

**A mapping read with an operator in Python is read with methods in
TypeScript**, which has no indexing operator for an object:

- an event of a sequence (`SeqEvent`): Python `event["midinote"]`,
  `event["midinote"] = 62`, `"midinote" in event` and iterating its keys;
  TypeScript `event.get("midinote")`, `event.set("midinote", 62)`,
  `event.has("midinote")` and `event.keys()`;
- a live collection (`seq.events`, `seq.automation`, an event's
  `automation`): Python `collection[i]`; TypeScript `collection.item(i)`.
  Both iterate, both answer `len(...)` / `.length`.

**A `with` block is a callback**: Python `with seq.history("humanize"): ...`;
TypeScript `seq.history.entry("humanize", () => ...)`, the shape
`session.use(...)` already has for `with session:`.

**What asks the engine or the host is asynchronous in TypeScript**, so a
Python property that reads becomes a method, a property that writes becomes a
`set…` method, and a verb that sends answers a promise:

- the transport (`Transport`): Python `t.playing`, `t.end`, `t.end = 4`,
  `t.span = (0, 2)`; TypeScript `await t.playing()`, `await t.end()`,
  `await t.setEnd(4)`, `await t.setSpan([0, 2])`. `t.span` and `t.looping`
  read local state and stay properties in both;
- what the hand marked (`Marking`, the mixin `NotesEditor` and
  `MultitrackEditor` take, and the same three words on `AudioEditor`):
  Python `editor.selected`, `editor.select(marked)`, `editor.unselect()`;
  TypeScript `await editor.selected()`, `await editor.select(marked)`,
  `await editor.unselect()`;
- the roll and the score editor (`NotesEditor`, `ScoreEditor`), handlers of
  applications the GUI host holds, where every read and every verb that edits
  is a call through the host's application door: Python `editor.grid = 1.0`,
  `editor.value = (1, 8)`, `editor.end`, `editor.end = "contents"`,
  `editor.articulation("stacc")`; TypeScript `await editor.setGrid(1)`,
  `await editor.setValue([1, 8])`, `await editor.end()`,
  `await editor.setEnd("contents")`, `await editor.articulation("stacc")`. A window's verb by name (`split`,
  `select_left`), a hand and a key answer once the window has taken them:
  Python returns then, TypeScript resolves a promise. While a window has it,
  a Python `EventSequence` or `Score` reads the window's at each read, and a
  TypeScript one answers from a copy the page holds, brought to the window's
  after each change;
- the audio editor (`AudioEditor`), the handler of an application the GUI
  host holds, where every read is a call through the host's application
  door: Python `editor.file`, `editor.files`, `editor.parts`,
  `editor.dirty`, `editor.cursor`, `editor.sample_rate`, `editor.can_undo`
  and the history's labels, `editor.actions`, `editor.envelope`,
  `editor.folded`, `editor.layers` and `editor.layer`; TypeScript the same
  names as methods that resolve (`await editor.file()`), with the two that
  are also written, `layers` and `layer`, set by `setLayers` and
  `setLayer`. Its transport (`AudioTransport`) reads `span` and `looping`
  from the application, so in TypeScript they are methods too
  (`await t.span()`, `await t.looping()`), beside `setSpan`; and its
  `undo`, `redo`, `save` and every verb that edits answer a promise;
- playing a def, a bare expression or a buffer: Python `play(def)` answers
  the node once the server has the def; TypeScript answers a promise of it;
- playing a sequence: Python `play(seq)` and `seq.play()` answer the
  `Transport`; TypeScript answers a promise of it;
- the default session's server: Python `main.server_or_boot()`; TypeScript
  `await main.serverOrBoot()`.

The multitrack handlers hold the one multitrack they were opened over. When
the window lets it go for another multitrack, Python hears it through the host
(`/gui_app_released` calls the handler the host registered for the window) and
the web handler through its own message listener, beside `/gui_app_changed`:
the same message, read where each client reads the window's news. Both settle
the multitrack from the snapshot, as a close does, and keep that snapshot by
the multitrack for a later open. These are JSON payloads on the host's doors,
with no new C/wasm symbol or ABI counter change.

**A server's address is what the platform reaches it with**: Python
`Session.live(port=57110)`, a port on the network; TypeScript
`Session.live("ws://127.0.0.1:57120")` in a page or under node, and in a
page's worker `Session.live(port)`, the `MessagePort` of a link the page made
to its engine (`engine.link()`). The verb is the same; where Python boots a
server when none answers, a page and a worker only attach. A worker has no
counterpart in Python, whose same separation is a script in a process of its
own. The GUI host is named the same way: Python `session.gui(port=57210)`;
TypeScript, in a worker, `session.gui({ port })`, the port of a link the page
made to its host (`host.link()`). With no address, Python reads its
configuration file and a worker the links its starter left at
`Symbol.for("clausters.links")`, so `Session.live()` and `session.gui()` are
the same line in both.

**Options are one object in TypeScript**, as everywhere in that client:
Python `seq.play(at, server)`; TypeScript `seq.play({ at, server })`. A
constructor whose every argument has a default takes one too: Python
`Automation(target, points)` and `Server(share=share)`; TypeScript
`new Automation({ target, points })` and `new Server({ share })`. Where the
Python arguments are positional with nothing after them, so are the
TypeScript ones, and an argument left out before a given one is
`undefined`: Python `pattern.play(clock, server, quant)` and
`pattern.play(server=midi)`; TypeScript `pattern.play(clock, server, quant)`
and `pattern.play(undefined, midi)`, the arguments of `Routine.play` with the
server between them, in both.

**What a module exports is the same list in both clients**
(`clients/web/tests/names.test.ts`, against the Python modules' `__all__`),
and every difference is one of these shapes, listed name by name in
`clients/docs/names.toml`:

- **what only a platform has is a module of its own**: `clausters/page` (the
  engine and the GUI host in the tab and the links to them, `loadCore`, the
  OSC codec, the tickers that wake a clock in a tab, `requestMidiPorts`,
  `setEngraverUrl`, the bundle mount and its elements, `opfs`), beside the
  Python client's `clausters.ipc`, `clausters.launch` and
  `clausters.config`; and inside a shared module, the transports and errors
  only a native process has (`OscUdpInterface`, `OscTcpInterface`,
  `OscEmbedInterface`, `OscShmInterface`, `NetAddr`, `LibraryError`, `SegmentError`,
  `CommandRingFull`);
- **a record of a reply is a type in TypeScript, and its line a function**:
  Python's `NodeInfo`, `BufferInfo`, `DefInfo`, `ControlInfo`, `UgenInfo`,
  `NodeMap`, `ServerInfo`, `ServerStatus`, `MidiBinding`, `WidgetInfo` and
  `Load` are dataclasses that print themselves; TypeScript's are interfaces
  over the reply's fields, so the line is `formatNodeInfo(info)` and its
  siblings, and `Load.name` is `loadName(load)`. The text is the same
  (`clients/web/tests/info-vectors.json`). The same holds for the other
  Python classes TypeScript writes as types: `ServerOptions`, `Destination`,
  `IdShare`, `Timebase`, `TakeShape`, `TapWindow`, and `OscInterface`, the
  base class every carrier is, which is the type `Connection`;
- **a generated wasm class grows no method**: Python `tempo_map.env(...)` and
  `tempo_map.segments()`; TypeScript `tempoEnv(map, ...)` and
  `tempoSegments(map)`;
- **an operator is a method, and one with the constant on the left a
  function**: Python `1.0 - mag` and `0.5 * sig`; TypeScript
  `pvOp("sub", 1.0, mag)` (`clausters/defs/pv_expr`) and `mul(0.5, sig)`
  (`add`, `sub`, `mul`, `div` in `clausters/defs/ugens`);
- **`isinstance` against a union is a guard**: Python
  `isinstance(x, Expr)`; TypeScript `isExpr(x)`, since `Expr` is the union of
  the two families' expressions there;
- **a keyword of the language takes the other's spelling**: Python
  `notation.delete(...)`; TypeScript `notation.del(...)`;
- **a carrier opens with `open`**: Python
  `OscWsInterface(host, port, path)`; TypeScript
  `await OscWsInterface.open(url)`;
- **a window in a page is placed by the page**: an `edit`, an editor's
  `open` or a GuiDef's `open` takes a `stage` in TypeScript, the element the
  window's canvas takes the box of, and without one the host gives the
  window a canvas of its own. A desktop places a native window, so the
  Python call has no such argument, and an example that lays its windows out
  in the page names the `stage` where its twin names nothing;
- **a file is written asynchronously**: Python
  `peaks_cache_file(samples, path)`; TypeScript
  `await peaksCacheFile(samples, path, { baseBucket, channels })`, and the
  same for `samples_to_file`, `spectrogram_cache_file` and the three that
  rewrite a peak cache. In a page the file is the page's storage, which the
  host reads a widget's `path` or `cache` from first.

A name a module shares with the package's other modules and not with a
program begins with an underscore in both (`_render_to_file` and
`_renderScore`, `_open_patch_view` and `_openPatchView`), and the check
skips it.


The existing editing JSON door also carries audio gain curves: `envelope`
reads seconds-based quads, `show_envelope` selects the curve body and
shows its panel, and
`setautomation` / `apply_envelope` run through `Editing::act` to record the
same undo order as host gestures. `in_hand` reads the process whose panel is
shown, its list of effects and whether it is heard; `set_processes`,
`save_preset`, `load_preset`, `hear_process`, `apply`, `reset_process` and
`cancel_process` act on it. The window request accepts the caller-owned
`envelope` widget id beside `widget` and `pane`. These are JSON payloads over
the existing door; no C or wasm symbol or ABI counter changes.
