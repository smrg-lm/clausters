//! The pure half of the notation layer -- the format-agnostic logic every
//! client shares, so a JS/wasm client rebinds it rather than reimplementing it.
//!
//! Three entry points, all wasm-safe and dependency-light:
//!
//! - [`svg_to_display_list`] walks a verovio SVG into a [`DisplayList`] -- a
//!   SMuFL glyph-outline table keyed by codepoint plus placed glyphs, staff
//!   lines, stems, fills and text in verovio page units, each carrying the MEI
//!   `xml:id` it was engraved from. The host tessellates that; it knows nothing
//!   about MEI or verovio, which is what lets one host renderer serve every
//!   client. The producer that feeds this walk is a *native* libverovio (the
//!   `clausters-verovio` crate) or a wasm verovio, both emitting the same SVG,
//!   so cross-client parity is structural.
//! - [`voice_to_mei`] lays a monophonic-per-slot [`Slot`] stream out into
//!   barred, tied MEI: the flat form a caller writes a line in by hand. A
//!   client's sequencing data is not reduced to it -- a sequence of events is
//!   read into a sheet by `clausters_document::events::transcription`, once,
//!   for every client.
//! - [`Score`] is the stateful, editable document: the order an edit is made
//!   in, when the layout has to be re-run and reloaded, and the undo stack of
//!   MEI snapshots. It drives an [`Engraver`] -- the port a binding implements,
//!   and the only part of the layer that differs between a native caller and a
//!   page.
//! - [`cursor_track`] folds the engraver's timemap ([`TimemapEntry`]) together
//!   with that geometry into the playhead's [`Cursor`] track, joining the two on
//!   the `xml:id` they share. Pure over data the engraver already produced, so
//!   every client's playhead lands on the same pixel.
//!
//! The **libverovio binding** is not here: it calls a C++ library and lives in
//! `clausters-verovio`, which implements [`Engraver`] over it. This crate is
//! only what compiles to wasm -- which is now the whole of the layer's logic,
//! the score model included, so a page runs the same state machine a window
//! does rather than a second one written in TypeScript.

mod admits;
mod any;
mod beams;
mod cursors;
mod edit;
mod interp;
mod layout;
mod mei;
mod model;
mod operators;
mod ops;
mod outlines;
mod pagetext;
mod passage;
mod played;
mod read;
mod said;
mod score;
mod svg;
mod tuplet;
mod unread;

pub use admits::{Admits, Part, admits};
pub use any::AnyEngraver;
pub use beams::{
    BEAM, HOWS as BEAM_HOWS, LOOSE, beam, by_hand, default_groups, set_beam_groups, settle,
};
pub use cursors::{Cursor, TimemapEntry, cursor_track};
pub use edit::{
    At, CLEFS, add_control, add_spanner, add_to_chord, delete, enter, insert, move_steps, onset,
    pitch_at, pitch_near, pitch_when, remove_control, remove_spanner, set_barline, set_break,
    set_clef, set_dur, set_groups, set_header, set_marks, set_page, set_pitches, set_staff,
    set_values, silence, tie, to_voice,
};
pub use interp::{
    Accent, Articulation, DynamicsAs, Interpretation, LevelPoint, Note, Performance, Played,
    StaffLevel, default_interpretation, heard_beats, heard_end, levels, measure_count, perform,
    performance, unroll,
};
pub use layout::{PAPERS, PageSetup, Paper, View, options as layout_options, paper};
pub use mei::{
    Attachment, CONTROLS, KEYS, MARKS, OCTAVES, ORNAMENTS, REPEAT_MARKS, SPANNERS, Slot,
    attachment_id, element_place, key_alteration, part_at, sheet_to_mei, sheet_to_mei_paged,
    sheet_to_mei_pages, voice_to_mei, voice_to_sheet,
};
pub use model::{
    Control, Grid, Group, Header, Item, Marks, Meter, Pitch, Sheet, Spanner, Staff, Step, Voice,
};
pub use operators::{
    concat, fill_measures, insert_measures, invert, invert_pitch, remove_measures, repeat,
    retrograde, set_ending, set_key, set_mark, set_meter, set_multirests, set_repeat, stack,
    stretch,
};
pub use ops::{Op, OpSpec, Span, apply, apply_all, catalog, default_steps, transpose_pitch};
pub use outlines::{glyph_char, specimen};
pub use pagetext::{
    FIELDS, Halign, NOTE, PAGE_NUMBER, Pages, Place, Region, Valign, default_place, field_id,
    field_of,
};
pub use passage::{excerpt, paste, pasted};
pub use played::{Written, written_out};
pub use read::{dropped, mei_to_sheet};
pub use said::{pitch_name, said, value_name};
pub use score::{
    Engraver, NoteEvent, Page, Score, engrave_options, item_id, measure_id, pitch_index,
};
pub use svg::{DisplayList, Prim, svg_to_display_list};
pub use tuplet::{TUPLET, TupletSpan, around, divide, scale_at, spans, spread};
pub use unread::is_mei;
