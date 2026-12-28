//! **What a score in another format says that its reading does not.**
//!
//! An engraver converts what it loads into MEI, and its readers leave things
//! out: some it logs, some it drops in silence. The page then opens as if it
//! were whole. Here the text of the file is held against the model read from
//! it, for what the text says in a way that can be counted: what the model can
//! be given back is, and the rest is said in a reader's words.

use clausters_core::math::ratio::Ratio;

use crate::Sheet;

/// What the engraver logs of an ABC that says nothing more: it warns of every
/// tempo, whose value is held against the text here, and of a tune with no
/// title, which lost none.
const KNOWN: &[&str] = &["Tempo definitions", "Title field missing"];

/// What the engraver logs of the layout it is asked for, whatever it reads:
/// its breaks are the document's where it has any, and this one has none.
const LAYOUT: &str = "Requesting layout with smart breaks";

/// Whether `data` is the encoding a score is held in, which nothing converts.
#[must_use]
pub fn is_mei(data: &str) -> bool {
    data.contains("<mei")
}

/// Whether `data` is ABC: it has a key field, which every tune has.
fn is_abc(data: &str) -> bool {
    !data.trim_start().starts_with('<') && data.lines().any(|line| line.starts_with("K:"))
}

/// **`sheet` as the engraver read it from `data`, given back what the engraver
/// left out and the text says**, and what is still missing, each in a reader's
/// words. `said` is what the engraver logged as it read.
///
/// Nothing for a document in MEI, whose own reader says what it does not keep
/// ([`crate::dropped`]).
pub fn recover(data: &str, said: &[String], sheet: &mut Sheet) -> Vec<String> {
    if is_mei(data) {
        return Vec::new();
    }
    let mut lost = Vec::new();
    let mut endings = 0;
    if is_abc(data) {
        let tempos = abc_tempos(data, sheet);
        endings = abc_endings(data);
        let tunes = data.lines().filter(|line| line.starts_with("X:")).count();
        if tunes > 1 {
            lost.push(format!("only one of its {tunes} tunes was read"));
        }
        if !tempos {
            lost.push("the note value its tempo counts was not read".into());
        }
    } else if data.contains("<score-partwise") || data.contains("<score-timewise") {
        endings = xml_endings(data);
    }
    if endings > sheet.grid.endings.len() {
        lost.push("its first and second endings were not read".into());
    }
    let mut warned: Vec<&str> = Vec::new();
    for line in said {
        let line = line.trim().trim_start_matches("[Warning]").trim();
        let line = line.trim_start_matches("[Error]").trim();
        let known =
            line.contains(LAYOUT) || is_abc(data) && KNOWN.iter().any(|known| line.contains(known));
        if !known && !line.is_empty() && !warned.contains(&line) {
            warned.push(line);
        }
    }
    // a long file warns by the hundred: the first and how many more
    match warned.as_slice() {
        [] => {}
        [one] => lost.push(format!("the engraver says: {one}")),
        [one, more @ ..] => {
            lost.push(format!(
                "the engraver says: {one} (and {} more)",
                more.len()
            ));
        }
    }
    lost
}

/// The tempos of an ABC given the value they count, which the engraver takes
/// for a quarter: `Q:3/8=110` is 165 quarters a minute. Whether each found the
/// one of the model it is.
fn abc_tempos(data: &str, sheet: &mut Sheet) -> bool {
    let counted: Vec<(Ratio, f64)> = fields(data, 'Q').iter().filter_map(|q| tempo(q)).collect();
    let quarter = Ratio::new(1, 4);
    if counted.iter().all(|(unit, _)| *unit == quarter) {
        return true;
    }
    let mut marks: Vec<&mut f64> = sheet
        .controls
        .iter_mut()
        .filter(|control| control.kind == "tempo")
        .filter_map(|control| control.bpm.as_mut())
        .collect();
    if marks.len() != counted.len() {
        return false;
    }
    for (bpm, (unit, beats)) in marks.iter_mut().zip(&counted) {
        **bpm = beats * (*unit / quarter).to_f64();
    }
    true
}

/// The values of field `name`, on lines of their own and written in the music
/// (`[Q:1/4=90]`), in order.
fn fields(data: &str, name: char) -> Vec<&str> {
    let inline = format!("[{name}:");
    let mut out = Vec::new();
    for line in data
        .lines()
        .map(|line| line.split('%').next().unwrap_or(""))
    {
        if let Some(value) = line.strip_prefix(name).and_then(|l| l.strip_prefix(':')) {
            out.push(value.trim());
            continue;
        }
        let mut left = line;
        while let Some(at) = left.find(&inline) {
            left = &left[at + inline.len()..];
            let end = left.find(']').unwrap_or(left.len());
            out.push(left[..end].trim());
            left = &left[end..];
        }
    }
    out
}

/// What a tempo field counts and how many a minute: `"Allegro" 3/8=110`. Several
/// values are beaten as one (`1/4 1/8=80`). None for one with words alone.
fn tempo(field: &str) -> Option<(Ratio, f64)> {
    // the words are between quotes, before or after
    let plain: String = field.split('"').step_by(2).collect();
    let (values, beats) = plain.split_once('=')?;
    let beats: f64 = beats.trim().parse().ok()?;
    let mut unit = Ratio::ZERO;
    for value in values.split_whitespace() {
        let (num, den) = value.split_once('/')?;
        let (num, den) = (num.parse::<i64>().ok()?, den.parse::<i64>().ok()?);
        if num <= 0 || den <= 0 {
            return None;
        }
        unit = unit + Ratio::new(num, den);
    }
    (unit > Ratio::ZERO && beats > 0.0).then_some((unit, beats))
}

/// How many endings the music of an ABC opens: `|1`, `:|2` and `[1`, outside
/// what is written between quotes.
fn abc_endings(data: &str) -> usize {
    let mut found = 0;
    for line in data.lines() {
        // a field, a comment or a line of words is no music
        let mut head = line.chars();
        if matches!((head.next(), head.next()), (Some('%'), _) | (Some('A'..='Z' | 'a'..='z'), Some(':')))
        {
            continue;
        }
        let music: String = line.split('"').step_by(2).collect();
        let music = music.split('%').next().unwrap_or("").as_bytes();
        found += music
            .windows(2)
            .filter(|two| matches!(two[0], b'|' | b'[') && two[1].is_ascii_digit())
            .count();
        // with a space before the number: `| 1`, which no note is
        found += music
            .windows(3)
            .filter(|three| three[0] == b'|' && three[1] == b' ' && three[2].is_ascii_digit())
            .count();
    }
    found
}

/// How many endings the first part of a MusicXML opens; every part repeats
/// them.
fn xml_endings(data: &str) -> usize {
    let part = data.find("<part ").map_or("", |at| &data[at..]);
    let part = part.find("</part>").map_or(part, |end| &part[..end]);
    part.split("<ending")
        .skip(1)
        .filter_map(|tag| tag.split('>').next())
        .filter(|tag| tag.contains("type=\"start\""))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Slot, add_control, voice_to_sheet};

    const JIG: &str = "X:1\nT:Jig\nM:6/8\nL:1/8\nQ:3/8=110\nK:G\n|:GAB cde|1 gfe dcB:|2 gfe g3|]\n";

    fn read_at(bpm: &[f64]) -> Sheet {
        let voice: Vec<Slot> = (0..8).map(|i| Slot::note(vec![60 + i], 8)).collect();
        let mut sheet = voice_to_sheet(&voice, "4/4", "G2", "C");
        sheet.assign_ids();
        for (i, bpm) in bpm.iter().enumerate() {
            let on = sheet.staves[0].voices[0].items[i].id();
            sheet = add_control(sheet, "tempo", on, String::new(), Some(*bpm)).unwrap();
        }
        sheet
    }

    #[test]
    fn a_tempo_of_an_abc_keeps_the_value_it_counts() {
        let mut sheet = read_at(&[110.0]);
        let said =
            vec!["[Warning] ABC import: Tempo definitions are not fully supported yet".to_string()];
        let lost = recover(JIG, &said, &mut sheet);
        assert_eq!(sheet.controls[0].bpm, Some(165.0));
        assert_eq!(lost, ["its first and second endings were not read"]);
    }

    #[test]
    fn a_tempo_is_read_with_its_words_and_inside_the_music() {
        assert_eq!(
            tempo("\"Allegro\" 1/4=120"),
            Some((Ratio::new(1, 4), 120.0))
        );
        assert_eq!(
            tempo("1/4 1/8=80 \"Swing\""),
            Some((Ratio::new(3, 8), 80.0))
        );
        assert_eq!(tempo("\"Lento\""), None);
        assert_eq!(tempo("120"), None);
        assert_eq!(
            fields("Q:1/4=90 % slow\nABc [Q:1/2=60]de", 'Q'),
            ["1/4=90", "1/2=60"]
        );
        let mut sheet = read_at(&[90.0, 60.0]);
        recover("Q:1/4=90\nK:C\nABc [Q:1/2=60]de", &[], &mut sheet);
        let read: Vec<_> = sheet.controls.iter().map(|c| c.bpm).collect();
        assert_eq!(read, [Some(90.0), Some(120.0)]);
    }

    /// One that cannot be told from the others is said and not guessed at.
    #[test]
    fn a_tempo_the_reading_has_not_is_said() {
        let mut sheet = read_at(&[]);
        let lost = recover("Q:3/8=90\nK:C\nABc", &[], &mut sheet);
        assert_eq!(lost, ["the note value its tempo counts was not read"]);
    }

    #[test]
    fn endings_are_counted_in_the_music_alone() {
        assert_eq!(abc_endings(JIG), 2);
        assert_eq!(abc_endings("A|[1 B:|[2 c|]"), 2);
        assert_eq!(abc_endings("\"[1\"A|B|c2|d\nw:one|2 three\n% |1"), 0);
        let xml = "<score-partwise><part id=\"a\"><ending number=\"1\" type=\"start\"/>\
                   <ending number=\"1\" type=\"stop\"/></part><part id=\"b\">\
                   <ending number=\"1\" type=\"start\"/></part></score-partwise>";
        let mut sheet = read_at(&[]);
        assert_eq!(
            recover(xml, &[], &mut sheet),
            ["its first and second endings were not read"]
        );
        sheet.grid.endings.push((0, 0, "1".into()));
        assert!(recover(xml, &[], &mut sheet).is_empty());
    }

    #[test]
    fn what_the_engraver_says_is_said_once_and_an_mei_says_nothing() {
        let said = ["[Warning] No end", "[Warning] No end", "[Error] No clef"].map(String::from);
        let mut sheet = read_at(&[]);
        assert_eq!(
            recover("K:C\nABc", &said, &mut sheet),
            ["the engraver says: No end (and 1 more)"]
        );
        assert!(recover("<mei></mei>", &said, &mut sheet).is_empty());
        // of the layout asked for, nothing: the file lost none of it
        let layout = [
            "[Warning] Requesting layout with smart breaks but nothing provided in \
                       the data"
                .to_string(),
        ];
        assert!(recover("<score-partwise/>", &layout, &mut sheet).is_empty());
    }
}
