//! **The marks a note carries**: its articulations, ornaments, breaths and
//! dynamics, each with the symbol it is written with (a SMuFL codepoint),
//! the text it reads as where no outline is held, and what it is in a
//! sentence. The score editor's palettes offer them and a roll draws them,
//! so both read this table and a page and a roll write one symbol.

/// One mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Its name, as a note's marks spell it.
    pub name: &'static str,
    /// What it reads as where the engraver has no symbol for it.
    pub text: &'static str,
    /// The SMuFL codepoint it is drawn with.
    pub code: &'static str,
    /// What it is, in a sentence.
    pub tip: &'static str,
}

/// Every mark, in the order the palettes offer them.
pub const MARKS: &[Mark] = &[
    Mark {
        name: "stacc",
        text: ".",
        code: "E4A2",
        tip: "Staccato: short, detached from the next note",
    },
    Mark {
        name: "stacciss",
        text: "'",
        code: "E4A6",
        tip: "Staccatissimo: as short as it can be played",
    },
    Mark {
        name: "spicc",
        text: "v",
        code: "E4A8",
        tip: "Spiccato: the bow bounced off the string",
    },
    Mark {
        name: "acc",
        text: ">",
        code: "E4A0",
        tip: "Accent: a stronger attack",
    },
    Mark {
        name: "marc",
        text: "^",
        code: "E4AC",
        tip: "Marcato: a heavy, marked attack",
    },
    Mark {
        name: "ten",
        text: "-",
        code: "E4A4",
        tip: "Tenuto: held for its whole value",
    },
    Mark {
        name: "stress",
        text: "/",
        code: "E4B6",
        tip: "Stress: a metrical weight on the note",
    },
    Mark {
        name: "upbow",
        text: "V",
        code: "E612",
        tip: "Up-bow: the stroke that starts at the tip",
    },
    Mark {
        name: "dnbow",
        text: "n",
        code: "E610",
        tip: "Down-bow: the stroke that starts at the frog",
    },
    Mark {
        name: "harm",
        text: "o",
        code: "E614",
        tip: "Harmonic: the string touched, not stopped",
    },
    Mark {
        name: "snap",
        text: "(|)",
        code: "E631",
        tip: "Snap pizzicato: the string let go against the fingerboard",
    },
    Mark {
        name: "open",
        text: "o",
        code: "E5E7",
        tip: "Open: an open string, or an unstopped horn",
    },
    Mark {
        name: "stop",
        text: "+",
        code: "E5E5",
        tip: "Stopped: a hand-stopped horn, or a left-hand pizzicato",
    },
    Mark {
        name: "trill",
        text: "tr",
        code: "E566",
        tip: "Trill: a rapid alternation with the note above",
    },
    Mark {
        name: "mordent",
        text: "m",
        code: "E56C",
        tip: "Mordent: one quick alternation with a neighbour note",
    },
    Mark {
        name: "turn",
        text: "~",
        code: "E567",
        tip: "Turn: the four-note figure around the note",
    },
    Mark {
        name: "fermata",
        text: "U",
        code: "E4C0",
        tip: "Fermata: a hold of no fixed length",
    },
    Mark {
        name: "schleifer",
        text: "schl",
        code: "E587",
        tip: "Schleifer: a slide up to the note from below",
    },
    Mark {
        name: "haydn",
        text: "haydn",
        code: "E56F",
        tip: "Haydn ornament: a turn or a trill, as the period read it",
    },
    Mark {
        name: "breath",
        text: ",",
        code: "E4CE",
        tip: "Breath: the note let go a little early",
    },
    Mark {
        name: "caesura",
        text: "//",
        code: "E4D1",
        tip: "Caesura: a full stop of the line",
    },
    Mark {
        name: "pp",
        text: "pp",
        code: "E52B",
        tip: "Pianissimo: very soft",
    },
    Mark {
        name: "p",
        text: "p",
        code: "E520",
        tip: "Piano: soft",
    },
    Mark {
        name: "mp",
        text: "mp",
        code: "E52C",
        tip: "Mezzo piano: moderately soft",
    },
    Mark {
        name: "mf",
        text: "mf",
        code: "E52D",
        tip: "Mezzo forte: moderately loud",
    },
    Mark {
        name: "f",
        text: "f",
        code: "E522",
        tip: "Forte: loud",
    },
    Mark {
        name: "ff",
        text: "ff",
        code: "E52F",
        tip: "Fortissimo: very loud",
    },
    Mark {
        name: "sf",
        text: "sf",
        code: "E536",
        tip: "Sforzando: a sudden strong accent",
    },
    Mark {
        name: "fp",
        text: "fp",
        code: "E534",
        tip: "Fortepiano: loud, then at once soft",
    },
];

/// **The mark `name`**, if it is one.
#[must_use]
pub fn get(name: &str) -> Option<&'static Mark> {
    MARKS.iter().find(|mark| mark.name == name)
}

/// **The symbol of the mark `name`**: its SMuFL codepoint and the text it
/// reads as where no outline is held.
#[must_use]
pub fn symbol(name: &str) -> Option<(&'static str, &'static str)> {
    get(name).map(|mark| (mark.code, mark.text))
}
