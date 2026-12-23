//! **What an engraved element is, said**: the short line a status bar shows
//! for the element under the pointer -- a note's pitch and written value and
//! the measure it starts in, a rest's value, a measure's number, or what
//! kind of mark it is.
//!
//! It is the model's to say, since only the model knows a note's pitch and
//! value: a renderer knows an id and the engraver's class for it
//! ([`crate::DisplayList::kinds`]), and a host that worked a pitch out of a
//! notehead's height would be a second answer to a question the model
//! already answers. So a page carries what each of its ids is
//! ([`crate::Page::said`]), and the host looks the one under the pointer up.

use clausters_core::math::ratio::Ratio;

use crate::model::{Item, Pitch, Sheet};

/// **What the engraved element `element_id` of class `kind` is**, said; or
/// `None` where there is nothing to say of it.
///
/// A note, a chord or a rest written from the model is named from the
/// model; a pitch of a chord drawn under an id of its own (`n7-p2`) is that
/// pitch. A measure (`m3`, `m3s2`) is its number, and its staff where the
/// score has more than one. Anything else is named by its kind.
pub fn said(sheet: &Sheet, element_id: &str, kind: &str) -> Option<String> {
    if let Some(id) = crate::score::item_id(element_id) {
        return item_said(sheet, id, chord_pitch(element_id));
    }
    if let Some((measure, staff)) = crate::score::measure_id(element_id) {
        return Some(match staff.filter(|_| sheet.staves.len() > 1) {
            Some(staff) => format!("measure {measure}, staff {staff}"),
            None => format!("measure {measure}"),
        });
    }
    kind_said(kind).map(str::to_string)
}

/// The pitch of a chord an id names, 0-based: `n7-p2` and `n7-1-p2` are its
/// second.
fn chord_pitch(element_id: &str) -> Option<usize> {
    let (_, p) = element_id.rsplit_once("-p")?;
    p.parse::<usize>().ok()?.checked_sub(1)
}

/// What item `id` is, and where it starts; `pitch` picks one of a chord's.
fn item_said(sheet: &Sheet, id: u64, pitch: Option<usize>) -> Option<String> {
    let (si, vi, ii) = sheet.locate(id)?;
    let item = &sheet.staves[si].voices[vi].items[ii];
    let onset = crate::edit::onset(sheet, id)?;
    // inside a tuplet it is written as another value than the one it lasts
    let value = value_name(item.dur() / crate::tuplet::scale_at(sheet, si, vi, onset));
    let what = match item {
        Item::Note { pitches, .. } => {
            let named: Vec<String> = match pitch.and_then(|p| pitches.get(p)) {
                Some(one) => vec![pitch_name(one)],
                None => pitches.iter().map(pitch_name).collect(),
            };
            format!("{} {value}", named.join(" "))
        }
        Item::Rest { .. } => format!("{value} rest"),
    };
    let (measure, _) = sheet.grid.position(onset);
    Some(if sheet.staves.len() > 1 {
        format!("{what}, measure {}, staff {}", measure + 1, si + 1)
    } else {
        format!("{what}, measure {}", measure + 1)
    })
}

/// **A written pitch, named**: its letter, its accidental and its octave in
/// scientific pitch -- `C4`, `F#3`, `Bb5`, `Cx4`, `Ebb2`.
pub fn pitch_name(pitch: &Pitch) -> String {
    let letter = pitch.step.pname().to_ascii_uppercase();
    let sign = match pitch.alter {
        2 => "x".to_string(),
        a if a > 0 => "#".repeat(a as usize),
        a => "b".repeat(a.unsigned_abs() as usize),
    };
    format!("{letter}{sign}{}", pitch.octave)
}

/// The written values a note is named by, longest first, in whole notes as
/// `1 / denominator`.
const VALUES: &[(i64, &str)] = &[
    (1, "whole"),
    (2, "half"),
    (4, "quarter"),
    (8, "eighth"),
    (16, "16th"),
    (32, "32nd"),
    (64, "64th"),
    (128, "128th"),
];

/// **A written value, named**: `quarter`, `dotted half`, `double-dotted
/// eighth`, a breve; a value no note head and dots write (a tuplet's) is its
/// fraction of a whole note.
pub fn value_name(dur: Ratio) -> String {
    if dur == Ratio::new(2, 1) {
        return "breve".into();
    }
    for &(den, name) in VALUES {
        let base = Ratio::new(1, den);
        // a value with `dots` dots is the base times (2 - 1/2^dots)
        for (dots, word) in [(0, ""), (1, "dotted "), (2, "double-dotted ")] {
            let last = Ratio::new(1, den << dots);
            if dur == base + base - last {
                return format!("{word}{name}");
            }
        }
    }
    format!("{}/{}", dur.numer(), dur.denom())
}

/// The engraver's class for a mark, in a reader's words; `None` for one
/// that names nothing a reader would point at.
fn kind_said(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "slur" => "slur",
        "tie" => "tie",
        "hairpin" => "hairpin",
        "dynam" => "dynamic",
        "clef" => "clef",
        "keySig" => "key signature",
        "meterSig" => "time signature",
        "barLine" => "barline",
        "tempo" => "tempo",
        "dir" => "direction",
        "fermata" => "fermata",
        "artic" => "articulation",
        "pedal" => "pedal",
        "trill" => "trill",
        "beam" => "beam",
        "tuplet" | "tupletBracket" | "tupletNum" => "tuplet",
        "rend" => "text",
        "staff" => "staff",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Step;

    fn pitch(step: Step, alter: i32, octave: i32) -> Pitch {
        Pitch {
            step,
            alter,
            octave,
            forced: false,
        }
    }

    #[test]
    fn a_pitch_is_its_letter_its_sign_and_its_octave() {
        assert_eq!(pitch_name(&pitch(Step::C, 0, 4)), "C4");
        assert_eq!(pitch_name(&pitch(Step::F, 1, 3)), "F#3");
        assert_eq!(pitch_name(&pitch(Step::B, -1, 5)), "Bb5");
        assert_eq!(pitch_name(&pitch(Step::C, 2, 4)), "Cx4");
        assert_eq!(pitch_name(&pitch(Step::E, -2, 2)), "Ebb2");
    }

    #[test]
    fn a_value_is_named_with_its_dots() {
        assert_eq!(value_name(Ratio::new(1, 4)), "quarter");
        assert_eq!(value_name(Ratio::new(3, 4)), "dotted half");
        assert_eq!(value_name(Ratio::new(7, 32)), "double-dotted eighth");
        assert_eq!(value_name(Ratio::new(2, 1)), "breve");
        assert_eq!(value_name(Ratio::new(1, 12)), "1/12", "a tuplet's");
    }

    /// **A note, a chord, one of its pitches and a rest are said from the
    /// model**, with the measure they start in; a measure by its number and
    /// a mark by its kind.
    #[test]
    fn an_element_is_said_from_the_model() {
        use crate::model::{Marks, Staff, Voice};
        let note = |id: u64, pitches: Vec<Pitch>, dur: Ratio| Item::Note {
            id,
            pitches,
            dur,
            tie: false,
            marks: Marks::default(),
        };
        let sheet = Sheet {
            staves: vec![Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: vec![
                        note(1, vec![pitch(Step::C, 0, 4)], Ratio::ONE),
                        note(
                            2,
                            vec![
                                pitch(Step::C, 0, 4),
                                pitch(Step::E, 0, 4),
                                pitch(Step::G, 0, 4),
                            ],
                            Ratio::new(3, 4),
                        ),
                        Item::Rest {
                            id: 3,
                            dur: Ratio::new(1, 4),
                        },
                    ],
                }],
                ..Staff::default()
            }],
            ..Default::default()
        };
        let say = |id: &str, kind: &str| said(&sheet, id, kind);
        assert_eq!(say("n1", "note").as_deref(), Some("C4 whole, measure 1"));
        assert_eq!(
            say("n2", "chord").as_deref(),
            Some("C4 E4 G4 dotted half, measure 2")
        );
        assert_eq!(
            say("n2-p2", "note").as_deref(),
            Some("E4 dotted half, measure 2")
        );
        assert_eq!(
            say("n3", "rest").as_deref(),
            Some("quarter rest, measure 2")
        );
        assert_eq!(say("m4", "measure").as_deref(), Some("measure 4"));
        assert_eq!(say("d1", "dynam").as_deref(), Some("dynamic"));
        assert_eq!(say("n99", "note"), None, "not in the model");
        assert_eq!(say("x", "layer"), None);
    }

    #[test]
    fn a_chord_pitch_is_read_from_its_id() {
        assert_eq!(chord_pitch("n7-p2"), Some(1));
        assert_eq!(chord_pitch("n7-1-p1"), Some(0));
        assert_eq!(chord_pitch("n7"), None);
        assert_eq!(chord_pitch("n7-2"), None);
    }
}
