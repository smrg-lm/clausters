//! The pure text-editing model for the editable `text` widget.
//!
//! This is the `text` field's own complex logic, kept out of the widget and
//! drawing code so neither is obscured by caret arithmetic. The caret and the
//! selection anchor are byte offsets into the widget's `value` string, and
//! every motion is by **grapheme cluster** (`unicode-segmentation`): one
//! perceived character, however many code points write it, so an arrow never
//! leaves a mark without its base or splits a Devanagari syllable's vowel sign
//! from its consonant, and a backspace takes back what one key wrote. A
//! column ([`line_col`]) counts clusters too. Positions are
//! **logical** -- the order the text is stored and typed in -- and where one
//! is drawn, in a line that mixes directions, is the drawing's question
//! (`font::caret_x`). The operations mutate the string in place
//! (`String::insert_str`/`replace_range`) so the `value` stays the single
//! source of truth the widget already emits as its event value.
//!
//! The module is platform-agnostic and window-free, so it unit-tests without a
//! GPU and compiles to wasm unchanged. The gesture machine
//! ([`crate::host::gestures`]) drives these from key input, and the drawing/ hit-test
//! layout helpers at the bottom are shared by the renderer ([`super::controls`])
//! and the caret-placement door ([`crate::host::interact`]), so what is drawn and what
//! is clicked never disagree.

/// The caret and its optional selection anchor, as byte offsets into a `value`
/// string (each on a `char` boundary). A selection exists when `anchor` is set
/// and differs from `pos`.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Caret {
    /// The insertion point (a byte offset on a char boundary).
    pub pos: usize,
    /// The other end of a selection, if one is being made.
    pub anchor: Option<usize>,
}

impl Caret {
    /// The selection as an ordered byte range `[start, end)`, or `None` when
    /// there is no selection (no anchor, or an empty one).
    pub fn selection(&self) -> Option<(usize, usize)> {
        match self.anchor {
            Some(a) if a != self.pos => Some((a.min(self.pos), a.max(self.pos))),
            _ => None,
        }
    }

    /// Places the caret at `pos` with no selection.
    fn set(&mut self, pos: usize) {
        self.pos = pos;
        self.anchor = None;
    }
}

/// The byte offset of the grapheme cluster boundary just before `pos` (or 0
/// at the start).
fn prev_boundary(value: &str, pos: usize) -> usize {
    use unicode_segmentation::GraphemeCursor;
    GraphemeCursor::new(pos, value.len(), true)
        .prev_boundary(value, 0)
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// The byte offset of the grapheme cluster boundary just after `pos` (or the
/// end).
fn next_boundary(value: &str, pos: usize) -> usize {
    use unicode_segmentation::GraphemeCursor;
    GraphemeCursor::new(pos, value.len(), true)
        .next_boundary(value, 0)
        .ok()
        .flatten()
        .unwrap_or(value.len())
}

/// How many grapheme clusters `s` is: a column's count.
fn clusters(s: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    s.graphemes(true).count()
}

/// Re-lands `pos`/`anchor` on valid char boundaries within `value` -- called
/// after an external `/gui_set value` replaces the string under the caret.
pub fn clamp(value: &str, caret: &mut Caret) {
    fn fix(value: &str, p: usize) -> usize {
        let mut p = p.min(value.len());
        while p > 0 && !value.is_char_boundary(p) {
            p -= 1;
        }
        p
    }
    caret.pos = fix(value, caret.pos);
    caret.anchor = caret
        .anchor
        .map(|a| fix(value, a))
        .filter(|&a| a != caret.pos);
}

/// Deletes the current selection, if any, collapsing the caret to its start.
/// Returns whether anything was removed.
pub fn delete_selection(value: &mut String, caret: &mut Caret) -> bool {
    if let Some((s, e)) = caret.selection() {
        value.replace_range(s..e, "");
        caret.set(s);
        true
    } else {
        false
    }
}

/// The selected substring, for copy/cut (`None` when there is no selection).
pub fn selected<'a>(value: &'a str, caret: &Caret) -> Option<&'a str> {
    caret.selection().map(|(s, e)| &value[s..e])
}

/// Inserts `text` at the caret, replacing any selection first. Newlines pass
/// through (the caller gates them on a single-line field). Always changes the
/// content.
pub fn insert(value: &mut String, caret: &mut Caret, text: &str) -> bool {
    delete_selection(value, caret);
    value.insert_str(caret.pos, text);
    caret.set(caret.pos + text.len());
    true
}

/// Backspace: deletes the selection, else the char before the caret. Returns
/// whether the content changed.
pub fn backspace(value: &mut String, caret: &mut Caret) -> bool {
    if delete_selection(value, caret) {
        return true;
    }
    if caret.pos == 0 {
        return false;
    }
    let prev = prev_boundary(value, caret.pos);
    value.replace_range(prev..caret.pos, "");
    caret.set(prev);
    true
}

/// Delete-forward: deletes the selection, else the char after the caret.
pub fn delete(value: &mut String, caret: &mut Caret) -> bool {
    if delete_selection(value, caret) {
        return true;
    }
    if caret.pos >= value.len() {
        return false;
    }
    let next = next_boundary(value, caret.pos);
    value.replace_range(caret.pos..next, "");
    true
}

/// Begins (or ends) a selection before a horizontal motion: with `select` a
/// missing anchor is seeded at the current position; without it, an existing
/// selection collapses toward `to_start` and the motion is skipped (the editor
/// convention that an unshifted arrow first collapses a selection). Returns
/// `true` when the motion should be skipped (a collapse happened).
fn begin_move(caret: &mut Caret, select: bool, to_start: bool) -> bool {
    if select {
        if caret.anchor.is_none() {
            caret.anchor = Some(caret.pos);
        }
        false
    } else if let Some((s, e)) = caret.selection() {
        caret.set(if to_start { s } else { e });
        true
    } else {
        caret.anchor = None;
        false
    }
}

/// Moves the caret one char left (extending the selection when `select`).
pub fn move_left(value: &str, caret: &mut Caret, select: bool) {
    if begin_move(caret, select, true) {
        return;
    }
    caret.pos = prev_boundary(value, caret.pos);
}

/// Moves the caret one char right (extending the selection when `select`).
pub fn move_right(value: &str, caret: &mut Caret, select: bool) {
    if begin_move(caret, select, false) {
        return;
    }
    caret.pos = next_boundary(value, caret.pos);
}

/// Whether `c` is part of a "word" for word-wise motion (alphanumeric or `_`).
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start of the **run** left of `pos`: a run of word chars or a run of
/// everything else, whichever the character before `pos` belongs to.
///
/// One run is the unit both word-wise operations are built from, and it is the
/// unit a **delete** takes: in `"a, b"` the first Ctrl+Backspace removes `b`
/// and the second removes `", "`, rather than swallowing the separators and
/// the word before them in one press. Deleting is destructive and a motion is
/// not, so the smaller step is the right default for it.
fn run_start_left(value: &str, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let word = is_word(char_before(value, pos));
    let mut p = pos;
    while p > 0 && is_word(char_before(value, p)) == word {
        p = prev_boundary(value, p);
    }
    p
}

/// ...and its mirror: the end of the run right of `pos`.
fn run_end_right(value: &str, pos: usize) -> usize {
    if pos >= value.len() {
        return value.len();
    }
    let word = is_word(char_at(value, pos));
    let mut p = pos;
    while p < value.len() && is_word(char_at(value, p)) == word {
        p = next_boundary(value, p);
    }
    p
}

/// Where the start of the word left of `pos` is -- **two** runs when the first
/// is separators, since a motion lands on a word rather than between two of
/// them. Built on the same scan the delete takes, so the two can never drift
/// into disagreeing about where a word begins.
fn word_start_left(value: &str, pos: usize) -> usize {
    let p = run_start_left(value, pos);
    if p > 0 && !is_word(char_before(value, pos)) {
        run_start_left(value, p)
    } else {
        p
    }
}

/// ...and its mirror, past the end of the word right of `pos`.
fn word_end_right(value: &str, pos: usize) -> usize {
    let p = run_end_right(value, pos);
    if p < value.len() && !is_word(char_at(value, pos)) {
        run_end_right(value, p)
    } else {
        p
    }
}

/// Moves the caret to the start of the word to its left (skipping any run of
/// non-word chars first) -- Ctrl+Left.
pub fn move_word_left(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    caret.pos = word_start_left(value, caret.pos);
}

/// Moves the caret past the word to its right -- Ctrl+Right.
pub fn move_word_right(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    caret.pos = word_end_right(value, caret.pos);
}

/// Ctrl+Backspace: deletes the selection, else the **run** to the caret's left
/// -- the word it is sitting after, or the separators between it and the
/// previous word (see [`run_start_left`]). Returns whether the content changed.
pub fn backspace_word(value: &mut String, caret: &mut Caret) -> bool {
    if delete_selection(value, caret) {
        return true;
    }
    let start = run_start_left(value, caret.pos);
    if start == caret.pos {
        return false;
    }
    value.replace_range(start..caret.pos, "");
    caret.set(start);
    true
}

/// Ctrl+Delete: the same forward -- the run to the caret's right.
pub fn delete_word(value: &mut String, caret: &mut Caret) -> bool {
    if delete_selection(value, caret) {
        return true;
    }
    let end = run_end_right(value, caret.pos);
    if end == caret.pos {
        return false;
    }
    value.replace_range(caret.pos..end, "");
    true
}

/// Seeds/clears the anchor for a word/vertical motion (no collapse-skip: these
/// always move).
fn begin_move_extend(caret: &mut Caret, select: bool) {
    if select {
        if caret.anchor.is_none() {
            caret.anchor = Some(caret.pos);
        }
    } else {
        caret.anchor = None;
    }
}

/// The char just before byte `p` (assumes `p > 0` on a boundary).
fn char_before(value: &str, p: usize) -> char {
    value[..p].chars().next_back().unwrap_or(' ')
}

/// The char at byte `p` (assumes `p < len` on a boundary).
fn char_at(value: &str, p: usize) -> char {
    value[p..].chars().next().unwrap_or(' ')
}

/// The byte offset where the line containing `pos` begins (just after the
/// previous newline, or 0).
pub(crate) fn line_start(value: &str, pos: usize) -> usize {
    value[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// The byte offset where the line containing `pos` ends (at the next newline, or
/// the end).
pub(crate) fn line_end(value: &str, pos: usize) -> usize {
    value[pos..].find('\n').map_or(value.len(), |i| pos + i)
}

/// **What a run of clicks selects by**: one click places the caret, two
/// select a word, three a line -- the convention of every text field -- and a
/// drag that follows extends the selection by the same unit.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Char,
    Word,
    Line,
}

impl Unit {
    /// The unit the `n`th press of a run selects by: past the third a run
    /// keeps selecting lines.
    pub fn of_clicks(n: u32) -> Unit {
        match n {
            0 | 1 => Unit::Char,
            2 => Unit::Word,
            _ => Unit::Line,
        }
    }
}

/// The **word** a double click at `pos` selects: the run of word characters,
/// of spaces or of punctuation the character there belongs to -- never across
/// a line break. Past the end of a line it is the run before it, which is what
/// a click in the empty space after the last word means.
fn word_span(value: &str, pos: usize) -> (usize, usize) {
    fn class(c: char) -> u8 {
        if is_word(c) {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    }
    let at = if pos < value.len() && char_at(value, pos) != '\n' {
        pos
    } else if pos > 0 && char_before(value, pos) != '\n' {
        prev_boundary(value, pos)
    } else {
        return (pos, pos);
    };
    let k = class(char_at(value, at));
    let mut start = at;
    while start > 0 {
        let c = char_before(value, start);
        if c == '\n' || class(c) != k {
            break;
        }
        start = prev_boundary(value, start);
    }
    let mut end = at;
    while end < value.len() {
        let c = char_at(value, end);
        if c == '\n' || class(c) != k {
            break;
        }
        end = next_boundary(value, end);
    }
    (start, end)
}

/// The span the `unit` around `pos` covers, `[start, end)`: the point itself
/// for a character, the word under it, or its whole line (without the break
/// that ends it).
pub fn unit_at(value: &str, pos: usize, unit: Unit) -> (usize, usize) {
    match unit {
        Unit::Char => (pos, pos),
        Unit::Word => word_span(value, pos),
        Unit::Line => (line_start(value, pos), line_end(value, pos)),
    }
}

/// The caret a press made with `held` selected and a drag now at `pos`: the
/// selection keeps the whole of what the press selected and grows by `unit`
/// toward the pointer, on whichever side it is. An empty one is no selection.
/// What it answers is a caret of `value`, though the text changed since the
/// press and `held` is no longer a place of it.
pub fn extend_by(value: &str, held: (usize, usize), pos: usize, unit: Unit) -> Caret {
    let (start, end) = unit_at(value, pos, unit);
    let (pos, anchor) = if start < held.0 {
        (start, held.1)
    } else {
        (end.max(held.1), held.0)
    };
    let mut caret = Caret {
        pos,
        anchor: Some(anchor),
    };
    clamp(value, &mut caret);
    caret
}

/// Moves the caret to the start of its line -- Home.
pub fn move_home(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    caret.pos = line_start(value, caret.pos);
}

/// Moves the caret to the end of its line -- End.
pub fn move_end(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    caret.pos = line_end(value, caret.pos);
}

/// Moves the caret up one line, keeping its column (clamped to the target
/// line's length) -- multiline only. On the first line it goes to the
/// line's start, as every text editor does: there is no line above to go
/// to, and the key still moves.
pub fn move_up(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    let start = line_start(value, caret.pos);
    if start == 0 {
        caret.pos = 0;
        return;
    }
    let col = clusters(&value[start..caret.pos]);
    let prev_start = line_start(value, start - 1);
    caret.pos = col_to_byte(value, prev_start, start - 1, col);
}

/// Moves the caret down one line, keeping its column -- multiline only. On
/// the last line, which no newline ends, it goes to the line's end, as every
/// text editor does.
pub fn move_down(value: &str, caret: &mut Caret, select: bool) {
    begin_move_extend(caret, select);
    let start = line_start(value, caret.pos);
    let end = line_end(value, caret.pos);
    if end >= value.len() {
        caret.pos = end;
        return;
    }
    let col = clusters(&value[start..caret.pos]);
    let next_start = end + 1;
    let next_end = line_end(value, next_start);
    caret.pos = col_to_byte(value, next_start, next_end, col);
}

/// Moves the caret up or down a **row as drawn**, of the `rows` its text is
/// broken in ([`field_rows`](super::controls::field_rows)), keeping its
/// column; past the first or the last, to the text's own end.
pub fn move_row(
    value: &str,
    caret: &mut Caret,
    rows: &[std::ops::Range<usize>],
    down: bool,
    select: bool,
) {
    begin_move_extend(caret, select);
    let at = super::controls::row_of(rows, caret.pos);
    let to = if down {
        Some(at + 1)
    } else {
        at.checked_sub(1)
    };
    let Some(row) = to.and_then(|to| rows.get(to)) else {
        caret.pos = if down { value.len() } else { 0 };
        return;
    };
    let col = clusters(&value[rows[at].start..caret.pos]);
    let pos = col_to_byte(value, row.start, row.end, col);
    // the end of a row that goes on is the next one's start
    let goes_on = rows.iter().any(|r| r.start == row.end) && pos == row.end && !row.is_empty();
    caret.pos = if goes_on { before(value, pos) } else { pos };
}

/// The boundary before byte `pos`.
pub fn before(value: &str, pos: usize) -> usize {
    prev_boundary(value, pos)
}

/// The byte offset of column `col` within the line `[start, end)` (clamped to
/// the line's cluster count).
fn col_to_byte(value: &str, start: usize, end: usize, col: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    value[start..end]
        .grapheme_indices(true)
        .nth(col)
        .map_or(end, |(i, _)| start + i)
}

/// Selects the whole string -- Ctrl+A.
pub fn select_all(value: &str, caret: &mut Caret) {
    caret.anchor = Some(0);
    caret.pos = value.len();
}

/// **Whether a selection from `from` to `to` takes `line` whole**, both in
/// the line's own bytes and `to` past its length when the selection goes on
/// into the next: it is then marked to the view's edge. It takes the line's
/// end with it, or everything written on it -- the last line of a selection,
/// which has no end of line in it, is a whole line too -- while a word at a
/// line's end is a word.
pub fn takes_line(line: &str, from: usize, to: usize) -> bool {
    let written = line.len() - line.trim_start().len();
    to > line.len() || (to == line.len() && from < to && from <= written)
}

// --- Layout helpers shared by the renderer and the hit-test ----------------

/// The `(line, column)` of byte `pos`: the line is the count of newlines before
/// it, the column the grapheme clusters since the line start.
pub fn line_col(value: &str, pos: usize) -> (usize, usize) {
    let line = value[..pos].bytes().filter(|&b| b == b'\n').count();
    let col = clusters(&value[line_start(value, pos)..pos]);
    (line, col)
}

/// The first visible column so a caret at `caret_col` stays within a `cols`-wide
/// window (right-anchored once it overflows). Stateless: recomputed each frame
/// from the caret alone, so there is no scroll offset to keep in sync.
pub fn h_scroll(caret_col: usize, cols: usize) -> usize {
    if cols == 0 || caret_col < cols {
        0
    } else {
        caret_col + 1 - cols
    }
}

/// **A text's undo and redo**, the one pile every editable text keeps: a
/// field's of the values it held, the code element's of the changes made
/// to it. What a step is belongs to the text; the rules are these: a run
/// of characters typed one after another is one step, any other change
/// starts one and drops what was undone, and anything that is not typing
/// (a step walked, the caret moved) ends the run.
#[derive(Clone, Debug)]
pub struct Steps<S> {
    undo: Vec<S>,
    redo: Vec<S>,
    /// Whether the last change was a character typed.
    typing: bool,
}

impl<S> Default for Steps<S> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            typing: false,
        }
    }
}

impl<S> Steps<S> {
    /// **A change made**, as `step`: `typed` for a character typed, which
    /// `join`s the step a run of typing is making rather than starting one.
    pub fn record(&mut self, step: S, typed: bool, join: impl FnOnce(&mut S, S)) {
        match self.undo.last_mut() {
            Some(last) if typed && self.typing => join(last, step),
            _ => self.undo.push(step),
        }
        self.typing = typed;
        self.redo.clear();
    }

    /// The run of typing is over: the next character starts a step.
    pub fn end_run(&mut self) {
        self.typing = false;
    }

    /// **The step to walk back** (or forward, with `redo`), taken off its
    /// pile, the run of typing ended; `None` with nothing to walk. What the
    /// walk leaves is [`put`](Self::put) on the other pile.
    pub fn take(&mut self, redo: bool) -> Option<S> {
        let step = if redo {
            self.redo.pop()
        } else {
            self.undo.pop()
        }?;
        self.typing = false;
        Some(step)
    }

    /// What walks a step taken back again: onto the undo pile after a redo
    /// (`redone`), onto the redo pile after an undo.
    pub fn put(&mut self, step: S, redone: bool) {
        if redone {
            self.undo.push(step);
        } else {
            self.redo.push(step);
        }
    }

    /// The step an undo would walk back, if any.
    pub fn last(&self) -> Option<&S> {
        self.undo.last()
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Nothing to undo or redo, as for a text set anew.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {

    /// **Two clicks select a word, three a line**: a word is the run the
    /// character under the pointer belongs to, spaces and punctuation being
    /// runs of their own, and neither ever crosses a line break.
    #[test]
    fn a_double_click_takes_a_word_and_a_triple_a_line() {
        let v = "say hello, world\nnext line";
        let at = |s: &str| v.find(s).unwrap();
        assert_eq!(unit_at(v, at("ello"), Unit::Word), (4, 9), "hello");
        assert_eq!(unit_at(v, at(", "), Unit::Word), (9, 10), "the comma");
        assert_eq!(unit_at(v, at(" world"), Unit::Word), (10, 11), "the space");
        assert_eq!(
            unit_at(v, at("\n"), Unit::Word),
            (11, 16),
            "past the end of a line: the word before it"
        );
        assert_eq!(unit_at(v, 2, Unit::Line), (0, 16), "the first line");
        assert_eq!(unit_at(v, at("line"), Unit::Line), (17, v.len()));
        assert_eq!(Unit::of_clicks(4), Unit::Line);
    }

    /// A drag after a double click grows the selection a word at a time, and
    /// keeps the word it started on whichever way it goes.
    #[test]
    fn a_drag_after_a_double_click_extends_by_words() {
        let v = "one two three";
        let held = unit_at(v, 5, Unit::Word);
        assert_eq!(held, (4, 7));
        let right = extend_by(v, held, 9, Unit::Word);
        assert_eq!(right.selection(), Some((4, v.len())));
        // the text got shorter, or its letters longer, with the button down
        assert_eq!(
            extend_by("ab", held, 1, Unit::Char).selection(),
            Some((1, 2))
        );
        assert_eq!(extend_by("\u{e9}", (1, 1), 2, Unit::Char).anchor, Some(0));
        let left = extend_by(v, held, 1, Unit::Word);
        assert_eq!(left.selection(), Some((0, 7)));
        assert_eq!(left.pos, 0, "the caret follows the pointer");
    }

    use super::*;

    fn caret(pos: usize) -> Caret {
        Caret { pos, anchor: None }
    }

    #[test]
    fn insert_and_backspace_move_the_caret() {
        let mut s = String::new();
        let mut c = caret(0);
        insert(&mut s, &mut c, "abc");
        assert_eq!((s.as_str(), c.pos), ("abc", 3));
        move_left(&s, &mut c, false);
        insert(&mut s, &mut c, "X");
        assert_eq!((s.as_str(), c.pos), ("abXc", 3));
        assert!(backspace(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("abc", 2));
        assert!(delete(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("ab", 2));
        assert!(!delete(&mut s, &mut c)); // nothing after the caret
    }

    #[test]
    fn backspace_at_start_is_a_no_op() {
        let mut s = "hi".to_string();
        let mut c = caret(0);
        assert!(!backspace(&mut s, &mut c));
        assert_eq!(s, "hi");
    }

    #[test]
    fn selection_replace_and_delete() {
        let mut s = "hello".to_string();
        let mut c = Caret {
            pos: 4,
            anchor: Some(1),
        };
        assert_eq!(selected(&s, &c), Some("ell"));
        // Typing over a selection replaces it.
        insert(&mut s, &mut c, "i");
        assert_eq!((s.as_str(), c.pos), ("hio", 2));
        // Backspace deletes a selection whole.
        let mut c = Caret {
            pos: 0,
            anchor: Some(3),
        };
        assert!(backspace(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("", 0));
    }

    #[test]
    fn shift_arrows_extend_then_unshifted_collapses() {
        let s = "abcd".to_string();
        let mut c = caret(1);
        move_right(&s, &mut c, true);
        move_right(&s, &mut c, true);
        assert_eq!(c.selection(), Some((1, 3)));
        // An unshifted left collapses to the selection start (no move past it).
        move_left(&s, &mut c, false);
        assert_eq!((c.pos, c.anchor), (1, None));
    }

    #[test]
    fn word_motion_skips_runs() {
        let s = "foo_bar baz".to_string();
        let mut c = caret(s.len());
        move_word_left(&s, &mut c, false);
        assert_eq!(&s[c.pos..], "baz");
        move_word_left(&s, &mut c, false);
        assert_eq!(&s[c.pos..], "foo_bar baz"); // whole first word (with `_`)
        move_word_right(&s, &mut c, false);
        assert_eq!(&s[..c.pos], "foo_bar");
    }

    /// A word-wise delete takes **one run** per press -- the word, then the
    /// separators -- where the motion crosses both in one step. Deleting is
    /// destructive, so it steps smaller than the caret does.
    #[test]
    fn word_delete_takes_one_run_per_press() {
        let mut s = "a, b".to_string();
        let mut c = caret(s.len());
        assert!(backspace_word(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("a, ", 3), "the word alone");
        assert!(backspace_word(&mut s, &mut c));
        assert_eq!(
            (s.as_str(), c.pos),
            ("a", 1),
            "then the comma and the space"
        );
        assert!(backspace_word(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("", 0));
        // Nothing left to remove: no change, and no event behind it.
        assert!(!backspace_word(&mut s, &mut c));

        let mut s = "a, b".to_string();
        let mut c = caret(0);
        assert!(delete_word(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), (", b", 0));
        assert!(delete_word(&mut s, &mut c));
        assert_eq!((s.as_str(), c.pos), ("b", 0));
        assert!(delete_word(&mut s, &mut c));
        assert_eq!(s, "");
        assert!(!delete_word(&mut s, &mut c));
    }

    /// ...and the motion still crosses to a word, which is the one place the
    /// two deliberately differ.
    #[test]
    fn word_motion_still_lands_on_a_word() {
        let s = "a, b".to_string();
        let mut c = caret(s.len());
        move_word_left(&s, &mut c, false);
        assert_eq!(c.pos, 3, "to the start of \"b\"");
        move_word_left(&s, &mut c, false);
        assert_eq!(c.pos, 0, "past the separators, to the start of \"a\"");
    }

    /// A selection wins over the word, in both directions -- the rule the plain
    /// Backspace/Delete already follow.
    #[test]
    fn word_delete_takes_the_selection_when_there_is_one() {
        for forward in [false, true] {
            let mut s = "hello world".to_string();
            let mut c = Caret {
                pos: 5,
                anchor: Some(0),
            };
            assert!(if forward {
                delete_word(&mut s, &mut c)
            } else {
                backspace_word(&mut s, &mut c)
            });
            assert_eq!((s.as_str(), c.pos), (" world", 0));
        }
    }

    #[test]
    fn home_end_are_line_aware() {
        let s = "one\ntwo".to_string();
        let mut c = caret(5); // between t and w on line 2
        move_home(&s, &mut c, false);
        assert_eq!(c.pos, 4); // start of "two"
        move_end(&s, &mut c, false);
        assert_eq!(c.pos, 7); // end of "two"
    }

    #[test]
    fn vertical_motion_keeps_the_column() {
        let s = "hello\nhi\nworld".to_string();
        let mut c = caret(4); // "hell|o" on line 1, col 4
        move_down(&s, &mut c, false);
        // Line 2 "hi" is shorter than col 4 -> clamps to its end.
        assert_eq!(c.pos, 8); // end of "hi"
        move_down(&s, &mut c, false);
        // Column carried is the clamped one (2) into "world".
        assert_eq!(&s[line_start(&s, c.pos)..c.pos], "wo");
        move_up(&s, &mut c, false);
        assert_eq!(c.pos, 8); // back to end of "hi"
    }

    #[test]
    fn up_on_the_first_line_goes_to_its_start_and_down_on_the_last_to_its_end() {
        let s = "abc\ndef".to_string();
        let mut c = caret(1);
        move_up(&s, &mut c, false);
        assert_eq!(c.pos, 0);
        c = caret(5);
        move_down(&s, &mut c, false);
        assert_eq!(c.pos, 7);
        // and extends a selection the same way
        c = caret(5);
        move_down(&s, &mut c, true);
        assert_eq!((c.anchor, c.pos), (Some(5), 7));
    }

    #[test]
    fn clamp_relands_on_char_boundaries() {
        let s = "áé".to_string(); // each char is 2 bytes
        let mut c = Caret {
            pos: 3,
            anchor: Some(1),
        };
        clamp(&s, &mut c);
        assert!(s.is_char_boundary(c.pos));
        assert_eq!(c.pos, 2);
        assert!(c.anchor.is_none_or(|a| s.is_char_boundary(a)));
    }

    #[test]
    fn a_byte_is_on_a_line_and_a_column() {
        let s = "ab\ncde\nf";
        assert_eq!(line_col(s, 5), (1, 2)); // "cd|e"
    }

    #[test]
    fn h_scroll_keeps_the_caret_visible() {
        assert_eq!(h_scroll(3, 10), 0); // fits: no scroll
        assert_eq!(h_scroll(12, 10), 3); // caret past the window: right-anchored
        assert_eq!(h_scroll(9, 10), 0); // exactly the last visible cell
        assert_eq!(h_scroll(5, 0), 0); // degenerate width
    }

    #[test]
    fn a_line_is_taken_whole_with_its_end_or_with_all_that_is_written_on_it() {
        let line = "    word two";
        assert!(takes_line(line, 6, 13), "its end with it");
        assert!(takes_line(line, 0, 12), "all of it");
        assert!(takes_line(line, 4, 12), "but for its indentation");
        assert!(!takes_line(line, 9, 12), "its last word");
        assert!(!takes_line(line, 0, 8), "its first word");
        assert!(!takes_line("", 0, 0), "nothing of an empty line");
        assert!(takes_line("", 0, 1), "an empty line's end");
    }

    #[test]
    fn select_all_spans_the_string() {
        let s = "abc".to_string();
        let mut c = caret(1);
        select_all(&s, &mut c);
        assert_eq!(c.selection(), Some((0, 3)));
    }
}

/// The caret over shaped text: what the walk above does to a line the face
/// shapes, read back through the face's own measures.
#[cfg(all(test, feature = "font-atlas"))]
mod shaped_tests {
    use unicode_segmentation::UnicodeSegmentation;

    use super::{self as textedit, Caret};
    use clausters_gui_draw::font::{atlas, byte_at, caret_x, spans};

    /// **A caret walks a mixed line cluster by cluster, logically, and is
    /// drawn where it stands**: the arrows step one cluster at a time through
    /// Latin, a Hebrew word and Latin again; inside the Hebrew word each step
    /// moves the drawn caret left, elsewhere right; and a click at the place
    /// a caret is drawn lands on that caret.
    #[test]
    fn a_caret_walks_a_mixed_line_and_lands_where_it_was_clicked() {
        assert!(atlas::set_embedded());
        let line = "ab \u{05E9}\u{05DC}\u{05D5}\u{05DD} cd";
        let scale = 2.0;
        let mut caret = Caret::default();
        let mut walked = vec![0];
        while caret.pos < line.len() {
            textedit::move_right(line, &mut caret, false);
            walked.push(caret.pos);
        }
        let boundaries: Vec<usize> = line
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .chain(std::iter::once(line.len()))
            .collect();
        assert_eq!(walked, boundaries, "one cluster a step");
        let xs: Vec<f32> = walked.iter().map(|&at| caret_x(line, at, scale)).collect();
        let hebrew = 3..11; // the bytes of the Hebrew word
        for (i, pair) in walked.windows(2).enumerate() {
            let inside = hebrew.contains(&pair[0]) && hebrew.contains(&pair[1]);
            if inside {
                assert!(xs[i + 1] < xs[i], "leftward inside the word: {xs:?}");
            }
        }
        assert!(
            xs[1] > xs[0] && xs.last() > xs.get(xs.len() - 2),
            "rightward in Latin"
        );
        for &at in &walked {
            let x = caret_x(line, at, scale);
            let landed = byte_at(line, x, scale);
            assert_eq!(
                caret_x(line, landed, scale),
                x,
                "a click at {x} lands on the caret drawn there ({at})"
            );
        }
    }

    /// **A selection across a change of direction copies the logical text
    /// and paints every run it covers**: from inside the Latin into the
    /// Hebrew word, the copy is the bytes between the two ends, and the
    /// highlight is two spans, one in each run.
    #[test]
    fn a_selection_across_a_direction_change_paints_both_runs() {
        assert!(atlas::set_embedded());
        let line = "ab \u{05E9}\u{05DC}\u{05D5}\u{05DD} cd";
        let caret = Caret {
            pos: 7,
            anchor: Some(1),
        };
        assert_eq!(textedit::selected(line, &caret), Some("b \u{05E9}\u{05DC}"));
        let spans = spans(line, 1, 7, 2.0);
        assert_eq!(spans.len(), 2, "{spans:?}");
    }

    /// **A mark goes with its base**: an arrow steps over a letter and its
    /// combining mark at once, and a backspace takes both back.
    #[test]
    fn an_arrow_and_a_backspace_take_a_cluster_whole() {
        let mut value = String::from("e\u{0301}x");
        let mut caret = Caret::default();
        textedit::move_right(&value, &mut caret, false);
        assert_eq!(caret.pos, 3);
        textedit::backspace(&mut value, &mut caret);
        assert_eq!((value.as_str(), caret.pos), ("x", 0));
    }
}
