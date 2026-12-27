//! **What a selection is**: the elements a hand picked on the page, read as
//! what each is in the model.
//!
//! A page names every element it draws and a press reports the name, so what
//! a verb acts on is decided here, by **what was picked**, and not by where
//! the pointer was: an item (`n7`), the items of a measure (`m3s1`), a text
//! of the page (`t-title`), or something written beside the notes
//! ([`Attachment`]: a slur, a hairpin, a dynamic, a tempo mark). That is the
//! rule the field's editors share -- everything drawn can be picked, and a
//! verb means what the selection makes it mean:
//!
//! - **Delete takes away what is selected**, whatever it is: the slur and
//!   not its notes, the dynamic and not the note it is under.
//! - **A verb that asks for notes reads the notes the selection is attached
//!   to**: with a dynamic selected, another dynamic replaces it; with a slur
//!   selected, a hairpin is written over the same notes.
//!
//! Everything here is pure, as the verbs are: a sheet and a selection in,
//! operations or a sentence out.

use super::verbs::Action;
use clausters_notation::{Attachment, Item, Marks, Op, Sheet, attachment_id, said};

/// What of the selection is written beside the notes, each once, in the
/// order it was picked. A part of a line in another run of pages, and the
/// sign a pedal is let go with, are the line they belong to.
pub fn attached(selection: &[String]) -> Vec<Attachment> {
    let mut out: Vec<Attachment> = Vec::new();
    for found in selection.iter().filter_map(|id| attachment_id(id)) {
        if !out.contains(&found) {
            out.push(found);
        }
    }
    out
}

/// **The items a verb that asks for notes reads**, where what is selected is
/// attached to them: the item a mark or a sign is written at, the two ends of
/// a line.
pub fn anchors(attached: &[Attachment]) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for found in attached {
        let items = match found {
            Attachment::Spanner { from, to, .. } => vec![*from, *to],
            Attachment::Mark { item, .. } | Attachment::Syllable { item, .. } => vec![*item],
            Attachment::Control { on, .. } => vec![*on],
        };
        for id in items {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// Writes `text` as the syllable of `marks` in `verse`, counted from 1; an
/// empty one takes it away.
pub fn set_syllable(marks: &mut Marks, verse: usize, text: &str) {
    let at = verse.max(1) - 1;
    if marks.lyrics.len() <= at {
        marks.lyrics.resize(at + 1, String::new());
    }
    marks.lyrics[at] = text.trim().to_string();
    while marks.lyrics.last().is_some_and(String::is_empty) {
        marks.lyrics.pop();
    }
}

/// **What typing `text` over an engraved text says**: the verb that writes it
/// and the item it is aimed at, or `None` for a text that is not written by
/// typing over it. A tempo keeps its speed, and a syllable the dash that
/// carries it into the next.
pub fn typed_over(sheet: &Sheet, found: &Attachment, text: &str) -> Option<(u64, Action)> {
    let text = text.trim();
    Some(match found {
        Attachment::Syllable { item, verse } => {
            let was = marks_of(sheet, *item)?.lyrics;
            let was = was.get(verse.checked_sub(1)?).map_or("", String::as_str);
            let goes_on = was.ends_with('-') && !text.is_empty() && !text.ends_with('-');
            let text = format!("{text}{}", if goes_on { "-" } else { "" });
            let verse = *verse;
            (*item, Action::Lyric { verse, text })
        }
        Attachment::Control { kind, on } => {
            let mut written = sheet.controls.iter();
            let was = written.find(|c| c.kind == *kind && c.on == *on)?;
            let (kind, text, bpm) = (kind.clone(), text.to_string(), was.bpm);
            (*on, Action::Control { kind, text, bpm })
        }
        Attachment::Mark { mark, item } if matches!(&**mark, "fingering" | "harmony") => {
            let (mark, value) = (mark.clone(), text.into());
            (*item, Action::Mark { mark, value })
        }
        _ => return None,
    })
}

/// **Taking away what is selected**: the line, the sign, or the one mark of
/// its item -- the item's other marks stay, and so does the item.
pub fn removal(sheet: &Sheet, attached: &[Attachment]) -> Vec<Op> {
    // several marks of one item go in one writing of its marks
    let mut marked: Vec<(u64, Marks)> = Vec::new();
    let mut out: Vec<Op> = Vec::new();
    for found in attached {
        match found {
            Attachment::Spanner { kind, from, to } => out.push(Op::RemoveSpanner {
                kind: kind.clone(),
                from: *from,
                to: *to,
            }),
            Attachment::Control { kind, on } => out.push(Op::RemoveControl {
                kind: kind.clone(),
                on: *on,
            }),
            Attachment::Mark { item, .. } | Attachment::Syllable { item, .. } => {
                let at = match marked.iter().position(|(id, _)| id == item) {
                    Some(at) => at,
                    None => {
                        let Some(marks) = marks_of(sheet, *item) else {
                            continue;
                        };
                        marked.push((*item, marks));
                        marked.len() - 1
                    }
                };
                match found {
                    Attachment::Mark { mark, .. } => clear(&mut marked[at].1, mark),
                    Attachment::Syllable { verse, .. } => {
                        set_syllable(&mut marked[at].1, *verse, "");
                    }
                    _ => {}
                }
            }
        }
    }
    out.extend(
        marked
            .into_iter()
            .map(|(id, marks)| Op::SetMarks { id, marks }),
    );
    out
}

/// The marks `item` carries, where it is a note.
fn marks_of(sheet: &Sheet, item: u64) -> Option<Marks> {
    sheet
        .voices()
        .flat_map(|voice| voice.items.iter())
        .find(|i| i.id() == item)
        .and_then(Item::marks)
        .cloned()
}

/// Take the mark named `mark` off `marks`.
fn clear(marks: &mut Marks, mark: &str) {
    match mark {
        "dynamic" => marks.dynamic = None,
        "ornament" => marks.ornament = None,
        "fermata" => marks.fermata = false,
        "arpeggio" => marks.arpeggio = None,
        "breath" => marks.breath = None,
        "ring" => marks.ring = false,
        "fingering" => marks.fingering = None,
        "harmony" => marks.harmony = None,
        _ => {}
    }
}

/// **The item beside `item` in its voice**: the one after it, `forward`, or
/// the one before -- what the arrows move a selection to. `None` at either
/// end of the voice, where the selection stays.
pub fn beside(sheet: &Sheet, item: u64, forward: bool) -> Option<u64> {
    let (si, vi, index) = sheet.locate(item)?;
    let items = &sheet.staves[si].voices[vi].items;
    let index = if forward {
        index + 1
    } else {
        index.checked_sub(1)?
    };
    items.get(index).map(Item::id)
}

/// **Item `id` in a reader's words**: what it is, its value and its measure,
/// as the pointer's reading says it.
pub fn item_named(sheet: &Sheet, id: u64) -> String {
    said(sheet, &format!("n{id}"), "").unwrap_or_else(|| "a note that is gone".into())
}

/// **An articulation in words**, by its name in MEI.
pub fn articulation_said(name: &str) -> &str {
    match name {
        "stacc" => "staccato",
        "acc" => "accent",
        "ten" => "tenuto",
        "marc" => "marcato",
        other => other,
    }
}

/// **What a note carries, in words**, a phrase each: the marks written on it
/// and what is written over and under it.
pub fn marks_said(marks: &Marks) -> Vec<String> {
    let mut out: Vec<String> = marks
        .articulations
        .iter()
        .map(|name| articulation_said(name).to_string())
        .collect();
    out.extend(marks.dynamic.clone());
    out.extend(marks.ornament.clone());
    out.extend(marks.fermata.then(|| "fermata".to_string()));
    out.extend(marks.grace.is_some().then(|| "grace note".to_string()));
    out.extend(marks.tremolo.map(|strokes| format!("tremolo {strokes}")));
    out.extend(marks.arpeggio.as_ref().map(|way| format!("arpeggio {way}")));
    out.extend(marks.breath.clone());
    out.extend(marks.ring.then(|| "let it ring".to_string()));
    out.extend(marks.fingering.as_ref().map(|f| format!("fingering {f}")));
    out.extend(marks.harmony.as_ref().map(|h| format!("chord symbol {h}")));
    if !marks.lyrics.is_empty() {
        out.push(format!("lyrics \"{}\"", marks.lyrics.join(" / ")));
    }
    out
}

/// **What the status line says of one of them**: what it is and where it is
/// written, in the model's own words.
pub fn describe(sheet: &Sheet, found: &Attachment) -> String {
    match found {
        Attachment::Spanner { kind, from, to } => {
            let (from, to) = (item_named(sheet, *from), item_named(sheet, *to));
            format!("{kind} from {from} to {to} -- Delete takes it away")
        }
        Attachment::Control { kind, on } => {
            let text = sheet
                .controls
                .iter()
                .find(|c| &c.kind == kind && c.on == *on)
                .map(|c| c.text.as_str())
                .unwrap_or_default();
            let name = match kind.as_str() {
                "tempo" => "tempo mark",
                "reh" => "rehearsal mark",
                _ => "direction",
            };
            format!(
                "{name} at {}: \"{text}\" -- Delete takes it away",
                item_named(sheet, *on)
            )
        }
        Attachment::Syllable { item, verse } => {
            let lyrics = marks_of(sheet, *item).unwrap_or_default().lyrics;
            let said = verse.checked_sub(1).and_then(|at| lyrics.get(at));
            let (said, item) = (said.map_or("", String::as_str), item_named(sheet, *item));
            format!("syllable of {item}, verse {verse}: {said} -- Delete takes it away")
        }
        Attachment::Mark { mark, item } => {
            let marks = marks_of(sheet, *item).unwrap_or_default();
            let said = match mark.as_str() {
                "dynamic" => marks.dynamic,
                "ornament" => marks.ornament,
                "arpeggio" => marks.arpeggio,
                "breath" => marks.breath,
                "fingering" => marks.fingering,
                "harmony" => marks.harmony,
                _ => None,
            };
            let name = if mark == "ring" { "let it ring" } else { mark };
            let item = item_named(sheet, *item);
            match said {
                Some(said) => format!("{name} of {item}: {said} -- Delete takes it away"),
                None => format!("{name} of {item} -- Delete takes it away"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::math::ratio::Ratio;
    use clausters_notation::{Control, Pitch, Spanner, Staff, Step, Voice};

    fn sheet() -> Sheet {
        let note = |id: u64| Item::Note {
            id,
            pitches: vec![Pitch {
                step: Step::C,
                alter: 0,
                octave: 4,
                forced: false,
            }],
            dur: Ratio::new(1, 4),
            tie: false,
            marks: Marks {
                dynamic: (id == 2).then(|| "mf".to_string()),
                ornament: (id == 2).then(|| "trill".to_string()),
                ring: id == 2,
                ..Marks::default()
            },
        };
        Sheet {
            next_id: 5,
            staves: vec![Staff {
                clef: "G2".into(),
                voices: vec![Voice {
                    items: (1..=4).map(note).collect(),
                }],
                ..Staff::default()
            }],
            spanners: vec![Spanner {
                kind: "slur".into(),
                from: 1,
                to: 4,
                join: None,
                ratio: None,
            }],
            controls: vec![Control {
                kind: "tempo".into(),
                on: 1,
                text: "Allegro".into(),
                bpm: None,
            }],
            ..Sheet::default()
        }
    }

    fn picked(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn a_selection_is_read_as_what_each_element_is() {
        // an item and an id the engraver minted are nothing attached; the
        // sign a pedal is let go with is the pedal, once
        let found = attached(&picked(&[
            "n2",
            "a-pedal-1-3",
            "a-pedal-1-3-up",
            "a-dynamic-n2",
            "x1y2",
        ]));
        assert_eq!(
            found,
            vec![
                Attachment::Spanner {
                    kind: "pedal".into(),
                    from: 1,
                    to: 3
                },
                Attachment::Mark {
                    mark: "dynamic".into(),
                    item: 2
                },
            ]
        );
        assert_eq!(anchors(&found), vec![1, 3, 2]);
    }

    #[test]
    fn taking_away_a_mark_leaves_the_items_other_marks() {
        let sheet = sheet();
        let found = attached(&picked(&[
            "a-slur-1-4",
            "a-dynamic-n2",
            "a-ring-n2",
            "a-tempo-n1",
        ]));
        let ops = removal(&sheet, &found);
        let kept = Marks {
            ornament: Some("trill".into()),
            ..Marks::default()
        };
        assert_eq!(
            ops,
            vec![
                Op::RemoveSpanner {
                    kind: "slur".into(),
                    from: 1,
                    to: 4
                },
                Op::RemoveControl {
                    kind: "tempo".into(),
                    on: 1
                },
                // the two marks of item 2 in one writing, its trill kept
                Op::SetMarks { id: 2, marks: kept },
            ]
        );
    }

    #[test]
    fn the_arrows_reach_the_item_beside_and_stop_at_the_ends() {
        let sheet = sheet();
        assert_eq!(beside(&sheet, 2, true), Some(3));
        assert_eq!(beside(&sheet, 2, false), Some(1));
        assert_eq!(beside(&sheet, 1, false), None);
        assert_eq!(beside(&sheet, 4, true), None);
        assert_eq!(beside(&sheet, 99, true), None);
    }

    #[test]
    fn each_is_described_in_the_models_words() {
        let sheet = sheet();
        let said = |id: &str| describe(&sheet, &attachment_id(id).unwrap());
        assert!(
            said("a-slur-1-4")
                .starts_with("slur from C4 quarter, measure 1 to C4 quarter, measure 1")
        );
        assert!(said("a-dynamic-n2").starts_with("dynamic of C4 quarter, measure 1: mf"));
        assert!(said("a-ring-n2").starts_with("let it ring of C4 quarter, measure 1"));
        assert!(said("a-tempo-n1").starts_with("tempo mark at C4 quarter, measure 1: \"Allegro\""));
    }
}
