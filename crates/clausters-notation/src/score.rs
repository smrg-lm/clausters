//! The stateful, editable score: a document held open so it can be edited and
//! re-engraved against the same ids -- and the **engraver port** it drives.
//!
//! Engraving one-shot (load, draw, discard) needs no state. This is the other
//! one: the engraver stays open, so an edit lands on the very document the
//! display list was drawn from. The MEI `xml:id`s survive editing, which is what
//! lets a host keep its selection across the round trip -- the id the user
//! clicked still names the same note afterwards.
//!
//! **Why this lives in the core and not beside the engraver.** Everything here
//! is *logic*: which calls an edit is made of and in what order, when the
//! document has to be reloaded, and what an edit leaves to be recorded.
//! There is one of each of those, and both clients drive it -- a native caller
//! over libverovio, a page over the same engraver compiled to wasm. The part
//! that genuinely differs is only *how a call reaches verovio*, and that is the
//! whole of [`Engraver`].
//!
//! The port is deliberately **verovio's toolkit surface** rather than an
//! abstract notion of engraving: both implementations drive the same C wrapper
//! (`tools/c_wrapper.h` natively, the identical exports of the Emscripten build
//! in a page), so an abstraction over it would be a third vocabulary nobody
//! speaks.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    Cursor, DisplayList, Op, Sheet, TimemapEntry, apply_all, cursor_track, mei_to_sheet,
    sheet_to_mei, sheet_to_mei_paged, sheet_to_mei_pages, svg::system_starts, svg_to_display_list,
};

/// verovio's `keyDown` codes for the arrow keys (`vrvdef.h`): what moves a note
/// one diatonic step along the staff.
const KEY_UP: i32 = 38;
const KEY_DOWN: i32 = 40;

/// What a [`Score`] needs from an engraver, and the whole of what differs
/// between a native caller and a page.
///
/// Each method is one verovio toolkit call, named as the C wrapper names it.
/// An implementation does the crossing and nothing else: no ordering, no
/// caching, no recovery -- those are [`Score`]'s, once.
///
/// **Failure is a value, not an error type.** A crossing can fail for reasons
/// that are the caller's (unloadable data, an action verovio refuses) and for
/// reasons that are the binding's (a null toolkit, a JS exception), and the
/// state machine treats both the same way: it rolls back. Each implementation
/// keeps its own richer error where it has one.
pub trait Engraver {
    /// What [`Engraver::lock`] hands back -- a guard for the native library's
    /// FFI lock, or `()` where the engraver cannot be reached concurrently at
    /// all (a page has one thread).
    type Guard;

    /// Taken for the whole of one public [`Score`] operation, which is what
    /// makes a sequence of calls one atomic use of the engraver. A native
    /// binding returns its FFI lock's guard here -- libverovio has process-wide
    /// state, so two scores must not be inside it at once.
    fn lock(&self) -> Self::Guard;

    /// `vrvToolkit_loadData`: parse and lay out a score in any format the
    /// engraver auto-detects. `false` when it could not be read.
    fn load_data(&self, data: &str) -> bool;

    /// `vrvToolkit_renderToSVG`: the page as an SVG of glyph outlines and
    /// engraving strokes.
    fn render_svg(&self, page: i32) -> String;

    /// `vrvToolkit_getMEI`: the document as MEI, ids and all.
    fn mei(&self) -> String;

    /// `vrvToolkit_edit`: one editor action, as the JSON object verovio takes.
    /// `false` when it refused.
    fn edit(&self, action: &str) -> bool;

    /// `vrvToolkit_renderToTimemap`: the timemap JSON for the loaded document.
    fn timemap(&self, options: &str) -> String;

    /// `vrvToolkit_getMIDIValuesForElement`: what one element sounds as, or
    /// `None` when the engraver had nothing to say about it.
    fn midi_values(&self, xml_id: &str) -> Option<String>;

    /// `vrvToolkit_setOptions`: configure the layout -- the page, the margins,
    /// the breaks -- as the JSON object verovio takes. It takes effect at the
    /// next load. `false` when it refused, which is what an engraver that
    /// cannot be reconfigured answers.
    fn set_options(&self, _options: &str) -> bool {
        false
    }

    /// `vrvToolkit_getPageCount`: how many pages the loaded document was laid
    /// out into. One, for an engraver that does not say.
    fn page_count(&self) -> i32 {
        1
    }

    /// `vrvToolkit_getLog`: what the engraver logged as it read the document
    /// last loaded, a line each. Nothing, for an engraver that keeps no log.
    fn said(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The engraver's options for one page, as the JSON object it is configured
/// with -- `scale` (staff size), `page_width` (the page units a score wraps into
/// systems at) and whatever `extra` a caller merges over them.
///
/// Here rather than in a binding because these are what a page *looks like*,
/// and two clients configuring their engravers differently would draw the same
/// score two ways -- a display list that cannot be compared across clients, which
/// is the one thing the shared engraver was for. A caller passing non-object
/// JSON as `extra` has it ignored rather than refused.
pub fn engrave_options(scale: i32, page_width: i32, extra: Option<&str>) -> String {
    use serde_json::{Map, Value, json};
    let mut map: Map<String, Value> = json!({
        "scale": scale,
        "adjustPageHeight": true,
        "svgViewBox": true,
        "breaks": "auto",
        "pageWidth": page_width,
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    if let Some(extra) = extra
        && let Ok(Value::Object(m)) = serde_json::from_str::<Value>(extra)
    {
        map.extend(m);
    }
    Value::Object(map).to_string()
}

/// One engraving, in the three layers a client sends and plays.
///
/// The drawing layers are flattened in, so the serialized object is exactly the
/// display list plus `cursors`, `notes` and `said`: one JSON value carries the
/// whole page. All of them come out of a single engraving because they must --
/// the engraver mints fresh `xml:id`s on every load, so ids from two
/// engravings do not line up. The default is the page of no document.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Page {
    /// What the host draws: `vb`, `glyphs`, `prims`, `step`.
    #[serde(flatten)]
    pub draw: DisplayList,
    /// Where the playhead goes: the timemap folded into page geometry.
    pub cursors: Vec<Cursor>,
    /// What sounds: one event per note, in milliseconds and MIDI pitch. The
    /// client's own layer -- a driver plays it, the host never sees it.
    pub notes: Vec<NoteEvent>,
    /// **What each id on the page is, said** ([`crate::said`]): a note's
    /// pitch, value and measure, a measure's number, a mark's kind -- what a
    /// status bar shows for the element under the pointer. Empty for a
    /// document not written from the model.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub said: BTreeMap<String, String>,
}

/// One sounding note: onset `t` and `dur` in milliseconds, MIDI `pitch`, and the
/// MEI `id` that ties it to the primitive drawn for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoteEvent {
    pub t: f64,
    pub dur: f64,
    pub pitch: i32,
    pub id: String,
}

/// A loaded score, kept alive so it can be **edited** and re-engraved.
///
/// A **symbolic score** -- notation, held as MEI -- and not an OSC score, the
/// timed bundles an offline render runs, which share the word and nothing else.
///
/// Every edit runs the same three steps, because verovio needs all of them: the
/// editor action, then `commit` (which is what re-runs the layout -- an action
/// alone changes the document but leaves the drawing stale), then a reload of the
/// edited MEI. That last step looks redundant and is not: the MIDI/timemap cache
/// is *not* invalidated by an edit, so without it a transposed note keeps
/// sounding at its old pitch.
///
/// **Undo is neither verovio's nor this score's**: it is the editing
/// context's, which records an edit as the MEI it produced and puts a
/// previous one back through [`Score::load`], so a page joins the one order
/// every other structure is walked in. verovio's own stack could not serve
/// anyway: reloading the document to refresh those caches resets it, its
/// `canUndo`/`canRedo` are unreliable (a successful edit can leave `canUndo`
/// false) and `undo` on an empty stack crashes the process.
pub struct Score<E: Engraver> {
    engraver: E,
    /// The document as the **model**, read at open and kept in step with it.
    ///
    /// `None` when the document could not be read into one at all, which is a
    /// state and not a failure: the page still draws and still plays, and only
    /// the model's verbs are unavailable on it. A caller learns which it has
    /// from [`Score::sheet`].
    sheet: Option<Sheet>,
    /// Whether the page has been drawn since the last load. Editing a document
    /// that was loaded but never rendered **segfaults** natively (the editor
    /// reaches through drawing state the load does not build), and since every
    /// edit reloads, two edits in a row would hit exactly that.
    drawn: bool,
    /// The layout options last asked for ([`Score::relayout`]): what a page
    /// view puts back after laying the score out with its breaks written.
    options: Option<String>,
    /// What the document last loaded says that its reading does not
    /// ([`Score::unread`]).
    unread: Vec<String>,
}

impl<E: Engraver> Score<E> {
    /// Load `data` into `engraver` and keep the document open, or `None` when
    /// the engraver could not read it.
    ///
    /// Constructing the engraver -- a resource path, options, whatever the
    /// binding needs -- happens before this and belongs to the binding.
    pub fn open(engraver: E, data: &str) -> Option<Self> {
        let mut score = Self {
            engraver,
            sheet: None,
            drawn: false,
            options: None,
            unread: Vec::new(),
        };
        let read = {
            let _guard = score.engraver.lock();
            score.read_locked(data)
        };
        read.then_some(score)
    }

    /// **What the document last loaded says that the score does not**, in a
    /// reader's words, a clause each: an engraver leaves things out as it
    /// converts another format. Empty for a document in MEI.
    #[must_use]
    pub fn unread(&self) -> &[String] {
        &self.unread
    }

    /// This score engraved into a [`Page`] -- from the live document, so it
    /// reflects every edit applied so far.
    pub fn display_list(&mut self, page: i32) -> Page {
        let _guard = self.engraver.lock();
        self.page_locked(page)
    }

    /// **Every page, as one drawing**: the pages one under another with `gap`
    /// page units between them -- each inside a hairline frame, with `frame`,
    /// so the paper is seen -- and the cursors and the notes of the whole score.
    ///
    /// One drawing rather than one per page, because everything a hand does on
    /// a score is asked of the score: a selection runs across a page turn, a
    /// cursor sweeps through it, and a widget per page would make each of
    /// those a question about which widget.
    ///
    /// **A written page break turns the page** in a framed view, which the
    /// engraver does not do by itself: its cast-off turns a page where the
    /// paper is full and nowhere else, and only its `encoded` mode honours a
    /// written one. So a score that has one is laid out twice, every decision
    /// the engraver's: each run of pages from one page break to the next as a
    /// document of its own ([`sheet_to_mei_pages`]), to read where the
    /// engraver breaks it into systems and pages; then the one document with
    /// all of those breaks written ([`sheet_to_mei_paged`]), in `encoded`
    /// mode, which is the drawing -- one document, so a line across a page
    /// turn is drawn open at the edge on both sides, as the engraver draws one
    /// across a system, and every page carries its running elements. A system
    /// break written after an ending, which the engraver follows in that mode
    /// alone, is laid out the same way.
    pub fn pages(&mut self, gap: f64, frame: bool) -> Page {
        let _guard = self.engraver.lock();
        let runs = self
            .sheet
            .as_ref()
            .filter(|_| frame)
            .filter(|sheet| {
                let grid = &sheet.grid;
                (grid.breaks.iter()).any(|(m, kind)| kind == "page" || grid.breaks_after_ending(*m))
            })
            .and_then(|sheet| sheet_to_mei_pages(sheet).ok());
        let paged = runs.and_then(|runs| self.paged_locked(&runs));
        let pages = match paged {
            Some(pages) => pages,
            // one document: the engraver's count is the score's, and each
            // number still goes to its page's outer corner
            None => (1..=self.engraver.page_count().max(1))
                .map(|page| {
                    let mut drawn = svg_to_display_list(&self.engraver.render_svg(page));
                    drawn.number_page(page as usize);
                    drawn
                })
                .collect(),
        };
        let draw = DisplayList::stacked(pages, gap, frame);
        self.drawn = true;
        let ours = self.ours_locked();
        let (timemap, notes) = self.timing_locked(ours);
        let cursors = cursor_track(&draw, &timemap);
        let said = self.said_locked(&draw, ours);
        Page {
            draw,
            cursors,
            notes,
            said,
        }
    }

    /// **The pages of a score with written page breaks**, or `None` where the
    /// engraver could not lay them out so (the caller lays the document out
    /// as it is). The document is put back as it was, under the options it
    /// had.
    fn paged_locked(&mut self, runs: &[String]) -> Option<Vec<DisplayList>> {
        let sheet = self.sheet.clone()?;
        let held = self.mei_locked();
        // where the engraver breaks each run: every page opens on a page
        // turn and every other system on a system break, the score's first
        // measure on neither
        let mut breaks: Vec<(usize, String)> = Vec::new();
        for run in runs {
            if !self.engraver.load_data(run) {
                self.engraver.load_data(&held);
                return None;
            }
            for page in 1..=self.engraver.page_count().max(1) {
                let svg = self.engraver.render_svg(page);
                for (k, id) in system_starts(&svg).iter().enumerate() {
                    let Some(m) = measure_id(id).map(|(m, _)| m - 1).filter(|m| *m > 0) else {
                        continue;
                    };
                    let kind = if k == 0 { "page" } else { "system" };
                    breaks.push((m, kind.to_string()));
                }
            }
        }
        let mut written = sheet;
        written.grid.breaks = breaks;
        let pages = sheet_to_mei_paged(&written).ok().and_then(|mei| {
            if !self.engraver.set_options(r#"{"breaks": "encoded"}"#)
                || !self.engraver.load_data(&mei)
            {
                return None;
            }
            Some(
                (1..=self.engraver.page_count().max(1))
                    .map(|page| svg_to_display_list(&self.engraver.render_svg(page)))
                    .collect::<Vec<_>>(),
            )
        });
        // the options the score was laid out under, and its own document
        let restore = self
            .options
            .clone()
            .unwrap_or_else(|| r#"{"breaks": "auto"}"#.to_string());
        self.engraver.set_options(&restore);
        self.engraver.load_data(&held);
        let mut pages = pages?;
        for (index, page) in pages.iter_mut().enumerate() {
            page.number_page(index + 1);
        }
        Some(pages)
    }

    /// **The engraver's outlines for `codes`** -- SMuFL codepoints, in hex --
    /// as codepoint to the SVG path of its shape, in the font's units with `y`
    /// upward: the table a page carries, for symbols no page of this score may
    /// hold. A codepoint the font has no glyph for is absent from the answer.
    ///
    /// It is asked by engraving a [`specimen`](super::specimen) and putting
    /// the document back, so the model, the history and what is on the page
    /// are as they were; it costs two loads, and a caller keeps the answer.
    pub fn outlines(&mut self, codes: &[&str]) -> BTreeMap<String, String> {
        let _guard = self.engraver.lock();
        let held = self.mei_locked();
        let mut found = BTreeMap::new();
        if self.engraver.load_data(&super::specimen(codes)) {
            for page in 1..=self.engraver.page_count().max(1) {
                let drawn = svg_to_display_list(&self.engraver.render_svg(page));
                found.extend(drawn.glyphs.into_iter().filter(|(code, _)| {
                    codes.iter().any(|asked| asked.eq_ignore_ascii_case(code))
                }));
            }
        }
        self.load_locked(&held);
        found
    }

    /// How many pages the document is laid out into.
    pub fn page_count(&self) -> i32 {
        let _guard = self.engraver.lock();
        self.engraver.page_count().max(1)
    }

    /// **Lay the document out again under `options`** -- the engraver's own, as
    /// [`super::layout_options`] writes them -- keeping the document, the model
    /// and the history as they are: a page turned, a view switched, nothing
    /// edited. `false` when the engraver refused the options or the document.
    pub fn relayout(&mut self, options: &str) -> bool {
        let _guard = self.engraver.lock();
        let mei = self.mei_locked();
        if !self.engraver.set_options(options) {
            return false;
        }
        self.options = Some(options.to_string());
        self.load_locked(&mei)
    }

    /// The score as MEI, ids and all -- the format to persist, and what an
    /// editing context records a step of the score as.
    pub fn mei(&self) -> String {
        let _guard = self.engraver.lock();
        self.mei_locked()
    }

    /// Replace the document with `mei` -- **a state, not a step**.
    ///
    /// The door of the editing context, which keeps the order: it records a
    /// score's edit as the MEI it produced, and puts a previous one back
    /// through here. That is the same shape every other editable structure has
    /// -- an absolute payload, idempotent, carrying no direction -- and it is why
    /// a score joins an undo order that also holds curves, samples and notes.
    pub fn load(&mut self, mei: &str) -> bool {
        let _guard = self.engraver.lock();
        self.read_locked(mei)
    }

    /// This score as the **model**, or `None` when the document could not be
    /// read into one.
    ///
    /// It is the live model: every edit made through [`Score::apply`] is in it,
    /// and so is every one made through the engraver escape hatch, since the
    /// document is re-read after each.
    pub fn sheet(&self) -> Option<&Sheet> {
        self.sheet.as_ref()
    }

    /// Apply one **model** operation, and re-engrave.
    ///
    /// This is the edit path, and the reason it is not verovio's editor: there
    /// is one implementation of what an edit to a score means, it is the
    /// vocabulary every client already binds, and a standalone host holding a
    /// sheet performs the same operation through the same code. Driving the
    /// engraver's editor instead would be a second answer to the same question,
    /// reachable only from a process that has an engraver in it.
    ///
    /// Returns whether it was applied. `false` when the document has no model,
    /// when the operation was refused (the sheet is untouched, since it crossed
    /// by value), or when the engraver could not load what the operation
    /// produced; [`Score::try_apply`] says which.
    pub fn apply(&mut self, op: &Op) -> bool {
        self.try_apply(op).is_ok()
    }

    /// **[`Score::apply`], with why it was refused**: the model's reason for
    /// an operation it refuses (a tie into a note of another pitch, a tuplet
    /// across a barline), or that there is no model or the engraver could not
    /// read what the operation produced. What an editor tells the hand.
    pub fn try_apply(&mut self, op: &Op) -> Result<(), String> {
        self.try_apply_all(std::slice::from_ref(op))
    }

    /// **Several operations as one edit**, engraved once: each applied to
    /// what the one before it left, and only the last state written and
    /// drawn -- so a step whose operations pass through a state the page
    /// cannot write (a note shortened into a tuplet before the rests that
    /// complete it are written) is still one edit. A refusal of any of them
    /// leaves the score as it was, with its reason.
    pub fn try_apply_all(&mut self, ops: &[Op]) -> Result<(), String> {
        let Some(sheet) = self.sheet.clone() else {
            return Err("this document has no model to edit".into());
        };
        let edited = apply_all(sheet, ops)?;
        let mei = sheet_to_mei(&edited)?;
        let _guard = self.engraver.lock();
        let before = self.mei_locked();
        if !self.load_locked(&mei) {
            self.load_locked(&before);
            return Err("the engraver could not read the result".into());
        }
        // Re-read rather than trusting `edited`: what the engraver holds is
        // what the page draws and what the next edit starts from, and the two
        // must not be allowed to differ.
        self.sheet = mei_to_sheet(&self.mei_locked()).ok();
        Ok(())
    }

    /// Move the note `element_id` by `steps` **diatonic** steps along the staff --
    /// up when positive -- as one edit.
    ///
    /// It is the **model's** move where the page named a model item -- the note
    /// takes the key signature's alteration for the letter it lands on, which
    /// is what reading in a key means -- and falls back to the engraver's editor
    /// only for an element this layer did not write, which is the one case
    /// there is no item to move.
    ///
    /// It is in steps rather than in a position because verovio's
    /// coordinate-taking `drag` reads an absolute page y in a frame that does
    /// not line up with the display list's (passing a note its own drawn y
    /// moves it six steps), so a caller would have to carry an unexplained
    /// offset. Steps are exact.
    ///
    /// It is **not** the shape an edit travels in: a displacement made against
    /// a page that has since been re-engraved has to be rebased, which is why
    /// the wire carries a position and [`Score::transpose_to`] is what applies
    /// one. Reach for this directly only when the delta is what you actually
    /// have.
    pub fn transpose(&mut self, element_id: &str, steps: i32) -> bool {
        if steps == 0 {
            return false;
        }
        match item_id(element_id) {
            // The ordinary path: the page named an item of the model, and the
            // move is the model's own verb.
            Some(id) => self.apply(&Op::MoveSteps {
                id,
                steps,
                pitch: pitch_index(element_id),
            }),
            // A document with no model behind it, or an element this layer did
            // not write. The engraver's editor is what is left, and it is why
            // the escape hatch stays.
            None => {
                let key = if steps > 0 { KEY_UP } else { KEY_DOWN };
                let action = serde_json::json!({
                    "action": "keyDown",
                    "param": { "elementId": element_id, "key": key },
                })
                .to_string();
                let actions = vec![action; steps.unsigned_abs() as usize];
                let _guard = self.engraver.lock();
                self.apply_locked(&actions)
            }
        }
    }

    /// Move the note `element_id` **to** the diatonic staff position
    /// `position` on `page` -- whole steps from its staff's top line, positive
    /// upward -- as one edit.
    ///
    /// This is the pitch edit as it **travels**: absolute, so applying it twice
    /// leaves the note where it is and a page re-engraved under the gesture
    /// needs no rebasing. The relative call underneath is verovio's
    /// requirement, not the wire's, and the delta is computed here against the
    /// engraving rather than carried from wherever the gesture happened --
    /// which is the whole point, since the two can differ.
    ///
    /// Both sides read the position off the same drawing
    /// ([`DisplayList::staff_position`]), so a host naming a position and this
    /// resolving one cannot disagree about what it means.
    ///
    /// Returns whether the note is now at `position`: **true when it was
    /// already there**, since the requested state holds and a resend must be
    /// harmless. False when the element is not on that page, the page has no
    /// staff to measure against, or verovio refused the move.
    pub fn transpose_to(&mut self, element_id: &str, position: i32, page: i32) -> bool {
        let Some(from) = self.display_list(page).draw.staff_position(element_id) else {
            return false;
        };
        from == position || self.transpose(element_id, position - from)
    }

    /// [`Score::transpose_to`] for a caller that does not know which page the
    /// element is on -- a drawing of every page names an element and not its
    /// page: the first page that draws it is the one it is measured on.
    pub fn transpose_to_on_any_page(&mut self, element_id: &str, position: i32) -> bool {
        (1..=self.page_count()).any(|page| {
            self.display_list(page)
                .draw
                .staff_position(element_id)
                .is_some()
                && self.transpose_to(element_id, position, page)
        })
    }

    /// Apply one raw verovio editor action (`set`, `insert`, `delete`, ...) as
    /// one edit -- the escape hatch for what [`Score::transpose`] does not
    /// cover. `param` is the action's parameter object as a JSON string (`"{}"`
    /// for none). Returns whether verovio accepted it; a rejected action leaves
    /// the score untouched.
    pub fn edit(&mut self, action: &str, param: &str) -> bool {
        let param: serde_json::Value = serde_json::from_str(param).unwrap_or(serde_json::json!({}));
        let action = serde_json::json!({ "action": action, "param": param }).to_string();
        let _guard = self.engraver.lock();
        self.apply_locked(&[action])
    }

    // -- internals: every one of these assumes the engraver's lock is held ----

    /// Run `actions` as one edit, then make every derived structure agree
    /// with the result. Rolls back if verovio rejects any of them, so a failed
    /// edit is not a half-edited score.
    fn apply_locked(&mut self, actions: &[String]) -> bool {
        self.ensure_drawn_locked();
        let before = self.mei_locked();
        let mut ok = true;
        for action in actions {
            ok = self.engraver.edit(action) && ok;
        }
        // `commit` is what re-runs the layout; an action alone leaves it stale.
        let _ = self.engraver.edit(r#"{"action":"commit"}"#);
        if !ok {
            self.load_locked(&before);
            return false;
        }
        // Reload our own edited MEI: the layout is fresh after `commit`, but the
        // MIDI/timemap cache is not, and `notes` is read from it.
        let edited = self.mei_locked();
        let ok = self.load_locked(&edited);
        self.resync_locked();
        ok
    }

    fn load_locked(&mut self, mei: &str) -> bool {
        self.drawn = false;
        self.engraver.load_data(mei)
    }

    /// **`data` read into the engraver and into the model**, in any format the
    /// engraver reads: what its conversion left out and the text says is given
    /// back to the model, and the page written from it; the rest is kept to be
    /// said ([`Score::unread`]). `false` when the engraver refused it.
    fn read_locked(&mut self, data: &str) -> bool {
        self.unread.clear();
        let ok = self.load_locked(data);
        let said = if ok && !crate::is_mei(data) {
            self.engraver.said()
        } else {
            Vec::new()
        };
        // the engraver normalizes whatever it loaded, so this reads one
        // encoding whatever the caller typed: a score opened as ABC is edited
        // by the same verbs as one built in code
        self.resync_locked();
        let Some(sheet) = self.sheet.as_mut().filter(|_| ok) else {
            return ok;
        };
        let was = sheet.clone();
        self.unread = crate::unread::recover(data, &said, sheet);
        if *sheet != was
            && let Ok(mei) = sheet_to_mei(sheet)
        {
            self.load_locked(&mei);
        }
        ok
    }

    /// Read the model back out of whatever the engraver now holds.
    ///
    /// Called after every path that changes the document without going through
    /// [`Score::apply`] -- a raw editor action -- because a
    /// model that had drifted from the page would apply the next operation to a
    /// score nobody is looking at.
    fn resync_locked(&mut self) {
        self.sheet = mei_to_sheet(&self.mei_locked()).ok();
    }

    /// Draw the page if it has not been drawn since the last load, so the editor
    /// never reaches through drawing state that is not there. One render either
    /// way: the common path draws the page anyway, to send it.
    fn ensure_drawn_locked(&mut self) {
        if !self.drawn {
            self.engraver.render_svg(1);
            self.drawn = true;
        }
    }

    fn mei_locked(&self) -> String {
        self.engraver.mei()
    }

    fn page_locked(&mut self, page: i32) -> Page {
        let mut draw = svg_to_display_list(&self.engraver.render_svg(page));
        // the number at the page's outer corner, as the page view puts it
        draw.number_page(page.max(1) as usize);
        self.drawn = true;
        let ours = self.ours_locked();
        let (timemap, notes) = self.timing_locked(ours);
        let cursors = cursor_track(&draw, &timemap);
        let said = self.said_locked(&draw, ours);
        Page {
            draw,
            cursors,
            notes,
            said,
        }
    }

    /// **What each element `draw` names is, said** ([`Page::said`]), where
    /// the document was written from the model (`ours`).
    fn said_locked(&self, draw: &DisplayList, ours: bool) -> BTreeMap<String, String> {
        let Some(sheet) = self.sheet.as_ref().filter(|_| ours) else {
            return BTreeMap::new();
        };
        draw.kinds
            .iter()
            .filter_map(|(id, kind)| Some((id.clone(), crate::said(sheet, id, kind)?)))
            .collect()
    }

    /// **Whether the document was written from the model**, so it names
    /// its items as the model does; one from elsewhere is timed by the
    /// engraver and has nothing the model can say of it.
    fn ours_locked(&self) -> bool {
        self.sheet.as_ref().is_some_and(|sheet| {
            let mei = self.mei_locked();
            sheet
                .voices()
                .flat_map(|v| v.items.iter())
                .find(|item| item.sounds())
                .is_some_and(|item| mei.contains(&format!("xml:id=\"n{}\"", item.id())))
        })
    }

    /// **When each element is heard, and what sounds**: the timemap the cursor
    /// is drawn from, in milliseconds, and the notes the page plays.
    ///
    /// Both are the model's own reading where the document was written from
    /// the model -- its repeats played out, its tempo marks the tempo, its
    /// articulations the length a note is held -- which is what the score is
    /// played as, so the cursor is where the sound is and the notes are the
    /// sound. A document from elsewhere has no model, and is timed and played
    /// by the engraver.
    ///
    /// `ours` is whether the document was written from the model
    /// ([`Self::ours_locked`]): only one that was names its items as the
    /// model does, and one from elsewhere is timed by the engraver.
    fn timing_locked(&self, ours: bool) -> (Vec<TimemapEntry>, Vec<NoteEvent>) {
        if let (true, Some(sheet)) = (ours, &self.sheet)
            && let Ok(played) = super::performance(sheet.clone(), &super::default_interpretation())
        {
            let unit = super::default_interpretation().beat_unit;
            let tempo = played.tempo_map(unit);
            let ms = |beat: f64| tempo.secs_at(beat) * 1000.0;
            // each item's place, for the parts a barline splits it into, and
            // how many pitches it writes, which is whether a pitch of it is
            // drawn under an id of its own
            let mut spans: std::collections::HashMap<
                u64,
                (
                    clausters_core::math::ratio::Ratio,
                    clausters_core::math::ratio::Ratio,
                    usize,
                ),
            > = std::collections::HashMap::new();
            for voice in sheet.voices() {
                let mut t = clausters_core::math::ratio::Ratio::ZERO;
                for item in &voice.items {
                    spans.insert(item.id(), (t, item.dur(), item.pitches().len()));
                    t = t + item.dur();
                }
            }
            let mut heard: Vec<(String, f64)> = Vec::new();
            for &(id, beat) in &played.heard {
                // an item is drawn under its own id, and a chord's notes under
                // theirs
                heard.push((format!("n{id}"), beat));
                heard.push((format!("n{id}-p1"), beat));
                // a part past a barline is drawn under an id of its own, and
                // the cursor goes on to it
                let Some(&(t, dur, _)) = spans.get(&id) else {
                    continue;
                };
                let (first, _) = sheet.grid.position(t);
                let mut part = 2;
                let mut m = first + 1;
                loop {
                    let start = sheet.grid.measure_start(m);
                    if start >= t + dur {
                        break;
                    }
                    let later = (start - t).to_f64() * unit as f64;
                    heard.push((format!("n{id}-{part}"), beat + later));
                    part += 1;
                    m += 1;
                }
            }
            heard.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut entries: Vec<TimemapEntry> = Vec::new();
            for (name, beat) in heard {
                let at = ms(beat);
                match entries.last_mut() {
                    Some(last) if last.tstamp.is_some_and(|t| (t - at).abs() < 1e-6) => {
                        last.on.push(name);
                    }
                    _ => entries.push(TimemapEntry {
                        tstamp: Some(at),
                        on: vec![name],
                    }),
                }
            }
            // **the notes are the performance's**, each named as the page
            // draws it: the item where it writes one pitch, the pitch of a
            // chord under its own id, and a tie's continuation not at all,
            // since it is the attack's sound held
            let mut notes: Vec<NoteEvent> = played
                .notes
                .iter()
                .map(|note| {
                    let chord = spans.get(&note.id).is_some_and(|(.., n)| *n > 1);
                    let id = if chord {
                        format!("n{}-p{}", note.id, note.written + 1)
                    } else {
                        format!("n{}", note.id)
                    };
                    let t = ms(note.t);
                    NoteEvent {
                        t,
                        dur: ms(note.t + note.sustain) - t,
                        pitch: note.pitch,
                        id,
                    }
                })
                .collect();
            notes.sort_by(|a, b| a.t.total_cmp(&b.t));
            return (entries, notes);
        }
        let json = self.engraver.timemap(r#"{"includeMeasures":false}"#);
        let engraved: Vec<TimemapEntry> = serde_json::from_str(&json).unwrap_or_default();
        let notes = self.note_events_locked(&engraved);
        (engraved, notes)
    }

    /// The score's sounding events as the engraver plays them -- a document
    /// with no model's -- read from the same layout the page was drawn
    /// from. Silent elements (a rest, a tied continuation) carry no pitch and
    /// place no event.
    fn note_events_locked(&self, timemap: &[TimemapEntry]) -> Vec<NoteEvent> {
        let mut events = Vec::new();
        for entry in timemap {
            for id in &entry.on {
                let Some(json) = self.engraver.midi_values(id) else {
                    continue;
                };
                let Ok(midi) = serde_json::from_str::<serde_json::Value>(&json) else {
                    continue;
                };
                let pitch = midi.get("pitch").and_then(|v| v.as_i64()).unwrap_or(0);
                if pitch == 0 {
                    continue;
                }
                events.push(NoteEvent {
                    t: number(&midi, "time").unwrap_or(entry.tstamp.unwrap_or(0.0)),
                    dur: number(&midi, "duration").unwrap_or(0.0),
                    pitch: pitch as i32,
                    id: id.clone(),
                });
            }
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t));
        events
    }
}

/// The **model** item an engraved element belongs to, or `None` when the
/// element was not written from one.
///
/// The page names elements the way the emitter wrote them: `n7` is the item,
/// `n7-2` a part of it split across a barline, `n7-p1` one pitch of a chord.
/// All three are the same item, which is what lets a gesture anywhere on a note
/// reach the note. An id of any other shape belongs to a document this layer
/// did not write, and there is nothing in the model to move.
///
/// It is public because a **client** needs it for the same reason this module
/// does: the page reports the element under a gesture, and every model verb
/// names an item. Working it out in a client would be a second answer to a
/// question the emitter already answered, and the two would disagree the first
/// time the emitter spelled a split or a chord differently.
pub fn item_id(element_id: &str) -> Option<u64> {
    element_id
        .strip_prefix('n')?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// **Which pitch of a chord the engraved element `element_id` is**, by its
/// place among the item's pitches (from 0): `n7-p2` is the second pitch of
/// item 7, `n7-2-p2` the same pitch in the second part of a chord split
/// across a barline. `None` for an element that names the item whole (`n7`,
/// a note or a chord's stem) or no item at all.
///
/// The emitter's spelling read back where it is written, as [`item_id`] is.
pub fn pitch_index(element_id: &str) -> Option<usize> {
    item_id(element_id)?;
    let last = element_id.rsplit('-').next()?;
    let k: usize = last.strip_prefix('p')?.parse().ok()?;
    k.checked_sub(1)
}

/// **Which measure, and which staff of it, the engraved element `element_id`
/// is**, 1-based as a reader counts them -- `m3s2` is measure 3 of staff 2, and
/// `m3` the measure across every staff (`None` for the staff) -- or `None`
/// where it was not written as one.
///
/// The emitter's own spelling, read back where it is written, for the reason
/// [`item_id`] is: a client reading the ids itself would disagree the first
/// time the spelling changed.
pub fn measure_id(element_id: &str) -> Option<(usize, Option<usize>)> {
    let rest = element_id.strip_prefix('m')?;
    let (measure, staff) = match rest.split_once('s') {
        Some((measure, staff)) => (measure, Some(staff.parse().ok()?)),
        None => (rest, None),
    };
    let measure: usize = measure.parse().ok()?;
    (measure > 0 && staff != Some(0)).then_some((measure, staff))
}

fn number(value: &serde_json::Value, key: &str) -> Option<f64> {
    value.get(key)?.as_f64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An engraver that is not one: it holds a string, records the actions it
    /// was handed and refuses whatever it is told to refuse.
    ///
    /// It exists because the *state machine* is what this module owns, and none
    /// of it is about verovio: that a rejected action leaves the document as it
    /// was, that the document is drawn
    /// before an edit reaches it. The real engraver's own tests live beside the
    /// binding (`clausters-verovio`), where there is a C++ library to be right
    /// about.
    #[derive(Default)]
    pub(super) struct Fake {
        mei: RefCell<String>,
        actions: RefCell<Vec<String>>,
        renders: RefCell<Vec<i32>>,
        refuse: RefCell<bool>,
        loads: RefCell<usize>,
        /// What a page is drawn as: empty unless a test draws something.
        svg: RefCell<String>,
    }

    impl Fake {
        pub(super) fn with(mei: &str) -> Self {
            Self {
                mei: RefCell::new(mei.to_string()),
                ..Default::default()
            }
        }
        pub(super) fn actions(&self) -> Vec<String> {
            self.actions.borrow().clone()
        }
    }

    impl Engraver for &Fake {
        type Guard = ();
        fn lock(&self) -> Self::Guard {}
        fn load_data(&self, data: &str) -> bool {
            if data.is_empty() {
                return false;
            }
            *self.loads.borrow_mut() += 1;
            *self.mei.borrow_mut() = data.to_string();
            true
        }
        fn render_svg(&self, page: i32) -> String {
            self.renders.borrow_mut().push(page);
            self.svg.borrow().clone()
        }
        fn mei(&self) -> String {
            self.mei.borrow().clone()
        }
        fn edit(&self, action: &str) -> bool {
            self.actions.borrow_mut().push(action.to_string());
            if action.contains("commit") {
                return true;
            }
            if *self.refuse.borrow() {
                return false;
            }
            // An accepted edit is *something* happening to the document, so the
            // snapshots a caller compares are not all one string.
            self.mei.borrow_mut().push('!');
            true
        }
        fn timemap(&self, _options: &str) -> String {
            "[]".to_string()
        }
        fn midi_values(&self, _xml_id: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn a_measure_and_its_staff_are_read_off_their_id() {
        assert_eq!(measure_id("m3s2"), Some((3, Some(2))));
        assert_eq!(measure_id("m12"), Some((12, None)));
        for not_one in ["n3", "m", "m0", "m3s0", "m3sx", "mx", ""] {
            assert_eq!(measure_id(not_one), None, "{not_one}");
        }
    }

    /// **A page says what each element on it is**, from the model, where
    /// the document was written from it; a document from elsewhere says
    /// nothing.
    #[test]
    fn a_page_says_what_its_elements_are() {
        use crate::model::{Item, Marks, Pitch, Staff, Step, Voice};
        let note = |id: u64| Item::Note {
            id,
            pitches: vec![Pitch {
                step: Step::G,
                alter: 0,
                octave: 4,
                forced: false,
            }],
            dur: clausters_core::math::ratio::Ratio::new(1, 4),
            tie: false,
            marks: Marks::default(),
        };
        let sheet = Sheet {
            next_id: 3,
            staves: vec![Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: vec![note(1), note(2)],
                }],
                ..Staff::default()
            }],
            ..Sheet::default()
        };
        let mei = crate::sheet_to_mei(&sheet).expect("writes");
        let fake = Fake::with(&mei);
        *fake.svg.borrow_mut() =
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
          <defs><g id="E0A4-abc"><path d="M0 0 L1 1Z"/></g></defs>
          <svg class="definition-scale" viewBox="0 0 1000 400">
            <g id="n2" class="note"><use xlink:href="#E0A4-abc" transform="translate(500,200)"/></g>
          </svg>
        </svg>"##
                .to_string();
        let mut score = Score::open(&fake, &mei).expect("opens");
        let page = score.display_list(1);
        assert_eq!(
            page.said.get("n2").map(String::as_str),
            Some("G4 quarter, measure 1")
        );
        let foreign = Fake::with("<mei/>");
        *foreign.svg.borrow_mut() = fake.svg.borrow().clone();
        let mut score = Score::open(&foreign, "<mei/>").expect("opens");
        assert!(
            score.display_list(1).said.is_empty(),
            "no model, nothing said"
        );
    }

    #[test]
    fn unreadable_data_opens_nothing() {
        let fake = Fake::default();
        assert!(Score::open(&fake, "").is_none());
    }

    /// **An edit is walked back by what an editing context records of it**:
    /// the MEI before it, loaded again, and forward by the MEI it made.
    #[test]
    fn an_edit_comes_back_by_loading_the_document_before_it() {
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        let before = score.mei();
        assert!(score.edit("set", "{}"));
        let after = score.mei();
        assert_eq!(after, "<mei/>!");

        assert!(score.load(&before));
        assert_eq!(score.mei(), "<mei/>");
        assert!(score.load(&after));
        assert_eq!(score.mei(), "<mei/>!");
    }

    #[test]
    fn a_refused_action_leaves_the_document_where_it_was() {
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        *fake.refuse.borrow_mut() = true;
        assert!(!score.edit("set", "{}"));
        assert_eq!(score.mei(), "<mei/>");
    }

    #[test]
    fn the_document_is_drawn_before_an_edit_reaches_it() {
        // Editing a document that was loaded and never rendered segfaults in the
        // real engraver, and every edit reloads -- so two edits in a row must
        // draw twice, not once.
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        score.edit("set", "{}");
        score.edit("set", "{}");
        assert_eq!(*fake.renders.borrow(), vec![1, 1]);
    }

    #[test]
    fn an_edit_commits_and_reloads_the_document_it_produced() {
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        let loads_before = *fake.loads.borrow();
        score.edit("set", "{}");
        let actions = fake.actions();
        assert_eq!(actions.len(), 2, "the action, then the commit");
        assert!(actions[0].contains("\"set\""));
        assert!(actions[1].contains("commit"));
        assert_eq!(
            *fake.loads.borrow() - loads_before,
            1,
            "the edited MEI is loaded back, or the timemap stays stale",
        );
    }

    #[test]
    fn a_transpose_is_one_key_press_per_step_and_one_commit() {
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        assert!(score.transpose("note-1", 3));
        let actions = fake.actions();
        assert_eq!(actions.len(), 4, "three key presses and one commit");
        assert_eq!(
            actions.iter().filter(|a| a.contains("\"key\":38")).count(),
            3
        );

        assert!(score.transpose("note-1", -1));
        assert!(fake.actions().last().unwrap().contains("commit"));
        assert_eq!(
            fake.actions()
                .iter()
                .filter(|a| a.contains("\"key\":40"))
                .count(),
            1,
        );
    }

    #[test]
    fn a_transpose_of_no_steps_is_not_an_edit() {
        let fake = Fake::with("<mei/>");
        let mut score = Score::open(&fake, "<mei/>").expect("opens");
        assert!(!score.transpose("note-1", 0));
        assert!(fake.actions().is_empty());
    }
}

#[cfg(test)]
mod model_tests {
    use super::tests::Fake;
    use super::*;
    use crate::{Item, Slot, voice_to_sheet};

    /// A real score, as MEI, so the model path has something to read.
    fn mei_of(n: usize) -> String {
        let voice: Vec<Slot> = (0..n).map(|_| Slot::note(vec![60], 8)).collect();
        sheet_to_mei(&voice_to_sheet(&voice, "4/4", "G2", "C")).unwrap()
    }

    #[test]
    fn a_score_opened_from_a_document_carries_the_model_behind_it() {
        let fake = Fake::with(&mei_of(4));
        let score = Score::open(&fake, &mei_of(4)).unwrap();
        let sheet = score.sheet().expect("the document read into a model");
        assert_eq!(sheet.staves[0].voices[0].items.len(), 4);
    }

    #[test]
    fn an_edit_goes_through_the_models_verbs_and_not_the_engravers_editor() {
        let fake = Fake::with(&mei_of(2));
        let mut score = Score::open(&fake, &mei_of(2)).unwrap();
        assert!(score.transpose("n1", 1));
        // The move is the model's, so the engraver was handed a *document* and
        // never an editor action: there is one implementation of what an edit
        // means, and a standalone with no engraver performs the same one.
        assert_eq!(fake.actions(), Vec::<String>::new());
        let moved = &score.sheet().unwrap().staves[0].voices[0].items[0];
        assert_eq!(moved.pitches()[0].step, crate::Step::D);
        assert_eq!(moved.pitches()[0].octave, 4);
    }

    #[test]
    fn an_operation_is_applied_re_engraved_and_put_back_by_a_load() {
        let fake = Fake::with(&mei_of(4));
        let mut score = Score::open(&fake, &mei_of(4)).unwrap();
        let before = score.mei();
        assert!(score.apply(&Op::Transpose {
            semitones: 12,
            steps: None,
            span: Default::default(),
        }));
        let up = score.sheet().unwrap().staves[0].voices[0].items[0].pitches()[0];
        assert_eq!(up.octave, 5);
        assert!(score.load(&before));
        // A load puts the model back too, not only the page: the next edit starts
        // from what is drawn.
        let back = score.sheet().unwrap().staves[0].voices[0].items[0].pitches()[0];
        assert_eq!(back.octave, 4);
    }

    #[test]
    fn a_refused_operation_changes_neither_the_page_nor_the_model() {
        let fake = Fake::with(&mei_of(2));
        let mut score = Score::open(&fake, &mei_of(2)).unwrap();
        let before = score.mei();
        assert!(!score.apply(&Op::MoveSteps {
            id: 99,
            steps: 1,
            pitch: None
        }));
        assert_eq!(score.mei(), before);
    }

    #[test]
    fn an_element_this_layer_did_not_write_still_moves_through_the_engraver() {
        // A document with no model behind it: the escape hatch is what is left,
        // and it is why it stays.
        let fake = Fake::with("not a score");
        let mut score = Score::open(&fake, "not a score").unwrap();
        assert!(score.sheet().is_none());
        assert!(score.transpose("abc123", 1));
        assert!(fake.actions().iter().any(|a| a.contains("keyDown")));
    }

    #[test]
    fn a_chords_pitch_and_a_split_part_both_name_the_note_they_belong_to() {
        assert_eq!(item_id("n7"), Some(7));
        assert_eq!(item_id("n7-2"), Some(7));
        assert_eq!(item_id("n7-p1"), Some(7));
        assert_eq!(item_id("m1ocu09p"), None);
        // and which pitch of the chord, where it names one
        assert_eq!(pitch_index("n7-p1"), Some(0));
        assert_eq!(pitch_index("n7-2-p3"), Some(2));
        assert_eq!(pitch_index("n7"), None);
        assert_eq!(pitch_index("n7-2"), None);
        assert_eq!(pitch_index("m1ocu09p"), None);
    }

    /// **One pitch of a chord moves alone**, where the move names it; the
    /// others stay, and a pitch the chord does not have is refused.
    #[test]
    fn one_pitch_of_a_chord_moves_alone() {
        let sheet = voice_to_sheet(&[Slot::note(vec![60, 64, 67], 8)], "4/4", "G2", "C");
        let id = sheet.staves[0].voices[0].items[0].id();
        let moved = crate::move_steps(sheet.clone(), id, 1, Some(1)).unwrap();
        let steps: Vec<crate::Step> = moved.staves[0].voices[0].items[0]
            .pitches()
            .iter()
            .map(|p| p.step)
            .collect();
        assert_eq!(steps, [crate::Step::C, crate::Step::F, crate::Step::G]);
        assert!(crate::move_steps(sheet, id, 1, Some(3)).is_err());
    }

    #[test]
    fn a_rest_says_it_has_no_pitch_rather_than_moving_nothing() {
        let sheet = voice_to_sheet(&[Slot::rest(8)], "4/4", "G2", "C");
        let id = sheet.staves[0].voices[0].items[0].id();
        let err = crate::move_steps(sheet, id, 1, None).unwrap_err();
        assert!(err.contains("rest"), "{err}");
    }

    #[test]
    fn a_note_dragged_onto_a_letter_the_armature_alters_arrives_altered() {
        // In E flat, dragging a note onto B gives B flat -- which is what
        // reading in a key means, and what nobody should have to say.
        let sheet = voice_to_sheet(&[Slot::note(vec![69], 8)], "4/4", "G2", "Eb");
        let id = sheet.staves[0].voices[0].items[0].id();
        let moved = crate::move_steps(sheet, id, 1, None).unwrap();
        let Item::Note { pitches, .. } = &moved.staves[0].voices[0].items[0] else {
            panic!("a note");
        };
        assert_eq!(pitches[0].step, crate::Step::B);
        assert_eq!(pitches[0].alter, -1);
    }

    /// **The key a moved note is read in is the one in force where it is**:
    /// after a change, the new one's.
    #[test]
    fn a_note_moved_after_a_change_of_key_takes_the_new_one() {
        let whole = || Slot::note(vec![69], 32);
        let mut sheet = voice_to_sheet(&[whole(), whole()], "4/4", "G2", "G");
        sheet.grid.keys.push((1, "F".to_string()));
        let ids: Vec<u64> = sheet.staves[0].voices[0]
            .items
            .iter()
            .map(Item::id)
            .collect();
        for (id, alter) in [(ids[0], 0), (ids[1], -1)] {
            let moved = crate::move_steps(sheet.clone(), id, 1, None).unwrap();
            let at = moved.locate(id).unwrap().2;
            let pitch = moved.staves[0].voices[0].items[at].pitches()[0];
            assert_eq!((pitch.step, pitch.alter), (crate::Step::B, alter));
        }
        // by an octave, the sign it has and not the key's
        if let Item::Note { pitches, .. } = &mut sheet.staves[0].voices[0].items[1] {
            pitches[0].alter = 1;
        }
        let moved = crate::move_steps(sheet, ids[1], 7, None).unwrap();
        let pitch = moved.staves[0].voices[0].items[1].pitches()[0];
        assert_eq!((pitch.alter, pitch.octave), (1, 5));
    }
}
