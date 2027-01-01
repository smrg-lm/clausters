# The verbs, and the client API each one is

A verb is what a window answers — a menu entry, a key, a tool all name one —
and the verbs are written once, in `crates/clausters-editing/src/verbs.rs`:
each one's name, its default keys and its words. A menu is a view over them
and so is a key; **neither is the functionality**. Every verb an application
answers is also something a client's handler can do, and in both clients the
same way: **`editor.verb(name)`** asks the host for any verb of the table on
the editor's window (`/gui_verb`, through the same dispatch a key and a tool
end in), and a **named member** says it with a name and arguments of its
own — `editor.split()`, `editor.write("C")`. The named members are the
UGen builders of this layer: one line each over the one door, so the logic
stays in the host and the table, and a verb added there is reachable through
`verb` before anyone writes a member for it. This file is where the named
members are written down.

It is what `docs/gui-props.md` is for the widget props: it does not require
every verb to have a client API yet — it requires that every verb's state be
**decided**, and that the two clients agree. `clients/python/tests/test_verbs.py`
reads the three surfaces and fails when one of them differs from a row:

- **the verb table** is read statically from `verbs.rs`, scope by scope, and the
  rows here are exactly its rows — a verb added there and not here fails;
- **the Python client** is read by importing it: each member a row names exists
  on that class;
- **the web client** is read statically from `clients/web/src`: each member
  exists in that class's file, spelled as the Python one in camelCase.

## How to read a row

The two client columns name the members a handler calls for the verb —
`Class.member`, several when the verb belongs to several editors — or `—`.
The verdict is one of three:

- **`api`** — both clients have it, under the names given. A note says how,
  when the member is not simply the verb (a property set, an argument).
- **`n/a`** — nothing for a client to call, with the reason.
- **`gap`** — no named member yet, in either client: the verb is still
  reachable through `editor.verb`, and a member is work waiting in both clients
  at once. None today. A row is never half a gap: one client having a member
  the other lacks is the divergence the test fails on.

| scope | verb | Python | web | verdict |
|---|---|---|---|---|
| `window` | `undo` | `Editor.undo` | `Editor.undo` | **api** |
| `window` | `redo` | `Editor.redo` | `Editor.redo` | **api** |
| `window` | `go_to_state` | `Editor.go_to_state` | `Editor.goToState` | **api** — `go_to_state(n)`, the verb `go_to_state:<n>`: the state after `n` entries of `history_entries`, in one step |
| `window` | `new_file` | `AudioEditor.new_file` `MultitrackEditor.new_file` `ScoreEditor.new_file` `NotesEditor.new_file` | `AudioEditor.newFile` `MultitrackEditor.newFile` `ScoreEditor.newFile` `NotesEditor.newFile` | **api** — a new, untitled multitrack, score or sequence in the window's place, the one let go handed back to the handler; the audio editor's adds a file of the form's channels and rate, with no samples and in 32-bit float, the depth its save writes; the window's New... asks the depth too. A roll over another window's sequence (a multitrack's box, one opened beside) has no file of its own and refuses it; the code editor's is in the windows of its application, which no client opens |
| `window` | `open_file` | `AudioEditor.open_file` `MultitrackEditor.open_file` `ScoreEditor.open_file` `NotesEditor.open_file` | `AudioEditor.openFile` `MultitrackEditor.openFile` `ScoreEditor.openFile` `NotesEditor.openFile` | **api** — a path (the audio editor's, a list of them), chosen in the host's chooser from the window; a multitrack another window holds brings that window forward. A roll reads a Standard MIDI File, a Clip File or MEI, letting go of the sequence it was opened over; a client that wants the sequence itself reads it (`EventSequence.from_smf`, `from_clip`) |
| `window` | `save` | `AudioEditor.save` `MultitrackEditor.save` `ScoreEditor.save` `NotesEditor.save` | `AudioEditor.save` `MultitrackEditor.save` `ScoreEditor.save` `NotesEditor.save` | **api** |
| `window` | `save_as` | `AudioEditor.save` `MultitrackEditor.save` `ScoreEditor.save` `NotesEditor.save` | `AudioEditor.save` `MultitrackEditor.save` `ScoreEditor.save` `NotesEditor.save` | **api** — `save(path)`; in the window, the host's chooser with the file's name under it. A client that wants the sequence's bytes rather than the window's file writes them itself (`to_smf`, `to_clip`) |
| `window` | `close_file` | `AudioEditor.close_file` `MultitrackEditor.close_file` `ScoreEditor.close_file` `NotesEditor.close_file` | `AudioEditor.closeFile` `MultitrackEditor.closeFile` `ScoreEditor.closeFile` `NotesEditor.closeFile` | **api** — the audio editor's file in focus, or one or several by their indices in the list (`focus_file` focuses one), and from the window every file chosen in the list; the multitrack's multitrack, the score or the roll's sequence, the window going on empty and what it held handed back to the handler |
| `window` | `preferences` | — | — | **n/a** — the reader's preferences, the host's window over this one; a client reads and chooses them with `GuiHost.preferences` and `set_preferences` (`preferences()`, `setPreferences`), and `verb("preferences")` shows the window |
| `window` | `close` | `Editor.close` | `Editor.close` | **api** |
| `window` | `view_all` | `Editor.view_all` | `Editor.viewAll` | **api** |
| `window` | `view_selection` | `Editor.view_selection` | `Editor.viewSelection` | **api** |
| `window` | `zoom_time_in` | `Editor.zoom_time_in` | `Editor.zoomTimeIn` | **api** |
| `window` | `zoom_time_out` | `Editor.zoom_time_out` | `Editor.zoomTimeOut` | **api** |
| `window` | `zoom_height_in` | `Editor.zoom_height_in` | `Editor.zoomHeightIn` | **api** |
| `window` | `zoom_height_out` | `Editor.zoom_height_out` | `Editor.zoomHeightOut` | **api** |
| `window` | `play` | `MultitrackTransport.play` `NotesEditor.play` `ScoreEditor.play` | `MultitrackTransport.play` `NotesEditor.play` `ScoreEditor.play` | **api** |
| `window` | `pause` | `MultitrackTransport.pause` `AudioTransport.pause` `NotesEditor.pause` `ScoreEditor.pause` | `MultitrackTransport.pause` `AudioTransport.pause` `NotesEditor.pause` `ScoreEditor.pause` | **api** — the play tool plays or pauses; a script says which it means, and `play` after a pause goes on from there |
| `window` | `stop` | `MultitrackTransport.stop` `AudioTransport.stop` `NotesEditor.stop` `ScoreEditor.stop` | `MultitrackTransport.stop` `AudioTransport.stop` `NotesEditor.stop` `ScoreEditor.stop` | **api** |
| `window` | `loop` | `Editor.loop` | `Editor.loop` | **api** |
| `window` | `to_start` | `Editor.to_start` | `Editor.toStart` | **api** — the multitrack's `rewind` also cues a stopped transport there |
| `window` | `to_end` | `Editor.to_end` | `Editor.toEnd` | **api** |
| `window` | `cursor_back` | `Editor.cursor_back` | `Editor.cursorBack` | **api** — a step of the arrow's; a script that knows the place says it with the transport's `locate` |
| `window` | `cursor_forward` | `Editor.cursor_forward` | `Editor.cursorForward` | **api** |
| `window` | `select_back` | `Editor.select_back` | `Editor.selectBack` | **api** |
| `window` | `select_forward` | `Editor.select_forward` | `Editor.selectForward` | **api** |
| `window` | `copy` | `Editor.copy` | `Editor.copy` | **api** |
| `window` | `cut` | `Editor.cut` | `Editor.cut` | **api** |
| `window` | `paste` | `Editor.paste` | `Editor.paste` | **api** |
| `window` | `mix` | `AudioEditor.mix` | `AudioEditor.mix` | **api** |
| `window` | `quantize` | `MultitrackEditor.quantize` `NotesEditor.quantize` | `MultitrackEditor.quantize` `NotesEditor.quantize` | **api** |
| `window` | `split` | `MultitrackEditor.split` `NotesEditor.split` | `MultitrackEditor.split` `NotesEditor.split` | **api** |
| `window` | `join` | `MultitrackEditor.join` `NotesEditor.join` | `MultitrackEditor.join` `NotesEditor.join` | **api** |
| `window` | `snap` | `MultitrackEditor.snap_to_grid` `NotesEditor.snap_to_grid` | `MultitrackEditor.snapToGrid` `NotesEditor.snapToGrid` | **api** — a switch: `snap_to_grid = False` |
| `window` | `grid_whole` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 4.0`, in beats; on the web `setGrid(4.0)` |
| `window` | `grid_half` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 2.0`, in beats; on the web `setGrid(2.0)` |
| `window` | `grid_quarter` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 1.0`, in beats; on the web `setGrid(1.0)` |
| `window` | `grid_eighth` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 0.5`, in beats; on the web `setGrid(0.5)` |
| `window` | `grid_sixteenth` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 0.25`, in beats; on the web `setGrid(0.25)` |
| `window` | `grid_thirty_second` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 0.125`, in beats; on the web `setGrid(0.125)` |
| `window` | `grid_quarter_triplet` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 2/3`, in beats; on the web `setGrid(2/3)` |
| `window` | `grid_eighth_triplet` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 1/3`, in beats; on the web `setGrid(1/3)` |
| `window` | `grid_sixteenth_triplet` | `MultitrackEditor.grid` `NotesEditor.grid` | `MultitrackEditor.grid` `NotesEditor.grid` | **api** — `grid = 1/6`, in beats; on the web `setGrid(1/6)` |
| `window` | `delete` | `Editor.delete` | `Editor.delete` | **api** |
| `window` | `select_all` | `Editor.select_all` | `Editor.selectAll` | **api** |
| `window` | `ruler_beats` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "beats"`; on the web `setRuler("beats")` |
| `window` | `ruler_time` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "time"`; on the web `setRuler("time")` |
| `window` | `ruler_samples` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "samples"`; on the web `setRuler("samples")` |
| `window` | `ruler_timecode_23_976` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_23_976"`; on the web `setRuler("timecode_23_976")` |
| `window` | `ruler_timecode_24` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_24"`; on the web `setRuler("timecode_24")` |
| `window` | `ruler_timecode_25` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_25"`; on the web `setRuler("timecode_25")` |
| `window` | `ruler_timecode_29_97` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_29_97"`; on the web `setRuler("timecode_29_97")` |
| `window` | `ruler_timecode_29_97_drop` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_29_97_drop"`; on the web `setRuler("timecode_29_97_drop")` |
| `window` | `ruler_timecode_30` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_30"`; on the web `setRuler("timecode_30")` |
| `window` | `ruler_timecode_50` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_50"`; on the web `setRuler("timecode_50")` |
| `window` | `ruler_timecode_59_94` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_59_94"`; on the web `setRuler("timecode_59_94")` |
| `window` | `ruler_timecode_59_94_drop` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_59_94_drop"`; on the web `setRuler("timecode_59_94_drop")` |
| `window` | `ruler_timecode_60` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | `AudioEditor.ruler` `MultitrackEditor.ruler` `NotesEditor.ruler` | **api** — `ruler = "timecode_60"`; on the web `setRuler("timecode_60")` |
| `window` | `follow_off` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | **api** — `follow = "off"`; on the web `setFollow("off")` |
| `window` | `follow_page` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | **api** — `follow = "page"`; on the web `setFollow("page")` |
| `window` | `follow_continuous` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | `AudioEditor.follow` `MultitrackEditor.follow` `NotesEditor.follow` | **api** — `follow = "continuous"`; on the web `setFollow("continuous")` |
| `window` | `overview` | `HostedEditor.overview` | `HostedEditor.overview` | **api** — a switch of the multitrack, the roll and the audio editor: `overview = False`; on the web `setOverview(false)` |
| `window` | `grid_lines` | `HostedEditor.grid_lines` | `HostedEditor.gridLines` | **api** — a switch of the multitrack and the roll: `grid_lines = False`; on the web `setGridLines(false)` |
| `window` | `theme_light` | — | — | **n/a** — the host's look, a choice of the reader's for every window rather than an act on what the window holds; `verb("theme_light")` makes it |
| `window` | `theme_dark` | — | — | **n/a** — the host's look, a choice of the reader's for every window rather than an act on what the window holds; `verb("theme_dark")` makes it |
| `window` | `theme_system` | — | — | **n/a** — the host's look, a choice of the reader's for every window rather than an act on what the window holds; `verb("theme_system")` makes it |
| `window` | `theme_toggle` | — | — | **n/a** — the host's look, a choice of the reader's for every window rather than an act on what the window holds; `verb("theme_toggle")` makes it |
| `window` | `keys` | — | — | **n/a** — the window's key sheet, a page of the window itself rather than an act on what it holds; `verb("keys")` shows it |
| `window` | `opfs` | — | — | **n/a** — the files a page keeps, managed in a dialog of the host's own rather than an act on what the window holds; `verb("opfs")` shows it in a page, and a native host, whose files are the disk's, offers none |
| `audio` | `new_file` | `AudioEditor.new_file` | `AudioEditor.newFile` | **api** — the window's `new_file`, restated only for its ellipsis: a new take asks its shape first, which is added to this editor as a file in focus |
| `audio` | `settings_default` | — | — | **n/a** — the spectrogram's settings made what a new window starts with, a choice of the reader's for every window; a client sets the same with `GuiHost.set_preferences` (`setPreferences`), and `verb("settings_default")` makes it |
| `audio` | `show_panel` | `HostedEditor.show_panel` | `HostedEditor.showPanel` | **api** — `show_panel(name)`: a panel of the window shown by its name, which `panels` lists with whether each is shown; a name the window has none by is refused |
| `audio` | `hide_panel` | `HostedEditor.hide_panel` | `HostedEditor.hidePanel` | **api** — `hide_panel(name)`, as its close mark |
| `audio` | `toggle_panel` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel(name)`, as its View menu entry; each entry is a row of its own below |
| `audio` | `toggle_panel:files` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("files")`, the file list beside the editing view |
| `audio` | `toggle_panel:spectrogram_settings` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("spectrogram_settings")`, the spectrogram's settings beside the take; the settings themselves are `AudioEditor.spectrogram` and `set_spectrogram` (`spectrogram()`, `setSpectrogram`) |
| `audio` | `toggle_panel:spectral_edit` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("spectral_edit")`, how a region of the spectrum is edited, beside the take; the settings themselves are `AudioEditor.spectral` and `set_spectral` (`setSpectral`) |
| `audio` | `tool_time` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — `set_spectral(tool="time")`; on the web `setSpectral({ tool: "time" })` |
| `audio` | `tool_box` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — `set_spectral(tool="box")`; what it selects is `region`, and `select_region` (`selectRegion`) selects one |
| `audio` | `tool_lasso` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — `set_spectral(tool="lasso")` |
| `audio` | `tool_brush` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — `set_spectral(tool="brush")`; what it does is `paint`, `brush` and `db` |
| `audio` | `brush_smaller` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — a step of the brush's width, which `set_spectral(brush=16)` says; `verb("brush_size:16")` is an entry of the brush tool's own menu |
| `audio` | `brush_larger` | `AudioEditor.set_spectral` | `AudioEditor.setSpectral` | **api** — as `brush_smaller`, the other way |
| `audio` | `spectral_attenuate` | `AudioEditor.spectral_attenuate` | `AudioEditor.spectralAttenuate` | **api** — over the region selected, `db` and `window` said or the settings' |
| `audio` | `spectral_boost` | `AudioEditor.spectral_boost` | `AudioEditor.spectralBoost` | **api** |
| `audio` | `spectral_erase` | `AudioEditor.spectral_erase` | `AudioEditor.spectralErase` | **api** — what `delete` does over a region |
| `audio` | `spectral_fill` | `AudioEditor.spectral_fill` | `AudioEditor.spectralFill` | **api** |
| `audio` | `hear_region` | `AudioEditor.hear_region` | `AudioEditor.hearRegion` | **api** — `hear_region(on)`, the other way with no argument; `hearing_region` reads it |
| `audio` | `measure_region` | `AudioEditor.measure_region` | `AudioEditor.measureRegion` | **api** — the region selected alone, which `region` then says too |
| `audio` | `toggle_panel:markers` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("markers")`, the list of the time ruler's markers; what it edits is `AudioEditor.set_markers` (`setMarkers`) |
| `audio` | `toggle_panel:history` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("history")`, the entries of the history as a list; a row chosen is `go_to_state` |
| `audio` | `show_all_channels` | `AudioEditor.show_all_channels` | `AudioEditor.showAllChannels` | **api** — beside `fold_channel` and `solo_channel`, which the menu reaches per channel |
| `audio` | `edit_all_channels` | `AudioEditor.edit_channels` | `AudioEditor.editChannels` | **api** — `edit_channels()`, every channel edited; the menu's Edit channel is `edit_channels([channel])`, and which are is `edited_channels` (`editedChannels()`) |
| `audio` | `view_wave` | `AudioEditor.view_wave` | `AudioEditor.viewWave` | **api** |
| `audio` | `view_spectrogram` | `AudioEditor.view_spectrogram` | `AudioEditor.viewSpectrogram` | **api** |
| `audio` | `view_both` | `AudioEditor.view_both` | `AudioEditor.viewBoth` | **api** |
| `audio` | `next_view` | `AudioEditor.next_view` | `AudioEditor.nextView` | **api** — the three views round, as the toolbar's button |
| `audio` | `view_rms` | `AudioEditor.view_rms` | `AudioEditor.viewRms` | **api** — `view_rms(on)`, the other way with no argument |
| `audio` | `amplitude_norm` | `AudioEditor.amplitude_ruler` | `AudioEditor.amplitudeRuler` | **api** — `amplitude_ruler = "norm"`, a fraction of full scale; on the web `setAmplitudeRuler("norm")` |
| `audio` | `amplitude_percent` | `AudioEditor.amplitude_ruler` | `AudioEditor.amplitudeRuler` | **api** — `amplitude_ruler = "percent"`, a percentage of it; on the web `setAmplitudeRuler("percent")` |
| `audio` | `amplitude_db` | `AudioEditor.amplitude_ruler` | `AudioEditor.amplitudeRuler` | **api** — `amplitude_ruler = "db"`, decibels below it; on the web `setAmplitudeRuler("db")` |
| `audio` | `amplitude_bits` | `AudioEditor.amplitude_ruler` | `AudioEditor.amplitudeRuler` | **api** — `amplitude_ruler = "bits"`, sample values at the file's bit depth; on the web `setAmplitudeRuler("bits")` |
| `audio` | `frequency_linear` | `AudioEditor.set_spectrogram` | `AudioEditor.setSpectrogram` | **api** — `set_spectrogram(scale="linear")`; on the web `setSpectrogram({ scale: "linear" })` |
| `audio` | `frequency_log` | `AudioEditor.set_spectrogram` | `AudioEditor.setSpectrogram` | **api** — `set_spectrogram(scale="log")`; on the web `setSpectrogram({ scale: "log" })` |
| `audio` | `frequency_mel` | `AudioEditor.set_spectrogram` | `AudioEditor.setSpectrogram` | **api** — `set_spectrogram(scale="mel")`; on the web `setSpectrogram({ scale: "mel" })` |
| `audio` | `frequency_bark` | `AudioEditor.set_spectrogram` | `AudioEditor.setSpectrogram` | **api** — `set_spectrogram(scale="bark")`; on the web `setSpectrogram({ scale: "bark" })` |
| `audio` | `frequency_note` | `AudioEditor.set_spectrogram` | `AudioEditor.setSpectrogram` | **api** — `set_spectrogram(scale="note")`; on the web `setSpectrogram({ scale: "note" })` |
| `audio` | `envelope` | `AudioEditor.show_envelope` | `AudioEditor.showEnvelope` | **api** — the gain curve over the take and its panel beside it; `verb("envelope")` puts them away |
| `audio` | `hear_process` | `AudioEditor.hear_process` | `AudioEditor.hearProcess` | **api** — `hear_process(on)`, the other way with no argument; `hearing` reads it |
| `audio` | `apply` | `AudioEditor.apply` | `AudioEditor.apply` | **api** — the process in hand (`in_hand`) rendered: the gain curve over the take, or the list of effects over the selection; `apply_envelope` and `process` render each with no panel shown |
| `audio` | `reset_process` | `AudioEditor.reset_process` | `AudioEditor.resetProcess` | **api** |
| `audio` | `cancel_process` | `AudioEditor.cancel_process` | `AudioEditor.cancelProcess` | **api** |
| `audio` | `gain` | `AudioEditor.gain` | `AudioEditor.gain` | **api**: `gain(db)`; the window's verb asks how much in a form |
| `audio` | `normalize` | `AudioEditor.normalize` | `AudioEditor.normalize` | **api**: `normalize(target)`, in dB, full scale when none; the window's verb asks where in a form |
| `audio` | `reverse` | `AudioEditor.reverse` | `AudioEditor.reverse` | **api** |
| `audio` | `swap_channels` | `AudioEditor.swap_channels` | `AudioEditor.swapChannels` | **api** |
| `audio` | `to_mono` | `AudioEditor.to_mono` | `AudioEditor.toMono` | **api** |
| `audio` | `channel_matrix` | `AudioEditor.channel_matrix` | `AudioEditor.channelMatrix` | **api**: `channel_matrix(matrix)`, a channel of the take for each one of the result or its gains; the window's verb asks with a grid of ticks |
| `audio` | `resample` | `AudioEditor.resample` | `AudioEditor.resample` | **api**: `resample(rate)`; the window's verb asks for the rate |
| `audio` | `convert_bit_depth` | `AudioEditor.convert_bit_depth` | `AudioEditor.convertBitDepth` | **api**: `convert_bit_depth(sample_format, dither=None)`; the window's verb asks for both, and for the dither of 16 and 8 bits alone |
| `audio` | `toggle_panel:processes` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("processes")`, the processes' panel beside the take, the multitrack's effects browser over a list of effects, which `AudioEditor.processes` reads and sets (`processes()`, `setProcesses`) |
| `audio` | `analyze` | `AudioEditor.analyze` | `AudioEditor.analyze` | **api** — the statistics of the take as it is, which the inspector under the file list shows; `file_info` (`fileInfo`) reads them back with the file's header |
| `audio` | `close_unchanged_files` | `AudioEditor.close_unchanged_files` | `AudioEditor.closeUnchangedFiles` | **api** — the open files with nothing to save closed, but the one playing |
| `multitrack` | `stop_at_end` | `MultitrackEditor.stop_at_end` | `MultitrackEditor.stopAtEnd` | **api** |
| `multitrack` | `metronome` | `MultitrackEditor.metronome` | `MultitrackEditor.metronome` | **api** |
| `multitrack` | `record` | `MultitrackEditor.record`, `MultitrackEditor.recording` | `MultitrackEditor.record`, `MultitrackEditor.recording` | **api** — on the tracks armed, sound or notes, and the same verb ends it; `recording` reads whether one is being written |
| `multitrack` | `count_in` | `MultitrackEditor.count_in` | `MultitrackEditor.countIn` | **api** — `count_in(bars)`, on or off with none given |
| `multitrack` | `pre_roll` | `MultitrackEditor.pre_roll` | `MultitrackEditor.preRoll` | **api** — `pre_roll(bars)`, on or off with none given |
| `multitrack` | `punch` | `MultitrackEditor.punch` | `MultitrackEditor.punch` | **api** — `punch(start, end)` in seconds, over the selection with neither; on the structure, `Multitrack.punch` |
| `multitrack` | `arm` | `MultitrackEditor.arm`, `MultitrackEditor.armed` | `MultitrackEditor.arm`, `MultitrackEditor.armed` | **api** — `arm(track, on=)`, the tracks held with none given; the window's state, no edit; `armed` reads them |
| `multitrack` | `record_safe` | `MultitrackEditor.record_safe` | `MultitrackEditor.recordSafe` | **api** — `record_safe(track, safe=)`; on the structure, `Track.record_safe` |
| `multitrack` | `monitor` | `MultitrackEditor.monitor` | `MultitrackEditor.monitor` | **api** — `monitor(track, way)`, the next way with none given; on the structure, `Track.monitor` |
| `multitrack` | `delete_time` | `MultitrackEditor.delete_time` | `MultitrackEditor.deleteTime` | **api**: over the time range and the rows a sweep left; on the structure, `Multitrack.delete(area, ripple=)` |
| `multitrack` | `insert_time` | `MultitrackEditor.insert_time` | `MultitrackEditor.insertTime` | **api**: on the structure, `Multitrack.insert(area)` |
| `multitrack` | `crop` | `MultitrackEditor.crop` | `MultitrackEditor.crop` | **api**: on the structure, `Multitrack.crop(area)` |
| `multitrack` | `ripple_off` | `MultitrackEditor.ripple` | `MultitrackEditor.ripple` | **api**: `ripple = "off"`; on the web `setRipple("off")`; a script's verbs take `ripple=` |
| `multitrack` | `ripple_track` | `MultitrackEditor.ripple` | `MultitrackEditor.ripple` | **api**: `ripple = "track"`; on the web `setRipple("track")`; a script's verbs take `ripple=` |
| `multitrack` | `ripple_all` | `MultitrackEditor.ripple` | `MultitrackEditor.ripple` | **api**: `ripple = "all"`; on the web `setRipple("all")`; a script's verbs take `ripple=` |
| `multitrack` | `overlap_layer` | `MultitrackEditor.overlap` | `MultitrackEditor.overlap` | **api**: `overlap = "layer"`; on the web `setOverlap("layer")`; with `crossfade`, a default of the multitrack (`Multitrack.crossfade`) |
| `multitrack` | `overlap_replace` | `MultitrackEditor.overlap` | `MultitrackEditor.overlap` | **api**: `overlap = "replace"`; on the web `setOverlap("replace")`; the window's own |
| `multitrack` | `overlap_crossfade` | `MultitrackEditor.overlap` | `MultitrackEditor.overlap` | **api**: `overlap = "crossfade"`; on the web `setOverlap("crossfade")`; with `layer`, a default of the multitrack (`Multitrack.crossfade`) |
| `multitrack` | `auto_fades` | `Multitrack.default_fade` | `Multitrack.defaultFade` | **api**: `default_fade = None` turns them off, and a `Fade` on; on the web `defaultFade = undefined`; a default of the multitrack |
| `multitrack` | `follows` | `MultitrackEditor.follows` | `MultitrackEditor.follows` | **api**: a switch: `follows = True`; on the web `setFollows(true)`; `Multitrack.copy(regions, follows=)` |
| `multitrack` | `paste_merge` | `MultitrackEditor.paste_mode` | `MultitrackEditor.pasteMode` | **api**: `paste_mode = "merge"`; on the web `setPasteMode("merge")`; `Multitrack.paste(copied, at, mode=)` |
| `multitrack` | `paste_overwrite` | `MultitrackEditor.paste_mode` | `MultitrackEditor.pasteMode` | **api**: `paste_mode = "overwrite"`; on the web `setPasteMode("overwrite")`; `Multitrack.paste(copied, at, mode=)` |
| `multitrack` | `paste_insert` | `MultitrackEditor.paste_mode` | `MultitrackEditor.pasteMode` | **api**: `paste_mode = "insert"`; on the web `setPasteMode("insert")`; `Multitrack.paste(copied, at, mode=)` |
| `multitrack` | `grid_relative` | `MultitrackEditor.grid_relative` | `MultitrackEditor.gridRelative` | **api**: a switch: `grid_relative = True`; on the web `setGridRelative(true)` |
| `multitrack` | `header_gain` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"gain"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_mute` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"mute"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_solo` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"solo"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_automation` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"automation"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_effects` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"effects"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_pan` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"pan"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_width` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"width"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_lanes` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"lanes"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_arm` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"arm"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_monitor` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"monitor"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `header_meter` | `MultitrackEditor.header_controls` | `MultitrackEditor.headerControls` | **api**: `header_controls` holds the names shown, `"meter"` among them; on the web `setHeaderControls([...])` |
| `multitrack` | `nudge_earlier` | `MultitrackEditor.nudge` | `MultitrackEditor.nudge` | **api**: `nudge(earlier=True)`; `nudge(by)` moves by `by` seconds; the distance is `nudge_value`, one grid step when `0` |
| `multitrack` | `nudge_later` | `MultitrackEditor.nudge` | `MultitrackEditor.nudge` | **api**: `nudge()`; on the web `nudge()`, `nudge(by)` |
| `multitrack` | `spot` | `MultitrackEditor.spot` | `MultitrackEditor.spot` | **api**: `spot(at)`, the position cursor when none |
| `multitrack` | `spot_stamp` | `MultitrackEditor.spot_stamp` | `MultitrackEditor.spotStamp` | **api**: by the source's time stamp |
| `multitrack` | `duplicate` | `MultitrackEditor.duplicate` | `MultitrackEditor.duplicate` | **api** |
| `multitrack` | `repeat` | `MultitrackEditor.repeat` | `MultitrackEditor.repeat` | **api**: `repeat(times, linked=)`; in the window, a form asks both |
| `multitrack` | `fill` | `MultitrackEditor.fill` | `MultitrackEditor.fill` | **api**: up to the end of the time range |
| `multitrack` | `mute_regions` | `MultitrackEditor.mute_regions` | `MultitrackEditor.muteRegions` | **api**: on the structure, `Region.muted` |
| `multitrack` | `lock_position` | `MultitrackEditor.lock` | `MultitrackEditor.lock` | **api**: `lock("position")`; on the structure, `Region.lock` |
| `multitrack` | `lock_length` | `MultitrackEditor.lock` | `MultitrackEditor.lock` | **api**: `lock("length")` |
| `multitrack` | `lock_all` | `MultitrackEditor.lock` | `MultitrackEditor.lock` | **api**: `lock("all")` |
| `multitrack` | `unlock` | `MultitrackEditor.unlock` | `MultitrackEditor.unlock` | **api** |
| `multitrack` | `trim_to_range` | `MultitrackEditor.trim_to_range` | `MultitrackEditor.trimToRange` | **api** |
| `multitrack` | `trim_start` | `MultitrackEditor.trim_start` | `MultitrackEditor.trimStart` | **api**: `trim_start(at)`, the position cursor when none |
| `multitrack` | `trim_end` | `MultitrackEditor.trim_end` | `MultitrackEditor.trimEnd` | **api**: `trim_end(at)`, the position cursor when none |
| `multitrack` | `slip_earlier` | `MultitrackEditor.slip` | `MultitrackEditor.slip` | **api**: `slip(earlier=True)`; `slip(by)` slides by `by` seconds |
| `multitrack` | `slip_later` | `MultitrackEditor.slip` | `MultitrackEditor.slip` | **api**: `slip()` |
| `multitrack` | `align_start` | `MultitrackEditor.align` | `MultitrackEditor.align` | **api**: `align("start", at)` |
| `multitrack` | `align_end` | `MultitrackEditor.align` | `MultitrackEditor.align` | **api**: `align("end", at)` |
| `multitrack` | `align_snap` | `MultitrackEditor.align` | `MultitrackEditor.align` | **api**: `align("snap", at)` |
| `multitrack` | `snap_point` | `MultitrackEditor.snap_point` | `MultitrackEditor.snapPoint` | **api**: `snap_point(at)`; on the structure, `Region.snap` |
| `multitrack` | `split_grid` | `MultitrackEditor.split_grid` | `MultitrackEditor.splitGrid` | **api** |
| `multitrack` | `split_transients` | `MultitrackEditor.split_transients` | `MultitrackEditor.splitTransients` | **api**: read off the takes' peaks |
| `multitrack` | `strip_silence` | `MultitrackEditor.strip_silence` | `MultitrackEditor.stripSilence` | **api**: `strip_silence(threshold, shortest, pad)`; in the window, a form asks them |
| `multitrack` | `fade_in_equal_power` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("in", "wel")`; on the structure, `Region.fade_in` |
| `multitrack` | `fade_in_linear` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("in", "lin")` |
| `multitrack` | `fade_in_s_curve` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("in", "sin")` |
| `multitrack` | `fade_in_squared` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("in", "sqr")` |
| `multitrack` | `fade_in_cubed` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("in", "cub")` |
| `multitrack` | `fade_out_equal_power` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("out", "wel")`; on the structure, `Region.fade_out` |
| `multitrack` | `fade_out_linear` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("out", "lin")` |
| `multitrack` | `fade_out_s_curve` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("out", "sin")` |
| `multitrack` | `fade_out_squared` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("out", "sqr")` |
| `multitrack` | `fade_out_cubed` | `MultitrackEditor.fade_shape` | `MultitrackEditor.fadeShape` | **api**: `fade_shape("out", "cub")` |
| `multitrack` | `reverse` | `MultitrackEditor.reverse` | `MultitrackEditor.reverse` | **api**: on the structure, `Region.reverse` reads it |
| `multitrack` | `keep_pitch` | `MultitrackEditor.keep_pitch` | `MultitrackEditor.keepPitch` | **api**: on the structure, `Region.keep_pitch` reads it |
| `multitrack` | `keep_formants` | `MultitrackEditor.keep_formants` | `MultitrackEditor.keepFormants` | **api**: on the structure, `Region.formants` reads it |
| `multitrack` | `stretch_vocoder` | `Multitrack.real_time_stretch` | `Multitrack.realTimeStretch` | **api**: `real_time_stretch = "vocoder"`, the phase vocoder's real-time variant; a default of the multitrack |
| `multitrack` | `stretch_wsola` | `Multitrack.real_time_stretch` | `Multitrack.realTimeStretch` | **api**: `real_time_stretch = "wsola"`, the simpler algorithm; a default of the multitrack |
| `multitrack` | `channels_normal` | `MultitrackEditor.channels` | `MultitrackEditor.channels` | **api**: `channels("normal")`; on the structure, `Region.matrix` reads it |
| `multitrack` | `channels_swap` | `MultitrackEditor.channels` | `MultitrackEditor.channels` | **api**: `channels("swap")` |
| `multitrack` | `channels_mono` | `MultitrackEditor.channels` | `MultitrackEditor.channels` | **api**: `channels("mono")` |
| `multitrack` | `channels_left` | `MultitrackEditor.channels` | `MultitrackEditor.channels` | **api**: `channels("left")` |
| `multitrack` | `channels_right` | `MultitrackEditor.channels` | `MultitrackEditor.channels` | **api**: `channels("right")` |
| `multitrack` | `polarity` | `MultitrackEditor.polarity` | `MultitrackEditor.polarity` | **api**: `polarity(channel)`, every channel when none |
| `multitrack` | `normalize` | `MultitrackEditor.normalize` | `MultitrackEditor.normalize` | **api**: `normalize(target)`, in dB, full scale when none; writes the level |
| `multitrack` | `paste_attributes` | `MultitrackEditor.paste_attributes` | `MultitrackEditor.pasteAttributes` | **api**: `paste_attributes(facets)`, from the boxes the window copied last |
| `multitrack` | `propagate` | `MultitrackEditor.propagate` | `MultitrackEditor.propagate` | **api**: `propagate(facets, kin)`, `kin` `"source"` or `"name"` |
| `multitrack` | `replace_source` | `MultitrackEditor.replace_source` | `MultitrackEditor.replaceSource` | **api**: `replace_source(source)`, the source chosen in the list when none |
| `multitrack` | `replace_source_all` | `MultitrackEditor.replace_source` | `MultitrackEditor.replaceSource` | **api**: `replace_source(source, everywhere=True)` |
| `multitrack` | `group` | `MultitrackEditor.group` | `MultitrackEditor.group` | **api**: on the structure, `Multitrack.group(regions)` |
| `multitrack` | `ungroup` | `MultitrackEditor.ungroup` | `MultitrackEditor.ungroup` | **api**: on the structure, `Multitrack.ungroup(regions)` |
| `multitrack` | `regroup` | `MultitrackEditor.regroup` | `MultitrackEditor.regroup` | **api**: the group last undone in the window |
| `multitrack` | `link` | `MultitrackEditor.link` | `MultitrackEditor.link` | **api**: on the structure, `Multitrack.link(regions)` |
| `multitrack` | `unique` | `MultitrackEditor.unique` | `MultitrackEditor.unique` | **api**: on the structure, `Multitrack.unique(regions)` |
| `multitrack` | `timebase_time` | `MultitrackEditor.timebase` | `MultitrackEditor.timebase` | **api**: `timebase("time")`; on the structure, `Region.timebase` |
| `multitrack` | `timebase_beats` | `MultitrackEditor.timebase` | `MultitrackEditor.timebase` | **api**: `timebase("beats")` |
| `multitrack` | `timebase_stretched` | `MultitrackEditor.timebase` | `MultitrackEditor.timebase` | **api**: `timebase("stretched")` |
| `multitrack` | `import_audio` | `MultitrackEditor.import_audio` | `MultitrackEditor.importAudio` | **api** — `import_audio(paths, copy=, at=, track=)`; in the window, the host's chooser then whether the files are copied into the multitrack's folder |
| `multitrack` | `import_midi` | `MultitrackEditor.import_midi` | `MultitrackEditor.importMidi` | **api** — `import_midi(paths, split=, tempo=, at=, track=)`; in the window, the host's chooser then a track for each MIDI track or one box, and whose tempo map the ruler follows |
| `multitrack` | `reset_heights` | `MultitrackEditor.reset_heights` | `MultitrackEditor.resetHeights` | **api** |
| `multitrack` | `compact_tracks` | `MultitrackEditor.compact_tracks` | `MultitrackEditor.compactTracks` | **api** |
| `multitrack` | `show_panel` | `HostedEditor.show_panel` | `HostedEditor.showPanel` | **api** — `show_panel(name)`: a panel of the window shown by its name, which `panels` lists with whether each is shown; a name the window has none by is refused |
| `multitrack` | `hide_panel` | `HostedEditor.hide_panel` | `HostedEditor.hidePanel` | **api** — `hide_panel(name)`, as its close mark |
| `multitrack` | `toggle_panel` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel(name)`, as its View menu entry; each entry is a row of its own below |
| `multitrack` | `toggle_panel:inspector` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("inspector")`, the inspector of the boxes held; what it edits is each held box's `Region` (`level`, `pan`, `color`, its fades, `muted`) |
| `multitrack` | `toggle_panel:effects` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("effects")`, the effects' panel; a chain is edited by `insert_effect`, `remove_effect`, `move_effect`, `bypass_effect`, `bypass_effects` (**Bypass Effects** in the menu of a track and of a box), `set_effect`, `set_sidechain`, `copy_effects`, `copy_effect`, `paste_effect`, `replace_effect` (the panel's **Copy**, **Paste** and **Replace**, and the menu of an effect of a strip) and shown by `show_effects`, the `E` of a header and of a box (on the web `insertEffect` ...), an effect's settings kept by name and taken from one by `save_preset` and `load_preset` (`savePreset`, `loadPreset`; `presets(def)` lists them), a plugin's own editor opened by `open_effect_editor` (`openEffectEditor`), the panel's buttons' verbs, and is each holder's `effects` (`Track`, `Region`, `Multitrack.master`); what plays a track's notes is set by `set_instrument` (`setInstrument`) and is `Track.instrument` |
| `multitrack` | `toggle_panel:arrange` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("arrange")`, the panel of the sections; its buttons are `copy_section`, `delete_section`, `set_chain`, `flatten_chain`, `take_snapshot`, `recall_snapshot`, `remove_snapshot`, `play_lane`, `promote`, `explode_lanes` and `crop_to_comp` |
| `multitrack` | `toggle_panel:markers` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("markers")`, the list of the time ruler's markers; what it edits is `Multitrack.markers` |
| `multitrack` | `toggle_panel:tempo` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("tempo")`, the changes of the tempo and the meter as a list; its buttons and its fields are the four verbs below |
| `multitrack` | `set_tempo` | `Counting.set_tempo` | `Counting.setTempo` | **api** — `set_tempo(tempo, beat)` in beats a second, at the position cursor with no `beat`; `ramp` and `to` ramp and move the change there |
| `multitrack` | `remove_tempo` | `Counting.remove_tempo` | `Counting.removeTempo` | **api** — `remove_tempo(beat)` |
| `multitrack` | `set_meter` | `Counting.set_meter` | `Counting.setMeter` | **api** — `set_meter(beats, unit, beat)`, from the bar that holds `beat` on |
| `multitrack` | `remove_meter` | `Counting.remove_meter` | `Counting.removeMeter` | **api** — `remove_meter(beat)` |
| `multitrack` | `toggle_panel:history` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("history")`, the entries of the history as a list; a row chosen is `go_to_state` |
| `multitrack` | `toggle_panel:mixer` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("mixer")`, the mixer; what its strips edit is each `Track` (`level`, `pan`, `muted`, `soloed`, `solo_safe`, `feed`, `output`, `sends`) and `Multitrack.master` (`level`, `pan`) |
| `multitrack` | `toggle_panel:routing` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("routing")`, the routing grid, in the band with the mixer; a cell is a track's `output` or a send |
| `multitrack` | `toggle_panel:links` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("links")`, the links, in the band with the mixer; made and changed by `make_link`, `set_link`, `remove_link`, `make_vca` and `quick_link` |
| `multitrack` | `solo_exclusive` | `MultitrackEditor.solo_exclusive` | `MultitrackEditor.soloExclusive` | **api** — a switch: `solo_exclusive = True`; on the web `setSoloExclusive(true)` |
| `multitrack` | `add_bus` | `MultitrackEditor.add_bus` | `MultitrackEditor.addBus` | **api** — on the structure, `Multitrack.add_bus(channels, name)` (`addBus`) |
| `multitrack` | `set_output` | `MultitrackEditor.set_output` | `MultitrackEditor.setOutput` | **api** — on the structure, `Track.output` |
| `multitrack` | `set_input` | `MultitrackEditor.set_input` | `MultitrackEditor.setInput` | **api** — on the structure, `Track.feed` |
| `multitrack` | `add_send` | `MultitrackEditor.add_send` | `MultitrackEditor.addSend` | **api** — on the structure, `Track.sends` |
| `multitrack` | `set_send` | `MultitrackEditor.set_send` | `MultitrackEditor.setSend` | **api** — on the structure, `Track.sends` |
| `multitrack` | `remove_send` | `MultitrackEditor.remove_send` | `MultitrackEditor.removeSend` | **api** — on the structure, `Track.sends` |
| `multitrack` | `new_bus` | `MultitrackEditor.new_bus` | `MultitrackEditor.newBus` | **api** — `new_bus(track, send=, name=)`; in the mixer, the **+** under a strip's sends > *New bus* |
| `multitrack` | `rename_track` | `MultitrackEditor.rename_track` | `MultitrackEditor.renameTrack` | **api** — `rename_track(track, name)`; a header's name typed over after a double click; an empty name gives the kind's default (`Track N`, `Group N`, `Folder N`) |
| `multitrack` | `comment_track` | `MultitrackEditor.comment_track` | `MultitrackEditor.commentTrack` | **api** — `comment_track(track, comment)`; the inspector's *Comment* over the track held; on the structure, `Track.comment` |
| `multitrack` | `add_track` | `MultitrackEditor.add_track` | `MultitrackEditor.addTrack` | **api** — `add_track(beside, below=)`; a track beside another at its level: above it, or below it and what it holds, in its group (a track's menu's *New Track*); on the structure, `multitrack.tracks.add()` |
| `multitrack` | `add_notes_track` | `MultitrackEditor.add_notes_track` | `MultitrackEditor.addNotesTrack` | **api** — `add_notes_track(beside=, below=)`; placed as `add_track`'s, or under them all: a track with the server's own instrument, which records notes |
| `multitrack` | `add_notes` | `MultitrackEditor.add_notes` | `MultitrackEditor.addNotes` | **api** — `add_notes(track=, start=, end=)`; an empty box of notes on the track held, over the time range or a bar from the mark on; answers its source |
| `multitrack` | `make_group` | `MultitrackEditor.make_group` | `MultitrackEditor.makeGroup` | **api** — `make_group(tracks, name=, beside=, below=)`; the tracks held, or an empty group with none (beside a track with `beside`), summed through a bus of its own; on the structure, `Track.folder`, `Track.children` and `Track.route_children` |
| `multitrack` | `make_folder` | `MultitrackEditor.make_folder` | `MultitrackEditor.makeFolder` | **api** — `make_folder(tracks, name=, beside=, below=)`; a group that does not sum: the tracks held, or an empty folder with none (beside a track with `beside`); on the structure, `Track.folder` and `Track.children` |
| `multitrack` | `set_folder` | `MultitrackEditor.set_folder` | `MultitrackEditor.setFolder` | **api** — `set_folder(tracks, folder)`; with no folder, each track taken out of the one that holds it; on the structure, `Track.children` |
| `multitrack` | `folder_sum` | `MultitrackEditor.folder_sum` | `MultitrackEditor.folderSum` | **api** — `folder_sum(folder, sum=)`; a folder made a group (on: a bus feeds it and its tracks go to it) or a group made a folder (off: no strip); on the structure, `Track.route_children` and `Track.feed` |
| `multitrack` | `fold` | `MultitrackEditor.fold`, `MultitrackEditor.folded` | `MultitrackEditor.fold`, `MultitrackEditor.folded` | **api** — `fold(folder, folded=)`; the window's state, no edit; with no folder, every folder |
| `multitrack` | `strip_section` | `MultitrackEditor.strip_section`, `MultitrackEditor.strip_sections` | `MultitrackEditor.stripSection`, `MultitrackEditor.stripSections` | **api** — `strip_section(owner, section=)`; the window's state, no edit: a strip's input, effects or sends open over its fader in the mixer, or its fader again with none |
| `multitrack` | `folder_view` | `MultitrackEditor.folder_view`, `MultitrackEditor.summed` | `MultitrackEditor.folderView`, `MultitrackEditor.summed` | **api** — `folder_view(folder, view=)`; the window's state, no edit: a group's or a folder's row shows its sum or its minimap |
| `multitrack` | `measure_sum` | `MultitrackEditor.measure_sum`, `MultitrackEditor.measured` | `MultitrackEditor.measureSum`, `MultitrackEditor.measured` | **api** — `measure_sum(folder)`; the mix that reaches a group or a folder, rendered to a file of the window's own and drawn on its row, no edit |
| `multitrack` | `hold_tracks` | `MultitrackEditor.hold_tracks`, `MultitrackEditor.held_tracks` | `MultitrackEditor.holdTracks`, `MultitrackEditor.heldTracks` | **api** — `hold_tracks(tracks)`; held by their headers and brought into view, no edit |
| `multitrack` | `move_tracks` | `MultitrackEditor.move_tracks` | `MultitrackEditor.moveTracks` | **api** — `move_tracks(tracks, before=)`; before a track and in its folder, or after every other with none |
| `multitrack` | `hide_tracks` | `MultitrackEditor.hide_tracks` | `MultitrackEditor.hideTracks` | **api** — `hide_tracks(tracks, hidden=)`; on the structure, `Track.hidden` |
| `multitrack` | `show_every_track` | `MultitrackEditor.show_every_track` | `MultitrackEditor.showEveryTrack` | **api** — on the structure, `Track.hidden` |
| `multitrack` | `solo_safe` | `MultitrackEditor.solo_safe` | `MultitrackEditor.soloSafe` | **api** — on the structure, `Track.solo_safe` |
| `multitrack` | `set_meter_tap` | `MultitrackEditor.set_meter_tap` | `MultitrackEditor.setMeterTap` | **api** — `set_meter_tap(track, tap)`; on the structure, `Track.meter_tap` |
| `multitrack` | `set_master_width` | `MultitrackEditor.set_master_width` | `MultitrackEditor.setMasterWidth` | **api** — `set_master_width(channels)`; on the structure, `Multitrack.channels` |
| `multitrack` | `make_link` | `MultitrackEditor.make_link` | `MultitrackEditor.makeLink` | **api** — `make_link(tracks, name=, edit=, mix=, relative=)`; on the structure, `Multitrack.links` and `Multitrack.add_link` (`addLink`) |
| `multitrack` | `set_link` | `MultitrackEditor.set_link` | `MultitrackEditor.setLink` | **api** — on the structure, a `LinkSet` of `Multitrack.links`; in the mixer, the toggles of its row |
| `multitrack` | `remove_link` | `MultitrackEditor.remove_link` | `MultitrackEditor.removeLink` | **api** — on the structure, `Multitrack.links` |
| `multitrack` | `make_vca` | `MultitrackEditor.make_vca` | `MultitrackEditor.makeVca` | **api** — on the structure, a track and `Multitrack.add_link(tracks, vca=)` |
| `multitrack` | `quick_link` | `MultitrackEditor.quick_link` | `MultitrackEditor.quickLink` | **api** — a switch: `quick_link = True`; on the web `setQuickLink(true)`; the window's, never stored |
| `multitrack` | `toggle_panel:tracks` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("tracks")`, the list of the tracks; a row chosen is `hold_tracks`, one dragged `move_tracks`, its check `hide_tracks` and the button `show_every_track` |
| `multitrack` | `toggle_panel:sources` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("sources")`, the list of the sources; its rows dragged onto the tracks are `place(sources, at=, track=)`, and what its inspector shows is `file_info(source)` (`fileInfo`) |
| `multitrack` | `analyze` | `MultitrackEditor.analyze` | `MultitrackEditor.analyze` | **api** — `analyze(source)`, the source chosen in the list in the window |
| `multitrack` | `place_sources` | `MultitrackEditor.place` | `MultitrackEditor.place` | **api** — `place(sources, at=, track=)`; in the window, the sources chosen in the list, at the position cursor and from the track held down |
| `multitrack` | `open_source` | `MultitrackEditor.open_source` | `MultitrackEditor.openSource` | **api** — `open_source(source)`: a sound file in the audio editor, a sequence in the roll |
| `multitrack` | `select_source_boxes` | `MultitrackEditor.select_source_boxes` | `MultitrackEditor.selectSourceBoxes` | **api** — `select_source_boxes(sources)`, the boxes that read them held |
| `multitrack` | `find_source` | `MultitrackEditor.find_source` | `MultitrackEditor.findSource` | **api** — `find_source(source, path)`, a source whose file is missing read from where it is now, and the missing ones beside it; in the window, a dialog asks for the file |
| `multitrack` | `remove_sources` | `MultitrackEditor.remove_sources` | `MultitrackEditor.removeSources` | **api** — `remove_sources(sources, boxes=)`; in the window, a source in use asks first |
| `multitrack` | `select_unused_sources` | `MultitrackEditor.select_unused_sources` | `MultitrackEditor.selectUnusedSources` | **api** — the sources nothing reads chosen in the list |
| `multitrack` | `remove_unused_sources` | `MultitrackEditor.remove_unused_sources` | `MultitrackEditor.removeUnusedSources` | **api** — the sources nothing reads taken out of the multitrack |
| `multitrack` | `render` | `MultitrackEditor.render` | `MultitrackEditor.render` | **api** — `render(scope=, tap=, destination=, originals=, tail=, tracks=, regions=, span=, path=, format=)`; in the window, a form over the four axes, then the file or the folder for one that writes files |
| `multitrack` | `mixdown` | `MultitrackEditor.mixdown` | `MultitrackEditor.mixdown` | **api** — `mixdown(path, tail=, format=, sample_rate=, dither=)`; in the window, the render's form over a mixdown's axes |
| `multitrack` | `stems` | `MultitrackEditor.stems` | `MultitrackEditor.stems` | **api** — `stems(folder, tracks=, format=, sample_rate=, dither=, container=)`; in the window, the render's form over the tracks of the boxes held, every track with none |
| `multitrack` | `render_in_place` | `MultitrackEditor.render_in_place` | `MultitrackEditor.renderInPlace` | **api** — `render_in_place(regions, tap=)`; in the window, the render's form over the boxes held |
| `multitrack` | `glue` | `MultitrackEditor.glue` | `MultitrackEditor.glue` | **api** — `glue(regions)`, the boxes held in the window |
| `multitrack` | `freeze` | `MultitrackEditor.freeze` | `MultitrackEditor.freeze` | **api** — `freeze(track, tail=)`; in the window, a track's menu's *Freeze* (a group's freezes what it holds) or the track of the box held; on the structure, `Track.frozen` |
| `multitrack` | `unfreeze` | `MultitrackEditor.unfreeze` | `MultitrackEditor.unfreeze` | **api** — `unfreeze(track)`; a track's menu's *Unfreeze*, a group's unfreezing what it holds |
| `multitrack` | `clear_processes` | `MultitrackEditor.clear_processes` | `MultitrackEditor.clearProcesses` | **api** — `clear_processes(region)`, the box held in the window; what `process(region, processes)` applied, read as `Region.processes`, and in the effects' panel the chain of the box's processes |
| `multitrack` | `track_timebase_time` | `MultitrackEditor.track_timebase` | `MultitrackEditor.trackTimebase` | **api** — `track_timebase("time", tracks=)`; on the structure, `Track.timebase` |
| `multitrack` | `track_timebase_beats` | `MultitrackEditor.track_timebase` | `MultitrackEditor.trackTimebase` | **api** — `track_timebase("beats")` |
| `multitrack` | `track_timebase_stretched` | `MultitrackEditor.track_timebase` | `MultitrackEditor.trackTimebase` | **api** — `track_timebase("stretched")` |
| `multitrack` | `record_inputs` | `MultitrackEditor.record_inputs` | `MultitrackEditor.recordInputs` | **api** — `record_inputs(track, inputs)`, counted from zero; the window's form counts from one; on the structure, `Track.record_inputs` |
| `multitrack` | `midi_input` | `MultitrackEditor.midi_input` | `MultitrackEditor.midiInput` | **api** — `midi_input(track, name=)`, every input with none given; on the structure, `Track.midi_input`; the inputs there are, `GuiHost.midi_inputs` |
| `multitrack` | `midi_output` | `MultitrackEditor.midi_output` | `MultitrackEditor.midiOutput` | **api** — `midi_output(track, name=)`, its instrument with none given; on the structure, `Track.midi_output`; the outputs there are, `GuiHost.midi_outputs` |
| `multitrack` | `midi_ports` | — | — | **n/a** — the program's fixed ports, the host's window of the preferences at its MIDI section; a client names them with `GuiHost.set_preferences({"midi": {"inputs": [...], "outputs": [...]}})` (`setPreferences`), and `verb("midi_ports")` shows the window |
| `multitrack` | `region_midi_output` | `MultitrackEditor.region_midi_output` | `MultitrackEditor.regionMidiOutput` | **api** — `region_midi_output(name=, regions=)`, their track's with none given; read as `Region.midi_output` |
| `multitrack` | `automation_off` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("off", tracks=)`; on the structure, `Track.automation_mode` |
| `multitrack` | `automation_read` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("read")` |
| `multitrack` | `automation_touch` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("touch")`: a hand on a control a curve moves writes while it holds it |
| `multitrack` | `automation_latch` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("latch")`: from the first touch until the transport stops |
| `multitrack` | `automation_write` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("write")`: what is held writes from play to stop |
| `multitrack` | `automation_trim` | `MultitrackEditor.automation_mode` | `MultitrackEditor.automationMode` | **api** — `automation_mode("trim")`: a hand writes into the trim curve |
| `multitrack` | `save_template` | `MultitrackEditor.save_template` | `MultitrackEditor.saveTemplate` | **api** — `save_template(track, path, curves=)`; no edit |
| `multitrack` | `add_from_template` | `MultitrackEditor.add_from_template` | `MultitrackEditor.addFromTemplate` | **api** — `add_from_template(path, after=, name=)` |
| `multitrack` | `take_snapshot` | `MultitrackEditor.take_snapshot` | `MultitrackEditor.takeSnapshot` | **api** — `take_snapshot(name=)`; on the structure, `Multitrack.snapshots` |
| `multitrack` | `recall_snapshot` | `MultitrackEditor.recall_snapshot` | `MultitrackEditor.recallSnapshot` | **api** — `recall_snapshot(snapshot=, attributes=)`; the menu's recalls the last |
| `multitrack` | `remove_snapshot` | `MultitrackEditor.remove_snapshot` | `MultitrackEditor.removeSnapshot` | **api** — `remove_snapshot(snapshot)` |
| `multitrack` | `add_section` | `MultitrackEditor.add_section` | `MultitrackEditor.addSection` | **api** — `add_section(start, end, name=)`, over the selection in the window; on the structure, `Multitrack.sections` and `Multitrack.add_section` (`addSection`) |
| `multitrack` | `copy_section` | `MultitrackEditor.copy_section` | `MultitrackEditor.copySection` | **api** — `copy_section(section, to=)`, the section under the position cursor copied there in the window |
| `multitrack` | `delete_section` | `MultitrackEditor.delete_section` | `MultitrackEditor.deleteSection` | **api** — `delete_section(section)` |
| `multitrack` | `set_chain` | `MultitrackEditor.set_chain` | `MultitrackEditor.setChain` | **api** — `set_chain(sections)`; on the structure, `Multitrack.chain` |
| `multitrack` | `play_chain` | `MultitrackEditor.play_chain` | `MultitrackEditor.playChain` | **api** — `play_chain()`, whether a pass over no selection plays the chain of sections; the window's switch and no edit |
| `multitrack` | `flatten_chain` | `MultitrackEditor.flatten_chain` | `MultitrackEditor.flattenChain` | **api** — `flatten_chain()` |
| `multitrack` | `curve_enable` | `MultitrackEditor.enable_curve` | `MultitrackEditor.enableCurve` | **api** — `enable_curve(curve, enabled=)`, a curve of a track, a box or the master; in the window, the `A` of a curve's row, its menu's *Curve Active* or a menu's *Active Curves*, or the curves held, else those shown on the tracks held; on the structure, `Automation.enabled` |
| `multitrack` | `curve_arm` | `MultitrackEditor.arm_curve`, `MultitrackEditor.curves_armed` | `MultitrackEditor.armCurve`, `MultitrackEditor.curvesArmed` | **api** — `arm_curve(curve, on=)`, a track's curve that a hand on its control writes into while the multitrack plays; the window's state, apart from `arm`, which is what a recording writes on; in the window, the `W` of a curve's row; `curves_armed` reads them |
| `multitrack` | `curve_remove` | `MultitrackEditor.remove_curve` | `MultitrackEditor.removeCurve` | **api** — `remove_curve(curve)`; in the window, a curve's row's *Remove Curve* or a menu's |
| `multitrack` | `add_trim` | `MultitrackEditor.add_trim` | `MultitrackEditor.addTrim` | **api** — `add_trim(curve)`, the curves shown on the tracks held in the window; on the structure, `Automation.trim` |
| `multitrack` | `coalesce_trims` | `MultitrackEditor.coalesce_trims` | `MultitrackEditor.coalesceTrims` | **api** — `coalesce_trims(curve)` |
| `multitrack` | `make_curve_region` | `MultitrackEditor.make_curve_region` | `MultitrackEditor.makeCurveRegion` | **api** — `make_curve_region(curve, start, end)`, over the selection on the curves shown in the window; on the structure, `Automation.regions` |
| `multitrack` | `copy_curve_regions` | `MultitrackEditor.copy_curve_regions` | `MultitrackEditor.copyCurveRegions` | **api** — `copy_curve_regions(regions, to, into=)`, to the position cursor in the window |
| `multitrack` | `link_curve_regions` | `MultitrackEditor.link_curve_regions` | `MultitrackEditor.linkCurveRegions` | **api** — `link_curve_regions(regions)` |
| `multitrack` | `unlink_curve_regions` | `MultitrackEditor.unlink_curve_regions` | `MultitrackEditor.unlinkCurveRegions` | **api** — `unlink_curve_regions(regions)` |
| `multitrack` | `dissolve_curve_regions` | `MultitrackEditor.dissolve_curve_regions` | `MultitrackEditor.dissolveCurveRegions` | **api** — `dissolve_curve_regions(regions)` |
| `multitrack` | `promote` | `MultitrackEditor.promote` | `MultitrackEditor.promote` | **api** — `promote(lane, start, end)` |
| `multitrack` | `play_lane` | `MultitrackEditor.play_lane` | `MultitrackEditor.playLane` | **api** — `play_lane(lane)`; the menu's plays the next lane of the track held; on the structure, `Track.active` |
| `multitrack` | `next_alternate` | `MultitrackEditor.next_alternate` | `MultitrackEditor.nextAlternate` | **api** — `next_alternate(region=)`, the box held in the window; the takes over the same span are its alternates |
| `multitrack` | `move_seam` | `MultitrackEditor.move_seam` | `MultitrackEditor.moveSeam` | **api** — `move_seam(track, at, to)` |
| `multitrack` | `explode_lanes` | `MultitrackEditor.explode_lanes` | `MultitrackEditor.explodeLanes` | **api** — `explode_lanes(track)` |
| `multitrack` | `collapse_tracks` | `MultitrackEditor.collapse_tracks` | `MultitrackEditor.collapseTracks` | **api** — `collapse_tracks(tracks)` |
| `multitrack` | `crop_to_comp` | `MultitrackEditor.crop_to_comp` | `MultitrackEditor.cropToComp` | **api** — `crop_to_comp(track)` |
| `multitrack` | `show_lanes` | `MultitrackEditor.show_lanes`, `MultitrackEditor.lanes_shown` | `MultitrackEditor.showLanes`, `MultitrackEditor.lanesShown` | **api** — `show_lanes(track, shown=)`; the window's state, kept in the file's view, no edit |
| `multitrack` | `view_wave` | `MultitrackEditor.view_wave` | `MultitrackEditor.viewWave` | **api** |
| `multitrack` | `view_spectrogram` | `MultitrackEditor.view_spectrogram` | `MultitrackEditor.viewSpectrogram` | **api** |
| `notes` | `stop_at_end` | `NotesEditor.stop_at_end` | `NotesEditor.stopAtEnd` | **api** |
| `notes` | `metronome` | `NotesEditor.metronome` | `NotesEditor.metronome` | **api** |
| `notes` | `record` | `NotesEditor.record`, `NotesEditor.recording` | `NotesEditor.record`, `NotesEditor.recording` | **api** — what is played at the MIDI input, and the same verb ends it; `recording` reads whether one is being written |
| `notes` | `arm` | `NotesEditor.arm`, `NotesEditor.armed` | `NotesEditor.arm`, `NotesEditor.armed` | **api** — `arm(on=)`, the other state with none given; the window's state, no edit; `armed` reads it |
| `notes` | `midi_input` | `NotesEditor.set_midi_input`, `NotesEditor.midi_input` | `NotesEditor.setMidiInput`, `NotesEditor.midiInput` | **api** — the input by name, every one with none given; the window's state, no edit; `midi_input` reads it |
| `notes` | `midi_output` | `NotesEditor.set_midi_output`, `NotesEditor.midi_output` | `NotesEditor.setMidiOutput`, `NotesEditor.midiOutput` | **api** — the output by name, the notes' instruments with none given; the window's state, no edit; `midi_output` reads it |
| `notes` | `midi_ports` | — | — | **n/a** — as the multitrack's |
| `notes` | `settings_default` | — | — | **n/a** — the display settings made what a new roll starts with, a choice of the reader's for every window; a client sets the same with `GuiHost.set_preferences` (`setPreferences`), and `verb("settings_default")` makes it |
| `notes` | `show_panel` | `HostedEditor.show_panel` | `HostedEditor.showPanel` | **api** — `show_panel(name)`: a panel of the window shown by its name, which `panels` lists with whether each is shown; a name the window has none by is refused |
| `notes` | `hide_panel` | `HostedEditor.hide_panel` | `HostedEditor.hidePanel` | **api** — `hide_panel(name)`, as its close mark |
| `notes` | `toggle_panel` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel(name)`, as its View menu entry; each entry is a row of its own below |
| `notes` | `monophonic` | `NotesEditor.monophonic` | `NotesEditor.monophonic` | **api** — a switch: `monophonic = True`; on the web `setMonophonic(true)` |
| `notes` | `keep_to_box` | `NotesEditor.keep_to_box` | `NotesEditor.keepToBox` | **api** — a switch: `keep_to_box = False`; on the web `setKeepToBox(false)`; refused by a roll opened from no box |
| `notes` | `toggle_panel:events` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("events")`, the inspector of the selected notes and the list of the events |
| `notes` | `toggle_panel:display` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("display")`, the display settings; the settings themselves are `NotesEditor.display` and `set_display` (`display()`, `setDisplay`) |
| `notes` | `toggle_panel:markers` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("markers")`, the list of the time ruler's markers; what it edits is `Sequence.markers` |
| `notes` | `toggle_panel:tempo` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("tempo")`, the changes of the tempo and the meter as a list; its buttons and its fields are the four verbs below |
| `notes` | `set_tempo` | `Counting.set_tempo` | `Counting.setTempo` | **api** — `set_tempo(tempo, beat)` in beats a second, at the position cursor with no `beat`; `ramp` and `to` ramp and move the change there |
| `notes` | `remove_tempo` | `Counting.remove_tempo` | `Counting.removeTempo` | **api** — `remove_tempo(beat)` |
| `notes` | `set_meter` | `Counting.set_meter` | `Counting.setMeter` | **api** — `set_meter(beats, unit, beat)`, from the bar that holds `beat` on; refused by a sequence written as notation, whose meters are its page's |
| `notes` | `remove_meter` | `Counting.remove_meter` | `Counting.removeMeter` | **api** — `remove_meter(beat)` |
| `notes` | `toggle_panel:history` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("history")`, the entries of the history as a list; a row chosen is `go_to_state` |
| `notes` | `unjoin` | `NotesEditor.unjoin` | `NotesEditor.unjoin` | **api** |
| `notes` | `step_up` | `NotesEditor.step_up` | `NotesEditor.stepUp` | **api** |
| `notes` | `step_down` | `NotesEditor.step_down` | `NotesEditor.stepDown` | **api** |
| `notes` | `octave_up` | `NotesEditor.octave_up` | `NotesEditor.octaveUp` | **api** |
| `notes` | `octave_down` | `NotesEditor.octave_down` | `NotesEditor.octaveDown` | **api** |
| `notes` | `select_pitch` | `NotesEditor.select_pitch` | `NotesEditor.selectPitch` | **api** |
| `notes` | `select_channel` | `NotesEditor.select_channel` | `NotesEditor.selectChannel` | **api** |
| `notes` | `select_voice` | `NotesEditor.select_voice` | `NotesEditor.selectVoice` | **api** |
| `notes` | `select_staff` | `NotesEditor.select_staff` | `NotesEditor.selectStaff` | **api** |
| `notes` | `tool_select` | `NotesEditor.tool` | `NotesEditor.tool` | **api** — `tool = "select"`; on the web `setTool("select")` |
| `notes` | `tool_draw` | `NotesEditor.tool` | `NotesEditor.tool` | **api** — `tool = "draw"`; on the web `setTool("draw")` |
| `notes` | `tool_erase` | `NotesEditor.tool` | `NotesEditor.tool` | **api** — `tool = "erase"`; on the web `setTool("erase")` |
| `notes` | `tool_split` | `NotesEditor.tool` | `NotesEditor.tool` | **api** — `tool = "split"`; on the web `setTool("split")` |
| `notes` | `tool_stretch` | `NotesEditor.tool` | `NotesEditor.tool` | **api** — `tool = "stretch"`; on the web `setTool("stretch")` |
| `notes` | `channel_all` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = None`; on the web `setChannel(null)` |
| `notes` | `channel_1` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 0` |
| `notes` | `channel_2` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 1` |
| `notes` | `channel_3` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 2` |
| `notes` | `channel_4` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 3` |
| `notes` | `channel_5` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 4` |
| `notes` | `channel_6` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 5` |
| `notes` | `channel_7` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 6` |
| `notes` | `channel_8` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 7` |
| `notes` | `channel_9` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 8` |
| `notes` | `channel_10` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 9` |
| `notes` | `channel_11` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 10` |
| `notes` | `channel_12` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 11` |
| `notes` | `channel_13` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 12` |
| `notes` | `channel_14` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 13` |
| `notes` | `channel_15` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 14` |
| `notes` | `channel_16` | `NotesEditor.channel` | `NotesEditor.channel` | **api** — `channel = 15` |
| `notes` | `curve_cc1` | `NotesEditor.add_curve` | `NotesEditor.addCurve` | **api** — `add_curve("cc1")` |
| `notes` | `curve_cc11` | `NotesEditor.add_curve` | `NotesEditor.addCurve` | **api** — `add_curve("cc11")` |
| `notes` | `curve_bend` | `NotesEditor.add_curve` | `NotesEditor.addCurve` | **api** — `add_curve("bend")` |
| `notes` | `curve_pressure` | `NotesEditor.add_curve` | `NotesEditor.addCurve` | **api** — `add_curve("pressure")` |
| `notes` | `note_bend` | `NotesEditor.add_note_curve` | `NotesEditor.addNoteCurve` | **api** — `add_note_curve("bend")` |
| `notes` | `note_pressure` | `NotesEditor.add_note_curve` | `NotesEditor.addNoteCurve` | **api** — `add_note_curve("pressure")` |
| `notes` | `note_timbre` | `NotesEditor.add_note_curve` | `NotesEditor.addNoteCurve` | **api** — `add_note_curve("timbre")` |
| `notes` | `curve_remove` | `NotesEditor.remove_curve` | `NotesEditor.removeCurve` | **api** |
| `notes` | `notation_mode` | `NotesEditor.notation_mode` | `NotesEditor.notationMode` | **api** — `notation_mode(on, meter=..., key=..., ...)`; the window's entry goes to the other mode, asking in its dialog what the page needs and the sequence does not say |
| `notes` | `convert_midi1` | `NotesEditor.to_midi` | `NotesEditor.toMidi` | **api** — `to_midi("1.0")` answers the copy |
| `notes` | `convert_mpe` | `NotesEditor.to_midi` | `NotesEditor.toMidi` | **api** — `to_midi("mpe")` |
| `notes` | `convert_midi2` | `NotesEditor.to_midi` | `NotesEditor.toMidi` | **api** — `to_midi("2.0")` |
| `notes` | `convert_events` | `NotesEditor.to_events` | `NotesEditor.toEvents` | **api** — answers the copy |
| `notes` | `show_system` | `NotesEditor.scope` | `NotesEditor.scope` | **api** — `scope = "system"`; on the web `setScope("system")` |
| `notes` | `show_part` | `NotesEditor.scope` | `NotesEditor.scope` | **api** — `scope = ("part", n)` |
| `notes` | `show_staff` | `NotesEditor.scope` | `NotesEditor.scope` | **api** — `scope = ("staff", n)` |
| `notes` | `staff_up` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff - 1, v)` |
| `notes` | `staff_down` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff + 1, v)` |
| `notes` | `voice_1` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff, 0)` |
| `notes` | `voice_2` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff, 1)` |
| `notes` | `voice_3` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff, 2)` |
| `notes` | `voice_4` | `NotesEditor.voice` | `NotesEditor.voice` | **api** — `voice = (staff, 3)` |
| `notes` | `color_voice` | `NotesEditor.color_by` | `NotesEditor.colorBy` | **api** — `color_by = "voice"`; on the web `setColorBy("voice")` |
| `notes` | `color_staff` | `NotesEditor.color_by` | `NotesEditor.colorBy` | **api** — `color_by = "staff"` |
| `notes` | `color_part` | `NotesEditor.color_by` | `NotesEditor.colorBy` | **api** — `color_by = "part"` |
| `notes` | `write_voices` | `NotesEditor.writing` | `NotesEditor.writing` | **api** — `writing = "voices"`; on the web `setWriting("voices")` |
| `notes` | `write_ties` | `NotesEditor.writing` | `NotesEditor.writing` | **api** — `writing = "ties"` |
| `notes` | `slur` | `NotesEditor.slur` | `NotesEditor.slur` | **api** |
| `notes` | `slur_join` | `NotesEditor.slur_join` | `NotesEditor.slurJoin` | **api** |
| `notes` | `tie` | `NotesEditor.tie` | `NotesEditor.tie` | **api** |
| `notes` | `staccato` | `NotesEditor.staccato` | `NotesEditor.staccato` | **api** |
| `notes` | `tenuto` | `NotesEditor.tenuto` | `NotesEditor.tenuto` | **api** |
| `notes` | `accent` | `NotesEditor.accent` | `NotesEditor.accent` | **api** |
| `notes` | `marcato` | `NotesEditor.marcato` | `NotesEditor.marcato` | **api** |
| `notes` | `breath` | `NotesEditor.breath` | `NotesEditor.breath` | **api** |
| `notes` | `pedal` | `NotesEditor.pedal` | `NotesEditor.pedal` | **api** |
| `notes` | `dynamic_pp` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("pp")` |
| `notes` | `dynamic_p` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("p")` |
| `notes` | `dynamic_mp` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("mp")` |
| `notes` | `dynamic_mf` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("mf")` |
| `notes` | `dynamic_f` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("f")` |
| `notes` | `dynamic_ff` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic("ff")` |
| `notes` | `dynamic_none` | `NotesEditor.dynamic` | `NotesEditor.dynamic` | **api** — `dynamic(None)`; on the web `dynamic(null)` |
| `score` | `midi_output` | `ScoreEditor.set_midi_output`, `ScoreEditor.midi_output` | `ScoreEditor.setMidiOutput`, `ScoreEditor.midiOutput` | **api** — as the roll's |
| `score` | `midi_ports` | — | — | **n/a** — as the multitrack's |
| `score` | `show_panel` | `HostedEditor.show_panel` | `HostedEditor.showPanel` | **api** — `show_panel(name)`: a palette shown by its name (`notes`, `accidentals`, `articulations`, ...), which `panels` lists with whether each is shown; a name the window has none by is refused |
| `score` | `hide_panel` | `HostedEditor.hide_panel` | `HostedEditor.hidePanel` | **api** — `hide_panel(name)`, as a palette's close mark |
| `score` | `toggle_panel` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel(name)`, as its entry of View > Palettes |
| `score` | `toggle_panel:history` | `HostedEditor.toggle_panel` | `HostedEditor.togglePanel` | **api** — `toggle_panel("history")`, the entries of the history as a list; a row chosen is `go_to_state` |
| `score` | `stop_at_end` | `ScoreEditor.stop_at_end` | `ScoreEditor.stopAtEnd` | **api** |
| `score` | `metronome` | `ScoreEditor.metronome` | `ScoreEditor.metronome` | **api** |
| `score` | `entry` | `ScoreEditor.entry` | `ScoreEditor.entry` | **api** |
| `score` | `delete` | `ScoreEditor.delete` | `ScoreEditor.delete` | **api** |
| `score` | `deselect` | `ScoreEditor.select` | `ScoreEditor.select` | **api** — with no elements |
| `score` | `select_left` | `ScoreEditor.select_left` | `ScoreEditor.selectLeft` | **api** |
| `score` | `select_right` | `ScoreEditor.select_right` | `ScoreEditor.selectRight` | **api** |
| `score` | `step_up` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(1)` |
| `score` | `step_down` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(-1)` |
| `score` | `octave_up` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(7)` |
| `score` | `octave_down` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(-7)` |
| `score` | `tuplet_2` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(2)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_3` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(3)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_4` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(4)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_5` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(5)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_6` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(6)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_7` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(7)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_8` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(8)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `tuplet_9` | `ScoreEditor.tuplet` | `ScoreEditor.tuplet` | **api** — `tuplet(9)`; any other number, and a proportion of its own, `tuplet(count, numbase)` |
| `score` | `value_64th` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 64)` |
| `score` | `value_32nd` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 32)` |
| `score` | `value_16th` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 16)` |
| `score` | `value_eighth` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 8)` |
| `score` | `value_quarter` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 4)` |
| `score` | `value_half` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 2)` |
| `score` | `value_whole` | `ScoreEditor.value` | `ScoreEditor.value` | **api** — `value = (1, 1)` |
| `score` | `dot` | `ScoreEditor.dotted` | `ScoreEditor.dotted` | **api** |
| `note_entry` | `entry` | `ScoreEditor.entry` | `ScoreEditor.entry` | **api** |
| `note_entry` | `entry_off` | `ScoreEditor.entry` | `ScoreEditor.entry` | **api** — `entry = False` |
| `note_entry` | `pitch_a` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("A")` |
| `note_entry` | `pitch_b` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("B")` |
| `note_entry` | `pitch_c` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("C")` |
| `note_entry` | `pitch_d` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("D")` |
| `note_entry` | `pitch_e` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("E")` |
| `note_entry` | `pitch_f` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("F")` |
| `note_entry` | `pitch_g` | `ScoreEditor.write` | `ScoreEditor.write` | **api** — `write("G")` |
| `note_entry` | `chord_a` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("A")` |
| `note_entry` | `chord_b` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("B")` |
| `note_entry` | `chord_c` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("C")` |
| `note_entry` | `chord_d` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("D")` |
| `note_entry` | `chord_e` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("E")` |
| `note_entry` | `chord_f` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("F")` |
| `note_entry` | `chord_g` | `ScoreEditor.chord` | `ScoreEditor.chord` | **api** — `chord("G")` |
| `note_entry` | `cursor_left` | `ScoreEditor.cursor_left` | `ScoreEditor.cursorLeft` | **api** |
| `note_entry` | `cursor_right` | `ScoreEditor.cursor_right` | `ScoreEditor.cursorRight` | **api** |
| `note_entry` | `bar_left` | `ScoreEditor.bar_left` | `ScoreEditor.barLeft` | **api** |
| `note_entry` | `bar_right` | `ScoreEditor.bar_right` | `ScoreEditor.barRight` | **api** |
| `note_entry` | `staff_up` | `ScoreEditor.staff_up` | `ScoreEditor.staffUp` | **api** |
| `note_entry` | `staff_down` | `ScoreEditor.staff_down` | `ScoreEditor.staffDown` | **api** |
| `note_entry` | `step_up` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(1)` |
| `note_entry` | `step_down` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(-1)` |
| `note_entry` | `octave_up` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(7)` |
| `note_entry` | `octave_down` | `ScoreEditor.move` | `ScoreEditor.move` | **api** — `move(-7)` |
| `note_entry` | `voice_1` | `ScoreEditor.entry_voice` | `ScoreEditor.entryVoice` | **api** — `entry_voice(1)` |
| `note_entry` | `voice_2` | `ScoreEditor.entry_voice` | `ScoreEditor.entryVoice` | **api** — `entry_voice(2)` |
| `note_entry` | `voice_3` | `ScoreEditor.entry_voice` | `ScoreEditor.entryVoice` | **api** — `entry_voice(3)` |
| `note_entry` | `voice_4` | `ScoreEditor.entry_voice` | `ScoreEditor.entryVoice` | **api** — `entry_voice(4)` |
| `note_entry` | `enter_rest` | `ScoreEditor.enter_rest` | `ScoreEditor.enterRest` | **api** |
| `editor` | `close_tab` | — | — | **n/a** |
| `editor` | `open_project` | — | — | **n/a** |
| `editor` | `new_project` | — | — | **n/a** |
| `editor` | `close_project` | — | — | **n/a** |
| `editor` | `quit` | — | — | **n/a** |
| `editor` | `evaluate_line` | — | — | **n/a** |
| `editor` | `evaluate_block` | — | — | **n/a** |
| `editor` | `eval_paragraph` | — | — | **n/a** |
| `editor` | `interrupt` | — | — | **n/a** |
| `editor` | `restart` | — | — | **n/a** |
| `editor` | `environments` | — | — | **n/a** |
| `editor` | `clear_post` | — | — | **n/a** |
| `editor` | `show_project` | — | — | **n/a** |
| `editor` | `show_docs` | — | — | **n/a** |
| `editor` | `split_editor` | — | — | **n/a** |
| `editor` | `move_tab` | — | — | **n/a** |
| `editor` | `zoom_in` | — | — | **n/a** |
| `editor` | `zoom_out` | — | — | **n/a** |
| `editor` | `zoom_reset` | — | — | **n/a** |
| `editor` | `docs` | — | — | **n/a** |
| `editor` | `search_docs` | — | — | **n/a** |
| `editor` | `docs_folder` | — | — | **n/a** |
