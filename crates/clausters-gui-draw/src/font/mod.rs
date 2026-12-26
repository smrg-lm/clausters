//! A compact embedded bitmap font, drawn as pixel quads through the painter.
//!
//! Controls need legible labels and values; the host stays dependency-free, so
//! rather than a font-rasterizer crate it embeds one tiny fixed-cell font and
//! emits each lit font-pixel as a small filled rectangle into the same [`Mesh`]
//! the rest of the chrome uses -- no texture, no second pipeline.
//!
//! **The cell is declared and the face is drawn to fit it, never the other way
//! round.** [`GLYPH_H`] is the **body box**: the seven rows a capital fills, and
//! the height every layout reserves ([`height`]). A glyph may put ink *outside*
//! that box -- [`ASCENT`] rows above it for a diacritic, [`DESCENT`] below for a
//! descender -- the way a real typeface overshoots its cap height. That split is
//! what let lowercase and Latin-1 land without moving a single rectangle: the
//! box is the same seven rows it always was, drawn at the same origin, so every
//! shipped GuiDef lays out exactly as before.
//!
//! The glyph set covers ASCII (letters in **both** cases, digits, and the
//! punctuation an OSC message and free text need) plus the Latin-1 letters,
//! which are **composed rather than enumerated**: a base glyph plus a mark
//! placed two rows above its own topmost ink ([`decompose`]). So `á` is `a`
//! with an acute, `Ñ` is `N` with a tilde, and adding a mark is one row of a
//! table rather than ninety-six hand-drawn bitmaps. The marks are there **on
//! their own** as well (`` ` ``, `´`, `¨`, `¯`, `¸`), since a dead key leaves
//! one standing whenever the letter after it takes no accent. Anything else
//! falls back to a box.
//!
//! **A host draws with a real typeface** (`atlas`, the `font-atlas` feature,
//! on by default): the same entry points then measure and emit through a
//! rasterized glyph atlas, with the face the crate carries unless another is
//! named. Every one of them asks `atlas::has_face` first, so the bitmap is the
//! floor -- a host with no face loaded, as one built without the feature and
//! as every test's is, draws what this module draws. The two differ in one
//! visible way: a bitmap glyph's own pixels must stay equal, so it is drawn at
//! whole steps of the screen's pixels ([`bitmap_pixel`]) whatever size was
//! asked, while with an atlas the size is continuous.
//!
//! **With a face loaded, text is shaped** (`shape`): a string is turned
//! into the glyphs that draw it, in the order they stand -- right-to-left
//! runs, joined Arabic, marks over their bases, reordered Devanagari -- and
//! [`width`], [`text`], the ellipsis and the wrap all read that one result,
//! so what is measured is what is drawn. The bitmap is never shaped.

use crate::paint::Mesh;
use crate::rect::Rect;
use crate::theme::Color;

#[cfg(feature = "font-atlas")]
pub mod atlas;
mod lucide;
pub mod outline;
#[cfg(feature = "font-atlas")]
pub mod shape;

/// **The symbol set**: the characters the host draws as its own icons, each at
/// the Unicode codepoint that means it.
///
/// A widget's `icon` is any character; these are the ones the host draws
/// itself, as shapes in a glyph's cell -- crisp at any size, and the same with
/// or without a typeface loaded. The chrome reads them from here rather than
/// drawing its marks by hand -- a chooser's marker, a checked entry, a
/// stepper's arrows.
pub mod symbol {
    pub const CHECK: char = '\u{2713}';
    pub const CLOSE: char = '\u{2715}';
    pub const LEFT: char = '\u{2190}';
    pub const UP: char = '\u{2191}';
    pub const RIGHT: char = '\u{2192}';
    pub const DOWN: char = '\u{2193}';
    pub const PLAY: char = '\u{25B6}';
    pub const POINT_UP: char = '\u{25B4}';
    pub const POINT_RIGHT: char = '\u{25B8}';
    pub const POINT_DOWN: char = '\u{25BE}';
    pub const POINT_LEFT: char = '\u{25C2}';
    pub const STOP: char = '\u{25A0}';
    pub const RECORD: char = '\u{25CF}';
    pub const PAUSE: char = '\u{23F8}';
    pub const LOOP: char = '\u{21BB}';
    pub const MENU: char = '\u{2261}';
    pub const BULLET: char = '\u{2022}';

    /// Every symbol the bitmap face draws -- what a test walks, and what a
    /// reference lists.
    pub const ALL: [char; 17] = [
        CHECK,
        CLOSE,
        LEFT,
        UP,
        RIGHT,
        DOWN,
        PLAY,
        POINT_UP,
        POINT_RIGHT,
        POINT_DOWN,
        POINT_LEFT,
        STOP,
        RECORD,
        PAUSE,
        LOOP,
        MENU,
        BULLET,
    ];
}

/// Glyph cell width: 5 columns, with one column of spacing after each glyph.
pub const GLYPH_W: usize = 5;
/// The **body box**: the rows a capital fills, and the line height every layout
/// reserves. Ink outside it ([`ASCENT`], [`DESCENT`]) is overshoot, not size.
pub const GLYPH_H: usize = 7;
/// Rows a glyph may reach **above** the body box -- where a diacritic goes.
/// Only an accented *capital* uses them: a lowercase letter's mark sits over
/// its x-height, inside the box.
pub const ASCENT: usize = 2;
/// Rows a glyph may reach **below** the body box -- a descender's tail, and the
/// cedilla.
pub const DESCENT: usize = 1;
/// The rows one glyph bitmap carries: the ascent, the body, the descent.
const ROWS: usize = ASCENT + GLYPH_H + DESCENT;
const ADVANCE: usize = GLYPH_W + 1;

/// The default glyph scale (the `text_size` prop's default): font-pixels per
/// cell pixel.
///
/// **13.5 pixels to the em**: a capital 9.8 logical pixels high in a line of
/// control of 18, which on a display scaled by a third is an em of 18 whole
/// pixels. The boxes around the text are compact and the text is not.
pub const DEFAULT_SIZE: f32 = 1.4;

/// One glyph: `ROWS` row bytes, index 0 the topmost ascent row and
/// `ASCENT + GLYPH_H` the descent. Bit 4 (`0x10`) is the leftmost of 5 columns.
type Bitmap = [u8; ROWS];

/// A glyph whose ink stays inside the body box -- every capital, every digit,
/// and the lowercase letters without a tail.
const fn body(rows: [u8; GLYPH_H]) -> Bitmap {
    [
        0, 0, rows[0], rows[1], rows[2], rows[3], rows[4], rows[5], rows[6], 0,
    ]
}

/// ...and one that hangs a `tail` row below the box (`g`, `j`, `p`, `q`, `y`).
const fn descending(rows: [u8; GLYPH_H], tail: u8) -> Bitmap {
    [
        0, 0, rows[0], rows[1], rows[2], rows[3], rows[4], rows[5], rows[6], tail,
    ]
}

/// ...and a **subscript digit**: a figure three columns wide and five rows
/// tall, its foot hung below the line as a subscript's is (`A\u{2084}`, the
/// A of the fourth octave).
const fn subscript(rows: [u8; 5]) -> Bitmap {
    [0, 0, 0, 0, 0, rows[0], rows[1], rows[2], rows[3], rows[4]]
}

/// A **mark** a Latin-1 letter is composed with: two rows drawn above the
/// base's own topmost ink, or -- the cedilla -- one row hung under it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Acute,
    Grave,
    Circumflex,
    Diaeresis,
    Tilde,
    Ring,
    /// Under the letter rather than over it, so it lands in the descent row.
    Cedilla,
    /// Neither over nor under: a stroke drawn *through* the body (`ø`).
    Slash,
}

impl Mark {
    /// The two rows this mark draws, top first. The cedilla and the slash draw
    /// elsewhere and answer with nothing here.
    fn rows(self) -> [u8; 2] {
        match self {
            // A stroke leaning right, and its mirror.
            Mark::Acute => [0x02, 0x04],
            Mark::Grave => [0x08, 0x04],
            Mark::Circumflex => [0x04, 0x0A],
            Mark::Diaeresis => [0x00, 0x0A],
            // The hump on the upper row, its two ends on the lower one.
            Mark::Tilde => [0x0C, 0x13],
            Mark::Ring => [0x0E, 0x0A],
            Mark::Cedilla | Mark::Slash => [0x00, 0x00],
        }
    }
}

/// A Latin-1 letter as **the base it is drawn from and the mark over it**, or
/// `None` for a character that is a bitmap of its own.
///
/// `i` and `j` decompose to their **dotless** forms, so an accent replaces the
/// dot instead of stacking on it -- which is what the letters mean, and what
/// keeps `í` inside the body box like every other lowercase.
fn decompose(c: char) -> Option<(char, Mark)> {
    Some(match c {
        'À' => ('A', Mark::Grave),
        'Á' => ('A', Mark::Acute),
        'Â' => ('A', Mark::Circumflex),
        'Ã' => ('A', Mark::Tilde),
        'Ä' => ('A', Mark::Diaeresis),
        'Å' => ('A', Mark::Ring),
        'Ç' => ('C', Mark::Cedilla),
        'È' => ('E', Mark::Grave),
        'É' => ('E', Mark::Acute),
        'Ê' => ('E', Mark::Circumflex),
        'Ë' => ('E', Mark::Diaeresis),
        'Ì' => ('I', Mark::Grave),
        'Í' => ('I', Mark::Acute),
        'Î' => ('I', Mark::Circumflex),
        'Ï' => ('I', Mark::Diaeresis),
        'Ñ' => ('N', Mark::Tilde),
        'Ò' => ('O', Mark::Grave),
        'Ó' => ('O', Mark::Acute),
        'Ô' => ('O', Mark::Circumflex),
        'Õ' => ('O', Mark::Tilde),
        'Ö' => ('O', Mark::Diaeresis),
        'Ø' => ('O', Mark::Slash),
        'Ù' => ('U', Mark::Grave),
        'Ú' => ('U', Mark::Acute),
        'Û' => ('U', Mark::Circumflex),
        'Ü' => ('U', Mark::Diaeresis),
        'Ý' => ('Y', Mark::Acute),
        'à' => ('a', Mark::Grave),
        'á' => ('a', Mark::Acute),
        'â' => ('a', Mark::Circumflex),
        'ã' => ('a', Mark::Tilde),
        'ä' => ('a', Mark::Diaeresis),
        'å' => ('a', Mark::Ring),
        'ç' => ('c', Mark::Cedilla),
        'è' => ('e', Mark::Grave),
        'é' => ('e', Mark::Acute),
        'ê' => ('e', Mark::Circumflex),
        'ë' => ('e', Mark::Diaeresis),
        // The dotless forms: the mark takes the dot's place.
        'ì' => ('\u{131}', Mark::Grave),
        'í' => ('\u{131}', Mark::Acute),
        'î' => ('\u{131}', Mark::Circumflex),
        'ï' => ('\u{131}', Mark::Diaeresis),
        'ñ' => ('n', Mark::Tilde),
        'ò' => ('o', Mark::Grave),
        'ó' => ('o', Mark::Acute),
        'ô' => ('o', Mark::Circumflex),
        'õ' => ('o', Mark::Tilde),
        'ö' => ('o', Mark::Diaeresis),
        'ø' => ('o', Mark::Slash),
        'ù' => ('u', Mark::Grave),
        'ú' => ('u', Mark::Acute),
        'û' => ('u', Mark::Circumflex),
        'ü' => ('u', Mark::Diaeresis),
        'ý' => ('y', Mark::Acute),
        'ÿ' => ('y', Mark::Diaeresis),
        _ => return None,
    })
}

/// The bitmap of a character that is not composed from another one.
fn base(c: char) -> Bitmap {
    match c {
        ' ' | '\u{a0}' => body([0, 0, 0, 0, 0, 0, 0]),
        '0' => body([0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
        '1' => body([0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        '2' => body([0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F]),
        '3' => body([0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E]),
        '4' => body([0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
        '5' => body([0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
        '6' => body([0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
        '7' => body([0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
        '8' => body([0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
        '9' => body([0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
        'A' => body([0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'B' => body([0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
        'C' => body([0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
        'D' => body([0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E]),
        'E' => body([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
        'F' => body([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
        'G' => body([0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
        'H' => body([0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'I' => body([0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        'J' => body([0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C]),
        'K' => body([0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
        'L' => body([0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
        'M' => body([0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11]),
        'N' => body([0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11]),
        'O' => body([0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'P' => body([0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
        'Q' => body([0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
        'R' => body([0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
        'S' => body([0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
        'T' => body([0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        'U' => body([0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'V' => body([0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
        'W' => body([0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11]),
        'X' => body([0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
        'Y' => body([0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04]),
        'Z' => body([0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
        // Lowercase: an x-height of five rows (the box's rows 2-6), the
        // ascenders reaching its top and the tails hanging one row under it.
        'a' => body([0, 0, 0x0E, 0x01, 0x0F, 0x11, 0x0F]),
        'b' => body([0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E]),
        'c' => body([0, 0, 0x0E, 0x11, 0x10, 0x11, 0x0E]),
        'd' => body([0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F]),
        'e' => body([0, 0, 0x0E, 0x11, 0x1F, 0x10, 0x0E]),
        'f' => body([0x06, 0x08, 0x1C, 0x08, 0x08, 0x08, 0x08]),
        'g' => descending([0, 0, 0x0F, 0x11, 0x0F, 0x01, 0x11], 0x0E),
        'h' => body([0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11]),
        'i' => body([0x04, 0, 0x0C, 0x04, 0x04, 0x04, 0x0E]),
        'j' => descending([0x02, 0, 0x06, 0x02, 0x02, 0x02, 0x12], 0x0C),
        'k' => body([0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12]),
        'l' => body([0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        'm' => body([0, 0, 0x1A, 0x15, 0x15, 0x15, 0x15]),
        'n' => body([0, 0, 0x1E, 0x11, 0x11, 0x11, 0x11]),
        'o' => body([0, 0, 0x0E, 0x11, 0x11, 0x11, 0x0E]),
        'p' => descending([0, 0, 0x1E, 0x11, 0x11, 0x11, 0x1E], 0x10),
        'q' => descending([0, 0, 0x0F, 0x11, 0x11, 0x11, 0x0F], 0x01),
        'r' => body([0, 0, 0x16, 0x18, 0x10, 0x10, 0x10]),
        's' => body([0, 0, 0x0F, 0x10, 0x0E, 0x01, 0x1E]),
        't' => body([0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06]),
        'u' => body([0, 0, 0x11, 0x11, 0x11, 0x13, 0x0D]),
        'v' => body([0, 0, 0x11, 0x11, 0x11, 0x0A, 0x04]),
        'w' => body([0, 0, 0x11, 0x11, 0x15, 0x15, 0x0A]),
        'x' => body([0, 0, 0x11, 0x0A, 0x04, 0x0A, 0x11]),
        'y' => descending([0, 0, 0x11, 0x11, 0x0F, 0x01, 0x11], 0x0E),
        'z' => body([0, 0, 0x1F, 0x02, 0x04, 0x08, 0x1F]),
        // The dotless forms an accented `i`/`j` is composed from.
        '\u{131}' => body([0, 0, 0x0C, 0x04, 0x04, 0x04, 0x0E]),
        '.' => body([0, 0, 0, 0, 0, 0x0C, 0x0C]),
        ',' => body([0, 0, 0, 0, 0x0C, 0x04, 0x08]),
        '-' => body([0, 0, 0, 0x1F, 0, 0, 0]),
        '+' => body([0, 0x04, 0x04, 0x1F, 0x04, 0x04, 0]),
        ':' => body([0, 0x0C, 0x0C, 0, 0x0C, 0x0C, 0]),
        ';' => body([0, 0x0C, 0x0C, 0, 0x0C, 0x04, 0x08]),
        '/' => body([0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10]),
        '\\' => body([0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01]),
        '(' => body([0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02]),
        ')' => body([0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08]),
        '[' => body([0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E]),
        ']' => body([0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E]),
        '{' => body([0x06, 0x08, 0x08, 0x10, 0x08, 0x08, 0x06]),
        '}' => body([0x0C, 0x02, 0x02, 0x01, 0x02, 0x02, 0x0C]),
        '%' => body([0x19, 0x1A, 0x04, 0x08, 0x0B, 0x13, 0x00]),
        // The characters an OSC message and free text need beyond labels: an
        // underscore (SynthDef/param names), the bracket/quote/compare/sign set.
        '_' => body([0, 0, 0, 0, 0, 0, 0x1F]),
        '=' => body([0, 0, 0x1F, 0, 0x1F, 0, 0]),
        '<' => body([0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02]),
        '>' => body([0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08]),
        '"' => body([0x0A, 0x0A, 0x0A, 0, 0, 0, 0]),
        '\'' => body([0x04, 0x04, 0x04, 0, 0, 0, 0]),
        '?' => body([0x0E, 0x11, 0x01, 0x02, 0x04, 0, 0x04]),
        '!' => body([0x04, 0x04, 0x04, 0x04, 0x04, 0, 0x04]),
        '*' => body([0, 0x04, 0x15, 0x0E, 0x15, 0x04, 0]),
        '#' => body([0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A]),
        '&' => body([0x08, 0x14, 0x14, 0x08, 0x15, 0x12, 0x0D]),
        '@' => body([0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E]),
        '|' => body([0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        '~' => body([0, 0, 0x0C, 0x13, 0, 0, 0]),
        '^' => body([0x04, 0x0A, 0x11, 0, 0, 0, 0]),
        '$' => body([0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04]),
        // The Latin-1 marks and signs that are not a letter with something over
        // it -- the ones a Spanish, French or German label actually reaches for.
        '¡' => body([0x04, 0, 0x04, 0x04, 0x04, 0x04, 0x04]),
        '¿' => body([0x04, 0, 0x04, 0x08, 0x10, 0x11, 0x0E]),
        '«' => body([0, 0x05, 0x0A, 0x14, 0x0A, 0x05, 0]),
        '»' => body([0, 0x14, 0x0A, 0x05, 0x0A, 0x14, 0]),
        '°' => body([0x0E, 0x0A, 0x0E, 0, 0, 0, 0]),
        '·' => body([0, 0, 0, 0x0C, 0x0C, 0, 0]),
        '±' => body([0x04, 0x04, 0x1F, 0x04, 0x04, 0, 0x1F]),
        '×' => body([0, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0]),
        '÷' => body([0, 0x04, 0, 0x1F, 0, 0x04, 0]),
        'µ' => descending([0, 0, 0x11, 0x11, 0x11, 0x13, 0x1D], 0x10),
        '§' => body([0x0E, 0x10, 0x0E, 0x11, 0x0E, 0x01, 0x0E]),
        '©' => body([0x0E, 0x11, 0x17, 0x15, 0x17, 0x11, 0x0E]),
        'ª' => body([0x0E, 0x02, 0x0E, 0x0A, 0x0E, 0, 0]),
        'º' => body([0x0E, 0x0A, 0x0E, 0, 0x0E, 0, 0]),
        '¢' => body([0x04, 0x0E, 0x14, 0x14, 0x14, 0x0E, 0x04]),
        '£' => body([0x06, 0x08, 0x08, 0x1C, 0x08, 0x08, 0x1F]),
        '¥' => body([0x11, 0x0A, 0x04, 0x1F, 0x04, 0x1F, 0x04]),
        // The letters Latin-1 spells that no base plus a mark makes.
        'ß' => body([0x0C, 0x12, 0x12, 0x1C, 0x12, 0x12, 0x1C]),
        'Æ' => body([0x0F, 0x14, 0x14, 0x1F, 0x14, 0x14, 0x17]),
        'æ' => body([0, 0, 0x1A, 0x05, 0x1F, 0x14, 0x0B]),
        // The Icelandic pair: an eth is a struck D, a thorn a P on a stem.
        'Ð' => body([0x0E, 0x09, 0x09, 0x1D, 0x09, 0x09, 0x0E]),
        'ð' => body([0x0C, 0x0A, 0x06, 0x0B, 0x11, 0x11, 0x0E]),
        'Þ' => body([0x10, 0x1C, 0x12, 0x12, 0x1C, 0x10, 0x10]),
        'þ' => descending([0x10, 0x10, 0x1C, 0x12, 0x12, 0x1C, 0x10], 0x10),
        // **The accents on their own**, drawn as the marks a composed letter
        // wears ([`Mark::rows`]) with nothing under them -- what a dead key
        // leaves when the letter after it takes no accent, or when the next
        // press is the space that says "the mark itself". A keyboard produces
        // every one of these, so a field that boxed them looked broken at the
        // one moment a reader was testing exactly this.
        '`' => body([0x08, 0x04, 0, 0, 0, 0, 0]),
        '\u{b4}' => body([0x02, 0x04, 0, 0, 0, 0, 0]),
        '\u{a8}' => body([0x0A, 0, 0, 0, 0, 0, 0]),
        '\u{af}' => body([0x0E, 0, 0, 0, 0, 0, 0]),
        // Under the line, where the letter it belongs to wears it.
        '\u{b8}' => body([0, 0, 0, 0, 0, 0, 0x0C]),
        // The single-cell ellipsis clipped text ends in.
        '\u{2026}' => body([0, 0, 0, 0, 0, 0, 0x15]),
        // The subscript digits, an octave's number on a note's name.
        '\u{2080}' => subscript([0x0E, 0x0A, 0x0A, 0x0A, 0x0E]),
        '\u{2081}' => subscript([0x04, 0x0C, 0x04, 0x04, 0x0E]),
        '\u{2082}' => subscript([0x0E, 0x02, 0x0E, 0x08, 0x0E]),
        '\u{2083}' => subscript([0x0E, 0x02, 0x06, 0x02, 0x0E]),
        '\u{2084}' => subscript([0x0A, 0x0A, 0x0E, 0x02, 0x02]),
        '\u{2085}' => subscript([0x0E, 0x08, 0x0E, 0x02, 0x0E]),
        '\u{2086}' => subscript([0x0E, 0x08, 0x0E, 0x0A, 0x0E]),
        '\u{2087}' => subscript([0x0E, 0x02, 0x04, 0x04, 0x04]),
        '\u{2088}' => subscript([0x0E, 0x0A, 0x0E, 0x0A, 0x0E]),
        '\u{2089}' => subscript([0x0E, 0x0A, 0x0E, 0x02, 0x0E]),
        FIGURE_SPACE => body([0; 7]),
        _ => body([0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]), // fallback box
    }
}

/// The bitmap `c` draws: its own, or a base with a mark composed onto it.
fn glyph(c: char) -> Bitmap {
    let Some((from, mark)) = decompose(c) else {
        return base(c);
    };
    let mut rows = base(from);
    match mark {
        // Under the letter: the cedilla hangs in the descent row.
        Mark::Cedilla => rows[ROWS - 1] = 0x0C,
        // Through it: the stroke crosses the body's middle rows.
        Mark::Slash => {
            for (i, bits) in [0x02, 0x04, 0x08].into_iter().enumerate() {
                rows[ASCENT + 2 + i] |= bits;
            }
        }
        // Over it, two rows above the base's **own** topmost ink -- which puts a
        // lowercase mark over its x-height, inside the body box, and only lifts
        // a capital's into the ascent.
        over => {
            let top = rows.iter().position(|&b| b != 0).unwrap_or(ASCENT);
            for (i, bits) in over.rows().into_iter().enumerate() {
                if let Some(row) = rows.get_mut((top + i).wrapping_sub(2)) {
                    *row |= bits;
                }
            }
        }
    }
    rows
}

/// **One character's nominal advance** at `scale` -- the cell the fixed-pitch
/// face steps by, and the unit of the size roles that are sized to hold text.
///
/// It is a property of the *face*, so a table that reserves room for N
/// characters asks here instead of restating the cell. What a proportional face
/// would make variable is the width of a **string** ([`width`]), which is
/// measured where the string changes, never in a layout pass.
pub fn advance(scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return atlas::with(|a| a.nominal_advance(scale));
    }
    ADVANCE as f32 * scale
}

/// How far the pen steps over **one character** at `scale`: the nominal cell
/// for the fixed-pitch bitmap, the face's own advance for a loaded typeface.
///
/// This is the proportional seam, and it is what [`width`] is a sum of. Nothing
/// in a layout pass calls it -- a measurement happens where a string changes.
///
/// **Answered from a table once asked.** A whole frame measures the same few
/// hundred characters at the same two or three sizes over and over -- every
/// label a container hugs, every entry an ellipsis cuts, every symbol a
/// toolbar centres -- and the answer took a scan of the symbols, a lock on
/// the outlines and the face's own metrics each time. The table is the
/// thread's, and it is emptied when what it was read from changes: a face
/// loaded, outlines sent ([`generation`]).
pub fn advance_of(c: char, scale: f32) -> f32 {
    thread_local! {
        static KEPT: std::cell::RefCell<outline::Kept<f32>> =
            std::cell::RefCell::new((u64::MAX, std::collections::HashMap::new()));
    }
    let now = generation();
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.0 != now {
            kept.0 = now;
            kept.1.clear();
        }
        *kept
            .1
            .entry((c, scale.to_bits()))
            .or_insert_with(|| measure_advance(c, scale))
    })
}

/// **What the text is measured against**: a number that moves whenever a
/// face is loaded or a window sends outlines, so a measurement kept from
/// before is not answered after.
pub fn generation() -> u64 {
    #[cfg(feature = "font-atlas")]
    let face = atlas::epoch();
    #[cfg(not(feature = "font-atlas"))]
    let face = 0u64;
    face.wrapping_mul(1 << 32)
        .wrapping_add(outline::generation())
}

/// [`advance_of`], measured.
fn measure_advance(c: char, scale: f32) -> f32 {
    // A symbol takes the bitmap's cell whatever face is loaded: it is drawn
    // as a shape in that cell ([`symbol_shape`]), and so is a character a
    // window brought the outline of ([`outline`]).
    if symbol::ALL.contains(&c) {
        return ADVANCE as f32 * scale;
    }
    if let Some(step) = outline::advance(c, scale) {
        return step;
    }
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return atlas::with(|a| a.advance_of(c, scale));
    }
    advance(scale)
}

/// **Draws symbol `c` as a shape** in the cell whose body box's top-left is
/// `(x, y)` -- triangles, discs, bars and strokes, not pixels -- and answers
/// whether `c` is one of the set.
///
/// A symbol is a mark the chrome draws (a transport's play, a check, an arrow),
/// and a mark drawn as a scaled bitmap is a staircase beside the smooth text of
/// a loaded face, while most faces have no play triangle at all. As a shape it
/// is crisp at any size and the same with or without a face.
fn symbol_shape(mesh: &mut Mesh, c: char, x: f32, y: f32, scale: f32, color: Color) -> bool {
    if !symbol::ALL.contains(&c) {
        return false;
    }
    let w = GLYPH_W as f32 * scale;
    let h = GLYPH_H as f32 * scale;
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    let stroke = scale.max(1.0);
    let at = |fx: f32, fy: f32| [x + w * fx, y + h * fy];
    // An arrow: its shaft and its head, pointing from `from` to `to`.
    let arrow = |mesh: &mut Mesh, from: [f32; 2], to: [f32; 2]| {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (ux, uy) = (dx / len, dy / len);
        let head = w * 0.45;
        let base = [to[0] - ux * head, to[1] - uy * head];
        mesh.line(from, base, stroke, color);
        mesh.tri(
            to,
            [base[0] - uy * head * 0.6, base[1] + ux * head * 0.6],
            [base[0] + uy * head * 0.6, base[1] - ux * head * 0.6],
            color,
        );
    };
    match c {
        symbol::PLAY => mesh.tri(at(0.12, 0.1), at(0.12, 0.9), at(0.98, 0.5), color),
        symbol::STOP => {
            let side = w * 0.82;
            mesh.rect(
                Rect::new(cx - side * 0.5, cy - side * 0.5, side, side),
                color,
            );
        }
        symbol::RECORD => mesh.disc(cx, cy, w * 0.45, color),
        symbol::PAUSE => {
            let (bw, bh) = (w * 0.3, h * 0.72);
            mesh.rect(Rect::new(x + w * 0.08, cy - bh * 0.5, bw, bh), color);
            mesh.rect(Rect::new(x + w * 0.62, cy - bh * 0.5, bw, bh), color);
        }
        symbol::POINT_RIGHT => mesh.tri(at(0.25, 0.25), at(0.25, 0.75), at(0.85, 0.5), color),
        symbol::POINT_LEFT => mesh.tri(at(0.75, 0.25), at(0.75, 0.75), at(0.15, 0.5), color),
        symbol::POINT_DOWN => mesh.tri(at(0.05, 0.35), at(0.95, 0.35), at(0.5, 0.72), color),
        symbol::POINT_UP => mesh.tri(at(0.05, 0.65), at(0.95, 0.65), at(0.5, 0.28), color),
        symbol::CHECK => {
            mesh.line(at(0.05, 0.55), at(0.38, 0.85), stroke * 1.5, color);
            mesh.line(at(0.38, 0.85), at(0.98, 0.18), stroke * 1.5, color);
        }
        symbol::CLOSE => {
            mesh.line(at(0.1, 0.2), at(0.9, 0.8), stroke * 1.5, color);
            mesh.line(at(0.1, 0.8), at(0.9, 0.2), stroke * 1.5, color);
        }
        symbol::MENU => {
            for fy in [0.2, 0.5, 0.8] {
                mesh.rect(Rect::new(x, y + h * fy - stroke * 0.5, w, stroke), color);
            }
        }
        symbol::BULLET => mesh.disc(cx, cy, w * 0.25, color),
        symbol::LEFT => arrow(mesh, at(0.95, 0.5), at(0.02, 0.5)),
        symbol::RIGHT => arrow(mesh, at(0.05, 0.5), at(0.98, 0.5)),
        symbol::UP => arrow(mesh, at(0.5, 0.95), at(0.5, 0.05)),
        symbol::DOWN => arrow(mesh, at(0.5, 0.05), at(0.5, 0.95)),
        symbol::LOOP => {
            // A ring run clockwise from just right of the top round to just
            // left of it, and at its end a head pointing on along the ring,
            // across the gap -- the arrow of a thing that comes round again.
            let r = w.min(h) * 0.42;
            let pi = std::f32::consts::PI;
            let (from, to) = (-0.5 * pi + 0.55, 1.5 * pi - 0.75);
            let point = |t: f32| [cx + r * t.cos(), cy + r * t.sin()];
            let steps = 24;
            for k in 0..steps {
                let a0 = from + (to - from) * k as f32 / steps as f32;
                let a1 = from + (to - from) * (k + 1) as f32 / steps as f32;
                mesh.line(point(a0), point(a1), stroke * 0.8, color);
            }
            // The head sits on the ring's end: its base across the ring, its
            // tip on along the clockwise tangent.
            let (end, head) = (point(to), w * 0.5);
            let (tx, ty) = (-to.sin(), to.cos());
            let (nx, ny) = (to.cos(), to.sin());
            mesh.tri(
                [end[0] + tx * head * 0.75, end[1] + ty * head * 0.75],
                [end[0] + nx * head * 0.5, end[1] + ny * head * 0.5],
                [end[0] - nx * head * 0.5, end[1] - ny * head * 0.5],
                color,
            );
        }
        _ => return false,
    }
    true
}

/// One glyph of the bitmap face, its body box's top-left at `(x, y)`.
fn bitmap_glyph(mesh: &mut Mesh, ch: char, x: f32, y: f32, scale: f32, color: Color) {
    let top = y - ASCENT as f32 * scale;
    for (row, bits) in glyph(ch).iter().enumerate() {
        for col in 0..GLYPH_W {
            if bits & (0x10 >> col) != 0 {
                mesh.rect(
                    Rect::new(
                        x + col as f32 * scale,
                        top + row as f32 * scale,
                        scale,
                        scale,
                    ),
                    color,
                );
            }
        }
    }
}

/// The pixel width of `s` rendered at `scale` (font-pixels per cell-pixel):
/// with a face loaded, the width of `s` **shaped** (`shape`), which is
/// what [`text`] draws; with the bitmap, its cells.
pub fn width(s: &str, scale: f32) -> f32 {
    width_in(Family::Ui, s, scale)
}

/// **The faces a text is drawn with**: the interface's, code's, whose face
/// is monospaced, or the documentation's in its weights. Every measurement
/// and drawing below has a form that takes one (`_in`); the bare form is the
/// interface's. With no face loaded every one is the bitmap, which is
/// fixed-pitch already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    /// The interface's text, in its regular weight.
    #[default]
    Ui,
    /// **The interface's text in tabular figures**: its regular weight with
    /// each digit centered in a cell of the widest one's, everything else at
    /// its own advance -- what a face's `tnum` feature gives. It is what a
    /// number that changes in place is set in (a clock, a meter's reading, a
    /// ruler's labels), so a digit that changes moves nothing beside it and
    /// a reading's width grows only with the count of its figures. A
    /// number's sign and the space that pads one ([`padded`]) take a digit's
    /// cell too.
    Figures,
    /// The interface's medium weight: a menu bar's titles, a label over
    /// its field, a button's text.
    UiMedium,
    /// Code.
    Mono,
    /// Code in its bold weight: the parameter a call's help marks.
    MonoBold,
    /// The documentation's text.
    Prose,
    /// Its strong words, small headings and table heads.
    ProseStrong,
    /// Its large headings.
    ProseBold,
    /// Its emphasis.
    ProseItalic,
}

/// [`width`] in `family`.
pub fn width_in(family: Family, s: &str, scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return shape::shape_in(family, s, scale).width;
    }
    let _ = family;
    s.chars().map(|c| advance_of(c, scale)).sum()
}

/// **The space a number is padded with** ([`padded`]): as wide as a digit in
/// [`Family::Figures`].
pub const FIGURE_SPACE: char = '\u{2007}';

/// Whether the character at byte `at` of `s` is **a number's sign**: a `-` or
/// a `+` with no text joined to it on its left and some on its right, and not
/// a hyphen between two words or two numbers.
pub fn is_sign(s: &str, at: usize) -> bool {
    let after = |c: char| c.is_ascii_alphanumeric() || c == '.';
    matches!(s.as_bytes().get(at), Some(b'-' | b'+'))
        && s[at + 1..].starts_with(after)
        && !s[..at].ends_with(|c: char| c.is_alphanumeric() || c == '.')
}

/// **`s` written in `places` characters**, padded on its left with
/// [`FIGURE_SPACE`]s, so a reading composed of several numbers keeps each
/// where it was while they change. A longer one is written whole.
pub fn padded(s: &str, places: usize) -> String {
    let short = places.saturating_sub(s.chars().count());
    std::iter::repeat_n(FIGURE_SPACE, short)
        .chain(s.chars())
        .collect()
}

/// **How wide the sign `s` starts with is**, in [`Family::Figures`]; zero for
/// a number with none.
pub fn sign_w(s: &str, scale: f32) -> f32 {
    if is_sign(s, 0) {
        // a digit's cell, measured beside one: a sign alone is a hyphen
        width_in(Family::Figures, "-0", scale) - width_in(Family::Figures, "0", scale)
    } else {
        0.0
    }
}

/// **Where a number alone in the middle of `[x, x + w]` starts**: its digits
/// are centered and its sign stands outside them, so a value that crosses
/// zero gains a sign and moves nothing. It is kept inside the room, whose
/// middle the whole of it takes where the sign would leave it.
pub fn centered(s: &str, x: f32, w: f32, scale: f32) -> f32 {
    let wide = width_in(Family::Figures, s, scale).min(w);
    let sign = sign_w(s, scale);
    let hung = (w - wide - sign) * 0.5;
    x + hung.max(0.0)
}

/// **The cell of `family` at `scale`**: the monospaced face's advance, or
/// the interface's nominal one ([`advance`]).
pub fn cell_in(family: Family, scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if family == Family::Mono
        && let Some(w) = atlas::with(|a| a.mono_advance(scale))
    {
        return w;
    }
    let _ = family;
    advance(scale)
}

/// **The scale at which `family` draws `px` pixels to the em**: a size of
/// the type scale (the `type_` roles), given as a browser gives one, in the
/// scale every drawing here takes. Without a face, the bitmap's, whose
/// capital is three quarters of its em ([`DEFAULT_SIZE`]).
pub fn em_scale(family: Family, px: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return atlas::with(|a| {
            a.ensure(family);
            a.scale_for_em(family, px)
        });
    }
    let _ = family;
    px * 0.75 / GLYPH_H as f32
}

/// The width of the first `cols` characters of `s` -- where a caret sits, and
/// where a selection band starts and ends.
pub fn prefix_width(s: &str, cols: usize, scale: f32) -> f32 {
    let end = s.char_indices().nth(cols).map_or(s.len(), |(at, _)| at);
    width(&s[..end], scale)
}

/// The inverse: the character boundary of `s` nearest `dx` pixels from its
/// start -- where a click lands. Past the end of `s` it keeps counting in
/// nominal cells, so a click in the empty space right of a line still answers
/// a column (which the caller clamps to the line). Measured as [`width`]
/// measures, so a click and a caret agree.
pub fn column_at(s: &str, dx: f32, scale: f32) -> usize {
    let mut x = 0.0;
    let mut at = 0usize;
    for (i, (byte, c)) in s.char_indices().enumerate() {
        let next = width(&s[..byte + c.len_utf8()], scale);
        if dx < x + (next - x) * 0.5 {
            return i;
        }
        x = next;
        at = i + 1;
    }
    let cell = advance(scale).max(1.0);
    at + ((dx - x) / cell).round().max(0.0) as usize
}

/// **Where a caret at byte `at` of `s` is drawn**, in pixels from the left
/// of `s` drawn at `scale`: the logical position at its visual place, which
/// in a line that mixes directions is not the width of what comes before it
/// (`shape::Shaped::caret_x`). With the bitmap it is that width.
pub fn caret_x(s: &str, at: usize, scale: f32) -> f32 {
    caret_x_in(Family::Ui, s, at, scale)
}

/// [`caret_x`] in `family`.
pub fn caret_x_in(family: Family, s: &str, at: usize, scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return shape::shape_in(family, s, scale).caret_x(s, at);
    }
    width_in(family, &s[..at.min(s.len())], scale)
}

/// **The caret position a click `dx` pixels from the left of `s` lands on**:
/// the grapheme boundary of `s` whose [`caret_x`] is nearest, as a byte.
pub fn byte_at(s: &str, dx: f32, scale: f32) -> usize {
    byte_at_in(Family::Ui, s, dx, scale)
}

/// [`byte_at`] in `family`.
pub fn byte_at_in(family: Family, s: &str, dx: f32, scale: f32) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    s.grapheme_indices(true)
        .map(|(at, _)| at)
        .chain(std::iter::once(s.len()))
        .map(|at| (at, (caret_x_in(family, s, at, scale) - dx).abs()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(at, _)| at)
}

/// **What the bytes `[from, to)` of `s` cover where `s` is drawn**: the
/// spans a selection paints, `(left, right)` in pixels from its left --
/// several where it crosses a change of direction.
pub fn spans(s: &str, from: usize, to: usize, scale: f32) -> Vec<(f32, f32)> {
    spans_in(Family::Ui, s, from, to, scale)
}

/// [`spans`] in `family`.
pub fn spans_in(family: Family, s: &str, from: usize, to: usize, scale: f32) -> Vec<(f32, f32)> {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return shape::shape_in(family, s, scale).spans(from, to);
    }
    let (from, to) = (from.min(s.len()), to.min(s.len()));
    if to <= from {
        return Vec::new();
    }
    vec![(
        width_in(family, &s[..from], scale),
        width_in(family, &s[..to], scale),
    )]
}

/// The size a script's `text_size` actually draws at -- **the one place two
/// builds of this host legitimately differ**.
///
/// A bitmap glyph is scaled by repeating its own pixels, so a scale that does
/// not divide the cell evenly makes those pixels unequal: ragged rather than
/// soft. Half-steps are the rung the metrics table already quantizes its text
/// roles to, and this puts the prop on the same one. An outline face has no
/// such constraint -- it is rasterized at whatever pixel size is asked for -- so
/// with a face loaded the prop is the number the script sent.
pub fn quantize_size(scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return scale;
    }
    (scale * 2.0).round().max(2.0) / 2.0
}

/// The pixel height of one line at `scale` -- the **body box**, which is what a
/// layout reserves. A diacritic or a descender may draw outside it.
pub fn height(scale: f32) -> f32 {
    GLYPH_H as f32 * scale
}

/// How far a glyph's ink may hang **below** the body box at `scale` -- a
/// descender's tail, a cedilla ([`DESCENT`]).
///
/// [`height`] deliberately does not include it: the body box is the line, and
/// overshoot is overshoot, which is what keeps two lines of text on the same
/// rhythm whatever letters they happen to contain. But a caption that has to
/// **clear something under it** -- a picture, a field, a control's body -- is
/// measuring against ink and not against a line, so it adds this. Without it a
/// gap looks right over `Time` and wrong over `tap`, which is a gap that
/// depends on the text and therefore is not a gap.
///
/// It stays the **bitmap's** constant with a face loaded, like everything else
/// a layout reserves: the sizing table never follows the typeface, so the same
/// document lays out identically in either build.
pub fn descent(scale: f32) -> f32 {
    DESCENT as f32 * scale
}

/// How far a glyph's ink may reach **above** the body box at `scale` -- an
/// accent over a capital ([`ASCENT`]): the other half of [`descent`], for a
/// caption hung from an edge above it rather than sat on one below.
pub fn ascent(scale: f32) -> f32 {
    ASCENT as f32 * scale
}

/// **The band a line of text covers**, its top and its height, the line
/// drawn with the top of its body box at `y`: from the face's ascender line
/// to its descender line, so what marks a stretch of text (a selection, a
/// match, a caret) holds its accents and its tails and never the capitals
/// alone. It is a drawing distance, as [`line_advance`] is, and so the
/// loaded face's.
pub fn line_band(y: f32, scale: f32) -> (f32, f32) {
    let (up, down) = (ascent(scale), descent(scale));
    #[cfg(feature = "font-atlas")]
    let (up, down) = atlas::with(|a| a.overshoot(scale)).unwrap_or((up, down));
    (y - up, up + height(scale) + down)
}

/// Appends `s` to `mesh` with the **top of its body box** at `(x, y)`, each
/// font-pixel a `scale` x `scale` rectangle of `color`.
///
/// The origin is the body box, not the bitmap: a glyph's ascent rows are drawn
/// *above* `y`. That is what makes an accented label sit on the same baseline
/// as an unaccented one, and what kept this whole family of glyphs from moving
/// any text that was already on screen.
pub fn text(mesh: &mut Mesh, s: &str, x: f32, y: f32, scale: f32, color: Color) {
    text_in(mesh, Family::Ui, s, x, y, scale, color);
}

/// [`text`] in `family`.
pub fn text_in(mesh: &mut Mesh, family: Family, s: &str, x: f32, y: f32, scale: f32, color: Color) {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        // **Shaped first** ([`shape`]): the glyphs that draw `s` and where
        // each stands, in the order they stand on the line.
        let run = shape::shape_in(family, s, scale);
        atlas::with(|a| {
            // The baseline is the body box's bottom, which is where the face's
            // cap height was fitted: an accented capital overshoots above `y`
            // and a tail hangs below the box, exactly as the bitmap's do.
            let baseline = y + a.baseline(scale);
            for item in &run.items {
                let pen = x + item.pen;
                match item.kind {
                    // A symbol is a shape in the bitmap's cell, whatever the
                    // face, and a character a window brought the outline of
                    // is its own.
                    shape::Kind::Char(ch) => {
                        if !symbol_shape(mesh, ch, pen.round(), y, scale, color) {
                            outline::draw(mesh, ch, pen, y, scale, color);
                        }
                    }
                    shape::Kind::Glyph { face, id } => {
                        // **The pen to a quarter of a pixel**: the glyph is
                        // rasterized for the quarter it stands at, and its
                        // quad goes on the whole pixel left of it, so the
                        // texels are still sampled one to one.
                        let quarters = ((pen + item.offset[0]) * atlas::SUBPIXEL).round();
                        let whole = (quarters / atlas::SUBPIXEL).floor();
                        let quarter = (quarters - whole * atlas::SUBPIXEL) as u8;
                        let Some(g) = a.glyph_id(face as usize, id, scale, quarter) else {
                            continue;
                        };
                        if g.w > 0.0 {
                            // The shaper's offset is up.
                            let quad = Rect::new(
                                whole + g.dx,
                                (baseline - item.offset[1]).round() + g.dy,
                                g.w,
                                g.h,
                            );
                            mesh.glyph(quad, g.uv, color);
                        }
                    }
                }
            }
        });
        return;
    }
    // **The bitmap is drawn on the pixel grid, whatever size was asked.** A
    // widget's text is its `text_size` times the display's factor, and at a
    // factor of 1.25 that is 1.875 screen pixels to the font pixel: drawn so,
    // a glyph's own pixels come out one and two wide by turns. So the glyph
    // is drawn at the whole step nearest the size ([`bitmap_pixel`]), centred
    // in the cell the size asked for -- which every measurement still is, so
    // nothing a layout computed moves.
    let _ = family;
    let px = bitmap_pixel(scale);
    let inset = (GLYPH_W as f32 * (scale - px) * 0.5).floor().max(0.0);
    let top = (y + GLYPH_H as f32 * (scale - px) * 0.5).round();
    let mut pen_x = x;
    for ch in s.chars() {
        if let Some(step) = outline::draw(mesh, ch, pen_x, y, scale, color) {
            pen_x += step;
            continue;
        }
        if !symbol_shape(mesh, ch, pen_x, y, scale, color) {
            bitmap_glyph(mesh, ch, pen_x.round() + inset, top, px, color);
        }
        pen_x += advance(scale);
    }
}

/// **The size one font pixel of the bitmap face is drawn at** when text is
/// asked for at `scale`: whole screen pixels, so a glyph's own pixels are
/// equal -- the step nearest the size that still leaves the glyph inside its
/// cell, a half pixel clear of the next. Under two the rungs are 1 and 1.5:
/// the half step is the one concession, since nothing else lies between a
/// size too small to read and one a line cannot hold.
pub fn bitmap_pixel(scale: f32) -> f32 {
    if scale < 1.25 {
        return 1.0;
    }
    if scale < 1.75 {
        return 1.5;
    }
    let near = scale.round();
    let fits = GLYPH_W as f32 * near <= ADVANCE as f32 * scale - 0.5;
    if fits { near } else { scale.floor().max(1.0) }
}

/// The number of glyph cells that fit in `max_w` pixels at `scale`.
pub fn fit_chars(max_w: f32, scale: f32) -> usize {
    if scale <= 0.0 || max_w <= 0.0 {
        return 0;
    }
    (max_w / advance(scale)) as usize
}

/// **How far past its room a text may measure and still fit**, in pixels:
/// far below what a pixel shows, far above what float arithmetic loses. A
/// room is a width taken back apart from a sum (a tab measured as its name
/// plus its ends, then drawn in its width minus them), and the two meet only
/// up to rounding: compared exactly, a name measured to fit was cut by a
/// millionth of a pixel.
pub const FIT_SLACK: f32 = 1.0 / 64.0;

/// **Whether `s` fits `max_w`** at `scale`, as every cut and wrap here
/// decides it: measured as drawn, within [`FIT_SLACK`].
pub fn fits(s: &str, max_w: f32, scale: f32) -> bool {
    fits_in(Family::Ui, s, max_w, scale)
}

/// **The scale at which every one of `texts` fits `max_w`**: `scale` where
/// they already do, and smaller in proportion where the widest does not.
///
/// It is the rule for **text in a box of a fixed size** -- a ruler's strip, a
/// clip lamp: the box never grows with what it says, since a box that grows
/// with its digits moves whatever stands beside it, so the text shrinks to
/// say it. One scale for the whole set, so a column of labels stays one size
/// rather than each number its own. `0` where nothing has room.
/// The texts are figures ([`Family::Figures`]), and so is what is drawn at it.
pub fn fit_scale<'a>(texts: impl IntoIterator<Item = &'a str>, max_w: f32, scale: f32) -> f32 {
    if max_w <= 0.0 || scale <= 0.0 {
        return 0.0;
    }
    let widest = texts
        .into_iter()
        .map(|t| width_in(Family::Figures, t, scale))
        .fold(0.0f32, f32::max);
    if widest <= max_w + FIT_SLACK {
        scale
    } else {
        scale * max_w / widest
    }
}

/// [`fits`] in `family`.
pub fn fits_in(family: Family, s: &str, max_w: f32, scale: f32) -> bool {
    width_in(family, s, scale) <= max_w + FIT_SLACK
}

/// Appends `s` clipped to `max_w`: text that fits draws whole; longer text is
/// cut where the ellipsis still fits and ends in one, instead of bleeding past
/// the edge into a neighbor.
///
/// The cut is **measured**, not counted, so it holds for a proportional face
/// too: characters are taken while the prefix plus the ellipsis fits. With the
/// fixed-pitch bitmap that is the same cut as counting cells.
pub fn text_ellipsis(
    mesh: &mut Mesh,
    s: &str,
    x: f32,
    y: f32,
    max_w: f32,
    scale: f32,
    color: Color,
) {
    text_ellipsis_in(mesh, Family::Ui, s, x, y, max_w, scale, color);
}

/// [`text_ellipsis`] in `family`.
#[allow(clippy::too_many_arguments)] // text_ellipsis's, and the face
pub fn text_ellipsis_in(
    mesh: &mut Mesh,
    family: Family,
    s: &str,
    x: f32,
    y: f32,
    max_w: f32,
    scale: f32,
    color: Color,
) {
    if fits_in(family, s, max_w, scale) {
        text_in(mesh, family, s, x, y, scale, color);
        return;
    }
    if let Some(cut) = ellipsized_in(family, s, max_w, scale) {
        text_in(mesh, family, &cut, x, y, scale, color);
    }
}

/// **`s` cut to fit `max_w` and ending in an ellipsis**, or `None` where not
/// even the ellipsis fits. Cut at a grapheme cluster -- a mark is never left
/// without its base -- and measured as drawn: the longest start of `s` that,
/// with the ellipsis after it, is no wider than `max_w`.
pub fn ellipsized(s: &str, max_w: f32, scale: f32) -> Option<String> {
    ellipsized_in(Family::Ui, s, max_w, scale)
}

/// [`ellipsized`] in `family`.
pub fn ellipsized_in(family: Family, s: &str, max_w: f32, scale: f32) -> Option<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let ellipsis = '\u{2026}';
    if !fits_in(family, &ellipsis.to_string(), max_w, scale) {
        return None;
    }
    let ends: Vec<usize> = s
        .grapheme_indices(true)
        .map(|(at, g)| at + g.len())
        .collect();
    let fits = |end: usize| {
        let mut cut = s[..end].to_string();
        cut.push(ellipsis);
        fits_in(family, &cut, max_w, scale)
    };
    // the widths of the starts grow with them, so the longest that fits is
    // found by halving
    let (mut lo, mut hi) = (0usize, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(ends[mid - 1]) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut cut = s[..if lo == 0 { 0 } else { ends[lo - 1] }].to_string();
    cut.push(ellipsis);
    Some(cut)
}

/// Greedy word wrap: `s` split into lines no wider than `max_w` pixels at
/// `scale`, breaking at whitespace (a single word too long for a line
/// hard-breaks mid-word, at a grapheme cluster). Each line is measured as it
/// is drawn ([`width`]), so a wrap and the drawing cannot disagree.
pub fn wrap(s: &str, max_w: f32, scale: f32) -> Vec<String> {
    wrap_in(Family::Ui, s, max_w, scale)
}

/// [`wrap`] in `family`: a signature in the code's face, wrapped in a hover
/// card.
pub fn wrap_in(family: Family, s: &str, max_w: f32, scale: f32) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let max_w = max_w.max(advance(scale));
    let fits = |s: &str| fits_in(family, s, max_w, scale);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let mut rest = word;
        while !rest.is_empty() {
            let joined = if line.is_empty() {
                rest.to_string()
            } else {
                format!("{line} {rest}")
            };
            if fits(&joined) {
                line = joined;
                rest = "";
            } else if line.is_empty() {
                // A word wider than a whole line: hard-break it at the last
                // grapheme that still fits (at least one, or nothing ends).
                let mut end = 0;
                for (at, g) in rest.grapheme_indices(true) {
                    if end > 0 && !fits(&rest[..at + g.len()]) {
                        break;
                    }
                    end = at + g.len();
                }
                lines.push(rest[..end].to_string());
                rest = &rest[end..];
            } else {
                lines.push(std::mem::take(&mut line));
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// **The pitch of a line of code** at `scale`: one and a half of the
/// monospaced face's em, the line height an editor sets code at (and a
/// page's text, whose `line-height` is 1.5). Without a face, the bitmap's
/// line ([`line_advance`]).
pub fn code_line(scale: f32) -> f32 {
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return atlas::with(|a| 1.5 * a.px_of(a.mono().unwrap_or(0), scale));
    }
    line_advance(scale)
}

/// The vertical advance from one wrapped line's top to the next: the whole
/// glyph -- the body box plus the room a diacritic and a descender may take --
/// so a line with tails never touches the accents of the line under it.
pub fn line_advance(scale: f32) -> f32 {
    let bitmap = ROWS as f32 * scale;
    #[cfg(feature = "font-atlas")]
    if atlas::has_face() {
        return atlas::with(|a| a.line_advance(scale)).max(bitmap);
    }
    bitmap
}

/// Appends `s` centered horizontally in `area` and vertically, clipped to it
/// (overflow ends in an ellipsis).
pub fn text_centered(mesh: &mut Mesh, s: &str, area: Rect, scale: f32, color: Color) {
    let full = width(s, scale);
    let th = height(scale);
    // **One character has no shorter form.** A symbol wider than its box is
    // drawn across it, centred, rather than cut to an ellipsis that says less
    // than the symbol did -- which is what a wide dynamic in a narrow cell
    // came to.
    if full > area.w && s.chars().nth(1).is_none() {
        let x = area.x + (area.w - full) * 0.5;
        text(mesh, s, x, area.y + (area.h - th) * 0.5, scale, color);
        return;
    }
    let tw = full.min(area.w);
    let x = area.x + (area.w - tw) * 0.5;
    let y = area.y + (area.h - th) * 0.5;
    text_ellipsis(mesh, s, x.max(area.x), y.max(area.y), area.w, scale, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A kept advance is answered until the outlines change.** A
    /// character a window gives a shape steps by its shape, from the
    /// moment the shape arrives -- not by what was kept of it before.
    #[cfg(feature = "path")]
    #[test]
    fn an_advance_kept_follows_the_outlines() {
        let c = '\u{F4B0}';
        let before = advance_of(c, 2.0);
        let wide: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r#"{"F4B0":"M0 0h3000v300h-3000z"}"#).unwrap();
        outline::set(&wide);
        let after = advance_of(c, 2.0);
        assert!(after > 2.0 * before, "{before} -> {after}");
        assert_eq!(advance_of(c, 2.0), after, "and kept");
    }

    /// Every symbol of the set is drawn as a shape -- none falls through to the
    /// box an unknown character draws -- inside its own cell.
    #[test]
    fn every_symbol_is_a_shape_inside_its_cell() {
        for c in symbol::ALL {
            let mut m = Mesh::new();
            assert!(
                symbol_shape(&mut m, c, 10.0, 20.0, 2.0, [1.0; 4]),
                "U+{:04X}",
                c as u32
            );
            assert!(m.vertex_count() > 0, "U+{:04X} draws something", c as u32);
        }
        let mut m = Mesh::new();
        assert!(!symbol_shape(&mut m, 'a', 0.0, 0.0, 2.0, [1.0; 4]));
        assert_eq!(advance_of(symbol::PLAY, 2.0), (ADVANCE * 2) as f32);
    }

    /// The body rows of `c`, as they were written before the glyph grew an
    /// ascent and a descent around them.
    fn body_of(c: char) -> Vec<u8> {
        glyph(c)[ASCENT..ASCENT + GLYPH_H].to_vec()
    }

    /// **One character has no shorter form**: a symbol wider than its box is
    /// drawn across it, centred, where a longer string is cut to an ellipsis.
    #[test]
    fn a_single_character_too_wide_for_its_box_is_drawn_across_it() {
        let narrow = Rect::new(100.0, 0.0, 8.0, 40.0);
        let mut one = Mesh::new();
        text_centered(&mut one, "W", narrow, 4.0, [1.0; 4]);
        assert!(one.vertex_count() > 0, "the letter is there");
        let (left, right) = one
            .positions()
            .fold((f32::MAX, f32::MIN), |(l, r), (x, _)| (l.min(x), r.max(x)));
        assert!(
            left < narrow.x && right > narrow.x + narrow.w,
            "across the box"
        );
        assert!(
            ((left + right) * 0.5 - 104.0).abs() < 4.0,
            "and centred on it"
        );
        // two characters in the same box are cut, and nothing of them fits
        let mut two = Mesh::new();
        text_centered(&mut two, "WW", narrow, 4.0, [1.0; 4]);
        assert_eq!(two.vertex_count(), 0);
    }

    /// **At a fractional size the bitmap's pixels stay whole and equal.** A
    /// default text on a display scaled by a quarter is asked for at 1.875;
    /// its glyphs are drawn at 2, every font pixel a 2 by 2 square on the
    /// grid, inside the cell 1.875 measures -- and at a size that is already
    /// a step, exactly as it always was.
    #[test]
    fn the_bitmap_is_drawn_on_whole_pixels_at_a_fractional_size() {
        assert_eq!(bitmap_pixel(1.875), 2.0);
        assert_eq!(bitmap_pixel(2.25), 2.0);
        assert_eq!(bitmap_pixel(2.5), 2.0, "three would touch the next glyph");
        assert_eq!(bitmap_pixel(2.667), 3.0);
        assert_eq!((bitmap_pixel(1.0), bitmap_pixel(1.5)), (1.0, 1.5));
        assert_eq!((bitmap_pixel(2.0), bitmap_pixel(3.0)), (2.0, 3.0));

        let mut mesh = Mesh::new();
        text(&mut mesh, "Hi", 10.3, 20.4, 1.875, [1.0; 4]);
        assert!(mesh.vertex_count() > 0);
        assert!(
            mesh.positions()
                .all(|(x, y)| x.fract() == 0.0 && y.fract() == 0.0),
            "every corner is on the pixel grid"
        );
        // inside the two cells the size asked for
        let right = mesh.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        assert!(right <= 10.3 + width("Hi", 1.875));
        // a whole step is drawn as it always was
        let (mut whole, mut plain) = (Mesh::new(), Mesh::new());
        text(&mut whole, "Hi", 10.0, 20.0, 2.0, [1.0; 4]);
        for (i, ch) in "Hi".chars().enumerate() {
            bitmap_glyph(
                &mut plain,
                ch,
                10.0 + i as f32 * advance(2.0),
                20.0,
                2.0,
                [1.0; 4],
            );
        }
        assert_eq!(
            whole.positions().collect::<Vec<_>>(),
            plain.positions().collect::<Vec<_>>()
        );
    }

    #[test]
    fn width_scales_with_length_and_scale() {
        assert_eq!(width("AB", 2.0), (2 * ADVANCE) as f32 * 2.0);
        assert_eq!(width("", 2.0), 0.0);
        assert_eq!(width("A", 2.0), advance(2.0));
    }

    #[test]
    fn space_emits_no_pixels_but_advances() {
        let mut m = Mesh::new();
        text(&mut m, " ", 0.0, 0.0, 2.0, [1.0; 4]);
        assert!(m.is_empty(), "space has no lit pixels");
    }

    #[test]
    fn lit_pixels_render_as_quads() {
        // text() emits exactly one quad (6 vertices) per lit font-pixel.
        let mut m = Mesh::new();
        text(&mut m, "I", 0.0, 0.0, 1.0, [1.0; 4]);
        let lit: u32 = glyph('I').iter().map(|b| b.count_ones()).sum();
        assert!(lit > 0);
        assert_eq!(m.vertex_count(), 6 * lit);
    }

    /// **The whole point of the box/overshoot split**: a capital's ink lands
    /// exactly where it landed before the font grew, so no shipped GuiDef moved
    /// a pixel. `text` draws the *body box* top at `y`.
    #[test]
    fn a_capital_still_draws_at_the_origin_it_always_did() {
        let mut m = Mesh::new();
        text(&mut m, "A", 0.0, 0.0, 1.0, [1.0; 4]);
        let top = m.positions().map(|(_, y)| y).fold(f32::MAX, f32::min);
        let bottom = m.positions().map(|(_, y)| y).fold(f32::MIN, f32::max);
        assert_eq!(top, 0.0, "the body box starts at the origin");
        assert_eq!(bottom, GLYPH_H as f32, "and ends where it always did");
        assert_eq!(
            height(1.0),
            GLYPH_H as f32,
            "which is what a layout reserves"
        );
    }

    /// Lowercase is a real lowercase now, and the letters that need a tail have
    /// one -- below the box, which is what the descent rows are for.
    #[test]
    fn lowercase_is_its_own_shape_with_real_descenders() {
        assert_ne!(glyph('a'), glyph('A'), "no longer folded to uppercase");
        for c in ['g', 'j', 'p', 'q', 'y'] {
            assert_ne!(glyph(c)[ROWS - 1], 0, "{c} hangs a tail");
        }
        for c in ['a', 'e', 'o', 'n', 'x'] {
            assert_eq!(glyph(c)[ROWS - 1], 0, "{c} does not");
            // ...and an x-height letter leaves the box's top two rows free,
            // which is where its accent will go.
            assert_eq!(&glyph(c)[..ASCENT + 2], &[0; ASCENT + 2]);
        }
    }

    /// A Latin-1 letter is its base plus a mark, so "canción" writes.
    #[test]
    fn latin1_composes_a_base_with_a_mark() {
        // The base's own ink is untouched; the mark is what was added.
        assert_eq!(body_of('ó')[2..], body_of('o')[2..]);
        assert_ne!(glyph('ó'), glyph('o'));
        assert_ne!(glyph('ó'), glyph('ò'), "acute and grave differ");
        assert_ne!(glyph('ñ'), glyph('n'));
        // A lowercase mark sits over the x-height, **inside** the body box --
        // nothing overshoots, so an accented label needs no extra room.
        assert_eq!(&glyph('ó')[..ASCENT], &[0; ASCENT]);
        assert_eq!(&glyph('ñ')[..ASCENT], &[0; ASCENT]);
        // A capital has no room inside, so its mark lifts into the ascent.
        assert_ne!(glyph('Ñ')[ASCENT - 1], 0);
        // The dotless base: an accent replaces the dot rather than stacking.
        assert_eq!(body_of('í')[2..], body_of('i')[2..]);
        assert_ne!(glyph('í')[ASCENT + 1], glyph('i')[ASCENT + 1]);
        // Below and through, the two marks that are not over the letter.
        assert_ne!(glyph('ç')[ROWS - 1], 0, "the cedilla hangs under c");
        assert_ne!(glyph('ø'), glyph('o'), "the slash crosses o");
    }

    /// Every printable Latin-1 character draws something of its own rather than
    /// the fallback box -- the instrument that catches a gap in the table.
    #[test]
    fn every_latin1_letter_has_a_glyph() {
        let fallback = base('\u{fffd}');
        for c in ('\u{a1}'..='\u{ff}').filter(|c| c.is_alphabetic()) {
            assert_ne!(glyph(c), fallback, "{c} falls back to the box");
        }
    }

    /// The accents a dead key leaves standing on their own. A keyboard makes
    /// them with two presses, so the box they used to draw was reachable by
    /// anyone typing an accent the following letter could not take.
    #[test]
    fn a_standalone_accent_has_a_glyph() {
        let fallback = base('\u{fffd}');
        for c in ['`', '\u{b4}', '\u{a8}', '\u{af}', '\u{b8}'] {
            assert_ne!(glyph(c), fallback, "{c:?} falls back to the box");
        }
        assert_ne!(glyph('`'), glyph('\u{b4}'), "grave and acute lean apart");
    }

    /// **The subscript digits** draw their own small figures, ten of them
    /// apart, with their foot below the line.
    #[test]
    fn a_subscript_digit_has_a_glyph_below_the_line() {
        let fallback = base('\u{fffd}');
        let digits: Vec<Bitmap> = ('\u{2080}'..='\u{2089}').map(glyph).collect();
        for (i, g) in digits.iter().enumerate() {
            assert_ne!(*g, fallback, "subscript {i} falls back to the box");
            assert_ne!(g[ROWS - 1], 0, "subscript {i} hangs below the line");
            assert!(g[..ASCENT + 3].iter().all(|r| *r == 0), "and starts low");
        }
        for (i, a) in digits.iter().enumerate() {
            assert!(
                digits[i + 1..].iter().all(|b| b != a),
                "subscript {i} is its own"
            );
        }
    }

    #[test]
    fn fit_chars_counts_whole_cells() {
        // One cell is ADVANCE * scale pixels wide.
        assert_eq!(fit_chars((3 * ADVANCE) as f32 * 2.0, 2.0), 3);
        assert_eq!(fit_chars((3 * ADVANCE) as f32 * 2.0 - 1.0, 2.0), 2);
        assert_eq!(fit_chars(0.0, 2.0), 0);
        assert_eq!(fit_chars(100.0, 0.0), 0);
    }

    #[test]
    fn text_ellipsis_clips_to_its_width() {
        // Text that fits draws whole; text that overflows never emits a pixel
        // past `x + max_w`, and ends in the ellipsis cell.
        let max_w = (4 * ADVANCE) as f32 * 2.0;
        let mut m = Mesh::new();
        text_ellipsis(&mut m, "ABCDEFGH", 0.0, 0.0, max_w, 2.0, [1.0; 4]);
        let max_x = m.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        assert!(max_x <= max_w, "clipped text bleeds past its width");
        // A fitting string is untouched: same mesh as a plain text() call.
        let mut clipped = Mesh::new();
        text_ellipsis(&mut clipped, "ABC", 0.0, 0.0, max_w, 2.0, [1.0; 4]);
        let mut plain = Mesh::new();
        text(&mut plain, "ABC", 0.0, 0.0, 2.0, [1.0; 4]);
        assert_eq!(clipped.vertex_count(), plain.vertex_count());
    }

    /// Wrapped lines clear each other: the leading is the whole glyph, so a
    /// tail on one line cannot touch an accent on the next.
    #[test]
    fn wrapped_lines_leave_room_for_tails_and_marks() {
        assert!(line_advance(2.0) >= (height(2.0) + (ASCENT + DESCENT) as f32 * 2.0));
    }

    /// The wrap's width is measured, so a column count is one multiplication
    /// away under the fixed-pitch face -- which is how these cases read.
    fn cols(n: usize) -> f32 {
        (n * ADVANCE) as f32
    }

    #[test]
    fn wrap_breaks_at_spaces() {
        assert_eq!(wrap("one two three", cols(7), 1.0), ["one two", "three"]);
        assert_eq!(wrap("one two three", cols(13), 1.0), ["one two three"]);
        assert_eq!(wrap("a b", cols(1), 1.0), ["a", "b"]);
    }

    #[test]
    fn wrap_hard_breaks_a_long_word() {
        assert_eq!(wrap("abcdefgh", cols(3), 1.0), ["abc", "def", "gh"]);
        // A long word after a short one starts on its own line.
        assert_eq!(wrap("hi abcdef", cols(5), 1.0), ["hi", "abcde", "f"]);
    }

    #[test]
    fn wrap_collapses_whitespace_and_empty() {
        assert_eq!(wrap("  a   b  ", cols(10), 1.0), ["a b"]);
        assert!(wrap("", cols(10), 1.0).is_empty());
    }

    /// A width too narrow for even one cell still ends: the line takes one
    /// character rather than looping forever on a word that never fits.
    #[test]
    fn wrap_survives_a_width_narrower_than_a_glyph() {
        assert_eq!(wrap("ab", 0.0, 1.0), ["a", "b"]);
    }

    /// A click lands on the character it points at, and past the end of the
    /// string it keeps counting in cells (which is what a caret needs).
    #[test]
    fn column_at_finds_the_boundary_nearest_the_pixel() {
        let cell = advance(2.0);
        assert_eq!(column_at("abc", 0.0, 2.0), 0);
        assert_eq!(column_at("abc", cell * 0.6, 2.0), 1);
        assert_eq!(column_at("abc", cell * 2.5, 2.0), 3);
        assert_eq!(column_at("abc", cell * 5.0, 2.0), 5);
        assert_eq!(prefix_width("abc", 2, 2.0), 2.0 * cell);
    }

    /// The `font-atlas` build with a face loaded: what changes, and what must
    /// not. Each test runs on its own thread, so the face one loads is never
    /// seen by the bitmap tests above.
    #[cfg(feature = "font-atlas")]
    mod with_a_face {
        use super::*;

        /// Loads the system face into this thread's atlas, or reports that
        /// there is none to load (a machine with no fonts still tests the rest).
        fn face_loaded() -> bool {
            atlas::system_face().is_some_and(|bytes| atlas::set_face(&bytes))
        }

        /// The whole feature in one assertion: text is *quads of a texture*
        /// now, and it is still exactly as tall as the cell the layout
        /// reserved.
        #[test]
        fn text_draws_through_the_atlas_at_the_declared_height() {
            if !face_loaded() {
                return;
            }
            let mut m = Mesh::new();
            text(&mut m, "Hxg", 0.0, 0.0, 2.0, [1.0; 4]);
            assert!(!m.is_empty(), "a loaded face draws something");
            // Six vertices per inked glyph, and not one lit-pixel rectangle.
            assert_eq!(m.glyph_vertices().len() / 8, 18);
            assert_eq!(height(2.0), GLYPH_H as f32 * 2.0, "the cell is declared");
        }

        /// The proportional seam: a string's width is the sum of its own
        /// characters', not a count of cells.
        #[test]
        fn a_string_is_measured_rather_than_counted() {
            if !face_loaded() {
                return;
            }
            assert!(width("iiii", 2.0) < width("MMMM", 2.0));
            assert!(advance_of('i', 2.0) < advance_of('M', 2.0));
            assert!(advance(2.0) > 0.0, "the nominal cell still answers");
        }

        /// And the field's two directions stay inverse of each other, which is
        /// what makes a click land on the letter it points at.
        #[test]
        fn a_measured_column_round_trips() {
            if !face_loaded() {
                return;
            }
            let s = "Wilmington";
            for col in 0..s.chars().count() {
                let x = prefix_width(s, col, 2.0);
                assert_eq!(column_at(s, x, 2.0), col, "column {col} of {s}");
            }
        }

        /// A clipped glyph shows the part of itself that is inside, not a
        /// squeezed whole one: the quad and its texture window are cut
        /// together.
        #[test]
        fn a_clipped_glyph_cuts_its_texture_with_its_quad() {
            if !face_loaded() {
                return;
            }
            let mut whole = Mesh::new();
            text(&mut whole, "M", 0.0, 0.0, 4.0, [1.0; 4]);
            let full = whole.extent().expect("an inked glyph");
            let mut cut = Mesh::new();
            cut.set_clip(Some(Rect::new(0.0, 0.0, full.w * 0.5, full.h)));
            text(&mut cut, "M", 0.0, 0.0, 4.0, [1.0; 4]);
            let half = cut.extent().expect("half a glyph is still ink");
            assert!(half.w < full.w, "the quad was cut");
            let (u_full, u_half) = (uv_span(&whole), uv_span(&cut));
            assert!(u_half < u_full, "and so was the texture window");
        }

        /// The horizontal span of a mesh's texture coordinates.
        fn uv_span(m: &Mesh) -> f32 {
            let us: Vec<f32> = m
                .glyph_vertices()
                .as_chunks::<8>()
                .0
                .iter()
                .map(|v| v[2])
                .collect();
            us.iter().cloned().fold(f32::MIN, f32::max)
                - us.iter().cloned().fold(f32::MAX, f32::min)
        }
    }
}
