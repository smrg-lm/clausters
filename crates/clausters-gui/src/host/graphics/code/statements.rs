//! **Where the statements of a text's top level start**, by its lines alone:
//! what lets each one be parsed by itself ([`super::syntax`]).
//!
//! A parser reads a text from its start, so one tree for a long file costs
//! the file on the keys that leave it broken. A statement at the top level
//! needs nothing of the ones before it, and where one starts is told by much
//! less than a parse: its line has no indentation, stands in no string, no
//! comment and no bracket that is closed further on, and does not go on with
//! the line before it.
//!
//! **A line is read with the state the one before it ends in** -- in code, or
//! inside a string or a comment of several lines -- and says the one it ends
//! in. So an edit reads its own lines again and then goes on only until a line
//! ends as it did before: a letter typed reads a line, and a quote that opens
//! a string reads as far as the string now reaches.
//!
//! **A bracket nobody closes opens nothing.** While a call is being typed its
//! bracket is open to the end of the file; were the rest of the file inside
//! it, a key would change what every line below is. It is read as the one line
//! that is broken, which is also what the next key usually makes true.
//!
//! **A long statement is cut in its parts**, where what is under its header is
//! told by the indentation: a class of a thousand methods is a thousand and one
//! pieces, each parsed from its first character as if it stood at the top
//! level. A short one is a piece whole.
//!
//! What is here is a reading, not a grammar: where it is wrong two statements
//! are parsed as one, which costs time and no color, or a line that goes on is
//! parsed apart from the one before it.

use super::Language;

/// What a text is inside of between two lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum In {
    #[default]
    Code,
    /// A string of several lines, closed by three of this quote.
    Triple(u8),
    /// A string of one line, closed by this quote, whose line ended in a
    /// backslash.
    Quote(u8),
    /// A comment of several lines.
    Comment,
    /// The text of a template string.
    Template,
}

/// The longest statement that is not cut in its parts, in bytes, which is also
/// the longest piece always parsed whole: a few milliseconds of text that does
/// not read, and much less of one that does.
pub(super) const LONG: usize = 1 << 12;

/// How deep template strings nest in what they insert, as far as it is
/// followed.
const NEST: usize = 4;

/// The state a line starts or ends in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    inside: In,
    /// The braces open in what each template string around inserts.
    braces: [u8; NEST],
    /// How many template strings are around.
    templates: u8,
}

/// Whether a line leaves its statement to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    /// It has no code: what the line before it left stands.
    AsBefore,
    On,
    Ends,
}

/// What is kept of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    /// Its bytes, its end of line included.
    len: u32,
    /// The brackets it closes of the lines before it, and those it leaves
    /// open.
    closes: u16,
    opens: u16,
    end: State,
    /// How far in it is written, in bytes.
    indent: u16,
    /// Whether it reads as the start of a statement, at its indentation.
    starts: bool,
    goes: Goes,
}

impl Line {
    /// Whether the statements of a text stand at the same lines with `other`
    /// in its place.
    fn reads_as(&self, other: &Line) -> bool {
        Line { len: 0, ..*self } == Line { len: 0, ..*other }
    }
}

/// **The lines of a text**, each with what it says of the ones around it.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    language: Language,
    lines: Vec<Line>,
}

impl Lines {
    pub(super) fn read(language: Language, text: &str) -> Lines {
        Lines {
            language,
            lines: scan(language, text.as_bytes(), 0, None, State::default()),
        }
    }

    /// The line byte `at` is in, and the byte it starts at.
    pub(super) fn at(&self, at: usize) -> (usize, usize) {
        let mut start = 0;
        for (i, line) in self.lines.iter().enumerate() {
            let next = start + line.len as usize;
            if next > at {
                return (i, start);
            }
            if i + 1 == self.lines.len() {
                return (i, start);
            }
            start = next;
        }
        (0, 0)
    }

    /// **Bytes `from..old_end` became `from..new_end` of `text`**: the lines
    /// that changed read again. Answers whether where the statements start may
    /// have changed, beyond moving with their text.
    pub(super) fn edit(&mut self, text: &str, from: usize, old_end: usize, new_end: usize) -> bool {
        let bytes = text.as_bytes();
        let (first, start) = self.at(from);
        let (last, last_start) = self.at(old_end);
        let to = last_start + self.lines[last].len as usize - old_end + new_end;
        let before = first.checked_sub(1).map(|i| self.lines[i].end);
        // to the text's end when its last line is among them
        let until = (last + 1 < self.lines.len()).then_some(to);
        let read = scan(
            self.language,
            bytes,
            start,
            until,
            before.unwrap_or_default(),
        );
        let was_end = self.lines[last].end;
        let mut state = read.last().map_or_else(State::default, |l| l.end);
        let was = &self.lines[first..=last];
        let mut moved =
            was.len() != read.len() || was.iter().zip(&read).any(|(a, b)| !a.reads_as(b));
        let mut next = first + read.len();
        self.lines.splice(first..=last, read);
        let (mut at, mut was_end) = (to, was_end);
        while state != was_end && next < self.lines.len() {
            let end = at + self.lines[next].len as usize;
            let line = scan(self.language, bytes, at, Some(end), state)[0];
            was_end = self.lines[next].end;
            state = line.end;
            self.lines[next] = line;
            moved = true;
            (at, next) = (end, next + 1);
        }
        moved
    }

    /// **The byte each piece of the text starts at**, in order, and whether a
    /// statement of the top level starts there or a part of a long one: the
    /// first is the text's start, whatever is there.
    pub(super) fn pieces(&self) -> Vec<(usize, bool)> {
        // the lines inside a pair of brackets, as where that begins and ends
        let mut inside = vec![0i32; self.lines.len() + 1];
        let mut open: Vec<usize> = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            for _ in 0..line.closes {
                let Some(from) = open.pop() else { break };
                inside[from + 1] += 1;
                inside[i + 1] -= 1;
            }
            open.extend(std::iter::repeat_n(i, line.opens as usize));
        }
        // the lines a statement starts at, whatever their indentation
        let mut starts: Vec<(usize, u16)> = vec![(0, 0)];
        let (mut at, mut depth, mut goes_on) = (0, 0, false);
        let mut state = State::default();
        for (i, line) in self.lines.iter().enumerate() {
            depth += inside[i];
            if i > 0 && line.starts && state == State::default() && depth == 0 && !goes_on {
                starts.push((at + line.indent as usize, line.indent));
            }
            match line.goes {
                Goes::AsBefore => {}
                goes => goes_on = goes == Goes::On,
            }
            state = line.end;
            at += line.len as usize;
        }
        let mut out = Vec::new();
        let mut rest = starts.as_slice();
        while let Some((first, after)) = rest.split_first() {
            let under = after.iter().take_while(|(_, indent)| *indent > 0).count();
            let end = after.get(under).map_or(at, |(start, _)| *start);
            out.push((first.0, true));
            self.cut(first.0, &after[..under], end, &mut out);
            rest = &after[under..];
        }
        out
    }

    /// The parts of what starts at byte `start` and ends at `end`, added to
    /// `out`: none when it is short, else what stands under it at the least
    /// indentation, each cut in turn. `under` is where statements start in it.
    fn cut(&self, start: usize, under: &[(usize, u16)], end: usize, out: &mut Vec<(usize, bool)>) {
        // the braces of a script hold what is under them
        let cuts = self.language == Language::Python && end - start > LONG;
        let Some(least) = under.iter().map(|(_, i)| *i).min().filter(|_| cuts) else {
            return;
        };
        let mut rest = under;
        while let Some(i) = rest.iter().position(|(_, indent)| *indent == least) {
            let (part, after) = (rest[i].0, &rest[i + 1..]);
            let within = after.iter().take_while(|(_, i)| *i > least).count();
            let end = after.get(within).map_or(end, |(start, _)| *start);
            out.push((part, false));
            self.cut(part, &after[..within], end, out);
            rest = &after[within..];
        }
    }

    /// The parts of lines from byte `from` to `to` that start inside a string
    /// (`true`) or a comment (`false`) of several lines.
    pub(super) fn inside(&self, from: usize, to: usize) -> Vec<(usize, usize, bool)> {
        let (mut i, mut at) = self.at(from);
        let mut out = Vec::new();
        while at < to && i < self.lines.len() {
            let end = at + self.lines[i].len as usize;
            let state = i.checked_sub(1).map(|i| self.lines[i].end.inside);
            if let Some(state) = state.filter(|s| *s != In::Code) {
                out.push((at.max(from), end.min(to), state != In::Comment));
            }
            (at, i) = (end, i + 1);
        }
        out
    }
}

/// The lines of `text` from byte `from`, where one starts, to `to`, where one
/// ends, or to the text's end; the first starting in `state`. The text's last line has no end of
/// line, and is one even when it is empty.
fn scan(
    language: Language,
    text: &[u8],
    from: usize,
    to: Option<usize>,
    mut state: State,
) -> Vec<Line> {
    let mut out = Vec::new();
    let mut at = from;
    loop {
        let ended = text[at..].iter().position(|b| *b == b'\n');
        let end = ended.map_or(text.len(), |i| at + i);
        let next = end + usize::from(ended.is_some());
        let mut line = read(language, &text[at..end], state);
        line.len = (next - at) as u32;
        state = line.end;
        out.push(line);
        at = next;
        if ended.is_none() || to.is_some_and(|to| at >= to) {
            return out;
        }
    }
}

/// One line, its end of line left out, that starts in `state`.
fn read(language: Language, line: &[u8], mut state: State) -> Line {
    let clean = state == State::default();
    let (mut opens, mut closes) = (0u16, 0u16);
    // the last byte of code, which says whether the line goes on
    let mut last: Option<u8> = None;
    let mut i = 0;
    while i < line.len() {
        let c = line[i];
        let rest = &line[i..];
        match state.inside {
            In::Triple(q) => match c {
                b'\\' => i += 2,
                _ if rest.starts_with(&[q, q, q]) => {
                    (state.inside, last) = (In::Code, Some(q));
                    i += 3;
                }
                _ => i += 1,
            },
            In::Quote(q) => match c {
                b'\\' => i += 2,
                _ => {
                    if c == q {
                        (state.inside, last) = (In::Code, Some(q));
                    }
                    i += 1;
                }
            },
            In::Comment => match rest.windows(2).position(|w| w == b"*/") {
                Some(end) => {
                    state.inside = In::Code;
                    i += end + 2;
                }
                None => i = line.len(),
            },
            In::Template => match c {
                b'\\' => i += 2,
                b'`' => {
                    (state.inside, last) = (In::Code, Some(c));
                    state.templates -= 1;
                    i += 1;
                }
                _ if rest.starts_with(b"${") => {
                    state.inside = In::Code;
                    i += 2;
                }
                _ => i += 1,
            },
            In::Code => {
                let script = language == Language::JavaScript;
                let mut wide = 1;
                match c {
                    b' ' | b'\t' | b'\r' => {
                        i += 1;
                        continue;
                    }
                    b'#' if !script => break,
                    b'/' if script && rest.starts_with(b"//") => break,
                    b'/' if script && rest.starts_with(b"/*") => {
                        state.inside = In::Comment;
                        i += 2;
                        continue;
                    }
                    b'/' if script && takes_a_value(&line[..i], last) => {
                        if let Some(end) = pattern_end(rest) {
                            last = Some(b'a');
                            i += end;
                            continue;
                        }
                    }
                    b'"' | b'\'' if !script && rest.starts_with(&[c, c, c]) => {
                        state.inside = In::Triple(c);
                        wide = 3;
                    }
                    b'"' | b'\'' => state.inside = In::Quote(c),
                    b'`' if script => {
                        if (state.templates as usize) < NEST {
                            state.braces[state.templates as usize] = 0;
                            state.templates += 1;
                            state.inside = In::Template;
                        }
                    }
                    // the braces of what a template string inserts are its own
                    b'{' | b'}' if state.templates > 0 => {
                        let braces = &mut state.braces[state.templates as usize - 1];
                        match c {
                            b'{' => *braces = braces.saturating_add(1),
                            _ if *braces == 0 => state.inside = In::Template,
                            _ => *braces -= 1,
                        }
                    }
                    b'(' | b'[' | b'{' => opens = opens.saturating_add(1),
                    b')' | b']' | b'}' if opens > 0 => opens -= 1,
                    b')' | b']' | b'}' => closes = closes.saturating_add(1),
                    _ => {}
                }
                last = Some(c);
                i += wide;
            }
        }
    }
    // a string of one line ends with it, unless its last byte is a backslash,
    // which the scan stepped past the end with
    if matches!(state.inside, In::Quote(_)) && i <= line.len() {
        state.inside = In::Code;
    }
    let indent = line.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let line = &line[indent..];
    Line {
        len: 0,
        indent: indent.min(u16::MAX as usize) as u16,
        closes,
        opens,
        end: state,
        starts: clean && starts(language, line, last),
        goes: match last {
            None if clean => Goes::AsBefore,
            Some(c) if goes_on(language, line, c) => Goes::On,
            _ => Goes::Ends,
        },
    }
}

/// Whether what follows `last` in a line of JavaScript is a value, so a slash
/// there opens a pattern rather than divides.
fn takes_a_value(before: &[u8], last: Option<u8>) -> bool {
    match last {
        None => true,
        Some(b')' | b']' | b'}' | b'"' | b'\'' | b'`') => false,
        Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$') || c >= 0x80 => {
            let before = before.trim_ascii_end();
            [&b"return"[..], b"typeof", b"case"]
                .iter()
                .any(|w| before.ends_with(w))
        }
        Some(_) => true,
    }
}

/// Where the pattern `text` starts with ends, past its closing slash.
fn pattern_end(text: &[u8]) -> Option<usize> {
    let (mut i, mut class) = (1, false);
    while i < text.len() {
        match text[i] {
            b'\\' => i += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether a line of code, its indentation left out, starts a statement: with
/// nothing that goes on with the one before.
fn starts(language: Language, line: &[u8], last: Option<u8>) -> bool {
    let (Some(first), Some(_)) = (line.first(), last) else {
        return false;
    };
    if matches!(first, b')' | b']' | b'}') {
        return false;
    }
    let word = line
        .iter()
        .position(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        .map_or(line, |end| &line[..end]);
    match language {
        Language::Python => !matches!(word, b"elif" | b"else" | b"except" | b"finally"),
        Language::JavaScript => {
            !b".,?:=+-*/%&|^<>".contains(first) && !matches!(word, b"else" | b"catch" | b"finally")
        }
        Language::Plain => false,
    }
}

/// Whether a line of code whose last byte is `last` goes on in the next.
fn goes_on(language: Language, line: &[u8], last: u8) -> bool {
    match language {
        // a decorator is of what it stands over
        Language::Python => last == b'\\' || line.first() == Some(&b'@'),
        Language::JavaScript => b".,?:=+-*/%&|^<>".contains(&last),
        Language::Plain => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first line of each statement of `text`.
    fn split(language: Language, text: &str) -> Vec<&str> {
        let lines = Lines::read(language, text);
        let line = |(at, _): &(usize, bool)| text[*at..].lines().next().unwrap_or("");
        lines.pieces().iter().map(line).collect()
    }

    /// **A Python statement is its header and everything under it**: the
    /// clauses that go on with it, its decorators, the lines of its brackets
    /// and of its strings.
    #[test]
    fn python_splits_at_its_statements() {
        let text = "import a\n# note\n@wrap\n# of f\ndef f(x):\n    return 1\n# out\n    y\n\
                    if a:\n    b\nelif c:\n    d\nelse:\n    e\nx = [\n1,\n2,\n]\n\
                    s = '''\ndef no():\n'''\nt = 1 + \\\n2\nu = 'a\\\nb'\nv = 3";
        let expect = [
            "import a",
            "@wrap",
            "if a:",
            "x = [",
            "s = '''",
            "t = 1 + \\",
            "u = 'a\\",
            "v = 3",
        ];
        assert_eq!(split(Language::Python, text), expect);
    }

    /// **A line that is broken is broken alone**: a string of one line or a
    /// bracket nobody closes reaches no other statement, and a bracket closed
    /// further on does.
    #[test]
    fn what_nobody_closes_is_one_line() {
        let text = "print('a (b\nprint((c\nx = 1\ny = (1,\nz)\n";
        let expect = ["print('a (b", "print((c", "x = 1", "y = (1,"];
        assert_eq!(split(Language::Python, text), expect);
    }

    /// **A long statement is cut in its parts**, and those that are long in
    /// theirs, each from its first character; a short one is whole.
    #[test]
    fn a_long_statement_is_cut_in_its_parts() {
        let method = "    @wrap\n    def f(self):\n        if a:\n            b\n        else:\n            c\n";
        let body = "        x = 1\n        for y in z:\n            y\n".repeat(400);
        let text = format!(
            "class A:\n    \"\"\"doc\"\"\"\n{method}{method}    def g(self):\n{body}def h():\n    pass\n"
        );
        let lines = Lines::read(Language::Python, &text);
        let pieces = lines.pieces();
        let line = |at: usize| text[at..].lines().next().unwrap_or("");
        let shown: Vec<_> = pieces.iter().map(|(at, top)| (line(*at), *top)).collect();
        let expect = [
            ("class A:", true),
            ("\"\"\"doc\"\"\"", false),
            ("@wrap", false),
            ("@wrap", false),
            ("def g(self):", false),
            ("x = 1", false),
            ("for y in z:", false),
        ];
        assert_eq!(shown[..7], expect);
        assert_eq!(shown.len(), 5 + 800 + 1);
        assert_eq!(shown.last(), Some(&("def h():", true)));
    }

    #[test]
    fn javascript_splits_at_its_statements() {
        let text = "const re = /[`/]\"/;\nfunction f() {\nreturn a / b / c\n}\n\
                    const t = `a\n${b({c: `d\n`})}\nlet no`;\nconst u =\n3\nfoo\n  .bar()\n.baz()\n\
                    /* let\nno */\nif (a) {\n}\nelse {\n}\nlet v";
        let expect = [
            "const re = /[`/]\"/;",
            "function f() {",
            "const t = `a",
            "const u =",
            "foo",
            "if (a) {",
            "let v",
        ];
        assert_eq!(split(Language::JavaScript, text), expect);
    }

    /// **An edit leaves the lines a reading from nothing gives**, whatever it
    /// opens, closes or joins, and says when no statement moved.
    #[test]
    fn an_edit_reads_as_a_text_read_whole() {
        let base =
            "a = 1\ndef f(x):\n    '''doc'''\n    return (x)\nb = [\n1]\nc = \"\"\"z\"\"\"\n";
        let pieces = [
            "",
            "x",
            "\n",
            "\"\"\"",
            "'''",
            "(",
            ")]",
            "\\",
            "# ",
            "\nq = 2\n",
            "'",
        ];
        let mut seed = 7u64;
        let mut roll = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..200 {
            let mut text = base.to_string();
            let mut lines = Lines::read(Language::Python, &text);
            for _ in 0..12 {
                let from = roll(text.len() + 1);
                let to = (from + [0, 0, 1, 9][roll(4)]).min(text.len());
                let put = pieces[roll(pieces.len())];
                let was = lines.pieces().len();
                text.replace_range(from..to, put);
                let moved = lines.edit(&text, from, to, from + put.len());
                let whole = Lines::read(Language::Python, &text);
                assert_eq!(lines.lines, whole.lines, "{text:?}");
                assert!(moved || lines.pieces().len() == was);
            }
        }
    }

    /// **A key reads its line and no other**, however long the text is, and a
    /// string opened reads as far as it reaches.
    #[test]
    fn a_letter_moves_no_statement() {
        let mut text = "x = 1\n".repeat(1000);
        let mut lines = Lines::read(Language::Python, &text);
        text.insert(3000, 'y');
        assert!(!lines.edit(&text, 3000, 3000, 3001));
        assert_eq!(lines.pieces().len(), 1000);
        text.insert_str(3001, "'''");
        assert!(lines.edit(&text, 3001, 3001, 3004));
        assert_eq!(lines.pieces().len(), 501);
        assert_eq!(lines.inside(3007, 3013), [(3010, 3013, true)]);
    }
}
