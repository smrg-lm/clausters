//! **The code's syntax, kept as trees**: what each part of the text is,
//! for the color it is drawn in.
//!
//! **Each statement of the top level is a tree of its own**, and each part of a
//! long one, where the text's lines say it starts ([`super::statements`]), and
//! it is parsed when it is
//! asked about: when a view shows it, a caret stands in it, a block of it is
//! evaluated. So what a long file costs is what is seen of it, a key parses the
//! statement it is typed in and no other, and a line that does not read leaves
//! the ones around it as they were.
//!
//! An edit is told to the tree of its statement -- where it was, what it
//! removed, what it inserted -- so the next parse reads again only what the
//! edit touched. The parse itself is asked for after the edits
//! ([`Syntax::parse`]), so an undo of a run of typing, or an indentation of
//! many lines, is one parse.
//!
//! **A parse can be given a time, and continued.** One piece can be long
//! too -- a table, a script inside a pair of braces, a string nobody closed --
//! and left broken by a half-typed line it costs a search for the reading that
//! recovers. So a parse stops when its time is up and the next one carries on
//! where it stopped; meanwhile the tree is the one before, its places moved by
//! the edits, and the text keeps the colors it had until the parse catches up.
//!
//! What each part is comes from the grammar's own highlighting query, asked
//! only over the bytes a view shows. The query's names (`keyword`,
//! `function`, `string`, ...) become a [`Kind`] each, and the element draws
//! a kind in its theme role (`syntax_keyword`, ...).
//!
//! **Which name wins.** A query's patterns overlap: one node can be named by
//! several, and a node inside another by its own. The later pattern names a
//! node over an earlier one -- the grammars write their general patterns
//! first and the exceptions after: `(identifier) @variable`, then an
//! identifier that starts with a capital -- and a node inside another is
//! named over it, as an escape inside a string is -- but for a regular
//! expression, which is one color whole.
//!
//! A build without the `highlight` feature keeps the same surface and
//! answers no spans: code is drawn in one color.

use super::Language;

/// **What a part of the code is**, as far as its color goes. Each is a
/// theme role of its own, named `syntax_` and the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A keyword, and a constant the language names (`None`, `true`, `this`).
    Keyword,
    /// A keyword that moves control or brings a module in (`if`, `return`,
    /// `import`).
    Control,
    /// A name: a variable, a property, a parameter.
    Name,
    /// A function's name, defined or called.
    Function,
    /// A type, and a name that starts with a capital.
    Type,
    Number,
    String,
    /// A regular expression written as a literal.
    Regexp,
    Comment,
    /// An operator, punctuation, an escape inside a string.
    Operator,
}

impl Kind {
    /// The kind a query's capture name stands for; a name with none
    /// (`embedded`) leaves what is under it as it was.
    #[cfg_attr(not(feature = "highlight"), allow(dead_code))]
    fn of_capture(name: &str) -> Option<Kind> {
        Some(match name {
            "string.special" => Kind::Regexp,
            "constant.builtin" | "variable.builtin" => Kind::Keyword,
            _ => match name.split('.').next().unwrap_or(name) {
                "keyword" => Kind::Keyword,
                "variable" | "property" | "constant" => Kind::Name,
                "function" => Kind::Function,
                "type" | "constructor" => Kind::Type,
                "number" => Kind::Number,
                "string" => Kind::String,
                "comment" => Kind::Comment,
                "operator" | "punctuation" | "escape" => Kind::Operator,
                _ => return None,
            },
        })
    }
}

/// **A run of the text of one kind**: bytes `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// What stands at the top level in a statement of the text, as byte ranges,
/// and the bytes of the statement ([`Syntax::top_level`]).
pub type TopLevel = (Vec<(usize, usize)>, (usize, usize));

/// **What the tree says of a bracket**: whether it is the code's, and the
/// one it pairs with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// Punctuation of the code, paired with the bracket at this byte, or
    /// with none.
    Code(Option<usize>),
    /// A character of a string, a comment or a pattern: not a bracket.
    Text,
}

/// Whether `kind`, a node's, is text rather than code: a string, a part of
/// one, a comment.
#[cfg_attr(not(feature = "highlight"), allow(dead_code))]
fn is_text_node(kind: &str) -> bool {
    kind.contains("string") || kind.contains("comment")
}

/// Whether keyword `word` moves control or brings a module in: the keywords
/// the grammars name as one, told apart by what they say.
#[cfg_attr(not(feature = "highlight"), allow(dead_code))]
fn control(language: Language, word: &str) -> bool {
    match language {
        Language::Python => matches!(
            word,
            "if" | "elif"
                | "else"
                | "for"
                | "while"
                | "try"
                | "except"
                | "finally"
                | "return"
                | "raise"
                | "break"
                | "continue"
                | "with"
                | "pass"
                | "assert"
                | "await"
                | "yield"
                | "match"
                | "case"
                | "import"
                | "from"
        ),
        Language::JavaScript => matches!(
            word,
            "if" | "else"
                | "switch"
                | "case"
                | "default"
                | "for"
                | "while"
                | "do"
                | "break"
                | "continue"
                | "return"
                | "throw"
                | "try"
                | "catch"
                | "finally"
                | "yield"
                | "await"
                | "import"
                | "export"
                | "from"
        ),
        Language::Plain => false,
    }
}

#[cfg(feature = "highlight")]
mod tree {
    use std::ops::ControlFlow;
    use std::sync::OnceLock;
    use std::time::Duration;

    use tree_sitter::{
        InputEdit, ParseOptions, ParseState, Parser, Point, Query, QueryCursor, StreamingIterator,
        Tree,
    };
    use web_time::Instant;

    use super::super::statements::{LONG, Lines};
    use super::{Bracket, Kind, Language, Span, TopLevel, control, is_text_node};

    /// A grammar's highlighting query and the kind each of its names is.
    struct Highlights {
        query: Query,
        kinds: Vec<Option<Kind>>,
        keyword: Option<u32>,
    }

    impl Highlights {
        fn new(grammar: &tree_sitter::Language, source: &str) -> Option<Highlights> {
            let query = Query::new(grammar, source)
                .map_err(|e| tracing::warn!("code: a highlighting query does not read: {e}"))
                .ok()?;
            let kinds = query
                .capture_names()
                .iter()
                .map(|n| Kind::of_capture(n))
                .collect();
            let keyword = query.capture_index_for_name("keyword");
            Some(Highlights {
                query,
                kinds,
                keyword,
            })
        }
    }

    fn grammar(language: Language) -> Option<tree_sitter::Language> {
        match language {
            Language::Python => Some(tree_sitter_python::LANGUAGE.into()),
            Language::JavaScript => Some(tree_sitter_javascript::LANGUAGE.into()),
            Language::Plain => None,
        }
    }

    /// The language's query, read once for the process.
    fn highlights(language: Language) -> Option<&'static Highlights> {
        static PYTHON: OnceLock<Option<Highlights>> = OnceLock::new();
        static JAVASCRIPT: OnceLock<Option<Highlights>> = OnceLock::new();
        let (cell, source) = match language {
            Language::Python => (&PYTHON, tree_sitter_python::HIGHLIGHTS_QUERY),
            Language::JavaScript => (&JAVASCRIPT, tree_sitter_javascript::HIGHLIGHT_QUERY),
            Language::Plain => return None,
        };
        cell.get_or_init(|| Highlights::new(&grammar(language)?, source))
            .as_ref()
    }

    /// Where byte `at` of `text` is, as a row and a byte column.
    fn point(text: &str, at: usize) -> Point {
        let before = &text.as_bytes()[..at];
        let row = before.iter().filter(|b| **b == b'\n').count();
        let column = at
            - before
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |i| i + 1);
        Point { row, column }
    }

    /// `from` moved past `s`.
    fn advance(from: Point, s: &str) -> Point {
        match s.rfind('\n') {
            Some(i) => Point {
                row: from.row + s.bytes().filter(|b| *b == b'\n').count(),
                column: s.len() - i - 1,
            },
            None => Point {
                row: from.row,
                column: from.column + s.len(),
            },
        }
    }

    /// How long a piece longer than [`LONG`] may take of the frame that first
    /// shows it.
    const FIRST: Duration = Duration::from_millis(4);

    /// How long a question about a place may take to parse its statement.
    const ASKED: Duration = Duration::from_micros(1500);

    /// A statement of the top level or a part of a long one: its bytes and its
    /// tree, whose places are counted from its start.
    #[derive(Clone)]
    struct Statement {
        start: usize,
        len: usize,
        /// Whether a statement of the top level starts here.
        top: bool,
        tree: Option<Tree>,
        /// Whether the tree is of the text as it is.
        fresh: bool,
    }

    impl Statement {
        fn unread(start: usize, len: usize, top: bool) -> Statement {
            Statement {
                start,
                len,
                top,
                tree: None,
                fresh: false,
            }
        }

        fn end(&self) -> usize {
            self.start + self.len
        }
    }

    /// **What was edited since the statements were last brought up**: bytes
    /// `start..old_end` of the text they are of are `start..new_end` of it now.
    #[derive(Clone, Copy)]
    struct Edited {
        start: usize,
        old_end: usize,
        new_end: usize,
    }

    /// The trees of a text in one language, and the parser that keeps them.
    pub struct Syntax {
        language: Language,
        parser: Option<Parser>,
        /// The one that parses the long statements, a time at once: what the
        /// short ones need in between does not make it start again.
        long: Option<Parser>,
        /// The lines of the text; none until it is read.
        lines: Option<Lines>,
        /// The statements, in order and with nothing between them.
        statements: Vec<Statement>,
        edited: Option<Edited>,
        /// The bytes last asked about whole: what a view shows, and what a
        /// parse with no place named is of.
        shown: (usize, usize),
        /// The start of the long statement whose parse stopped at its time:
        /// its parser holds where.
        stopped: Option<usize>,
    }

    impl Syntax {
        pub fn new(language: Language) -> Syntax {
            let parser = || {
                let mut parser = Parser::new();
                parser.set_language(&grammar(language)?).ok()?;
                Some(parser)
            };
            Syntax {
                language,
                parser: parser(),
                long: parser(),
                lines: None,
                statements: Vec::new(),
                edited: None,
                shown: (0, 0),
                stopped: None,
            }
        }

        pub fn language(&self) -> Language {
            self.language
        }

        /// The text replaced whole: it is read afresh when it is asked about.
        pub fn reset(&mut self) {
            self.lines = None;
            self.statements.clear();
            self.edited = None;
            self.restart();
        }

        /// A parse that stopped is not carried on: the text it read changed,
        /// or another is wanted first.
        fn restart(&mut self) {
            if self.stopped.take().is_some()
                && let Some(parser) = self.long.as_mut()
            {
                parser.reset();
            }
        }

        /// Whether a tree of what is shown is behind the text: a parse is
        /// still to do.
        pub fn parsing(&self) -> bool {
            let (from, to) = self.shown;
            self.parser.is_some()
                && from < to
                && (self.lines.is_none()
                    || self.edited.is_some()
                    || self.statements[self.among(from, to)]
                        .iter()
                        .any(|s| !s.fresh))
        }

        /// **An edit, told to the trees**: at byte `at`, `removed` bytes became
        /// `inserted`. Several before the next question are one.
        pub fn edit(&mut self, at: usize, removed: usize, inserted: usize) {
            if at < self.shown.1 {
                self.shown.1 = (self.shown.1 + inserted).saturating_sub(removed).max(at);
            }
            if self.lines.is_none() {
                return;
            }
            let was = self.edited.unwrap_or(Edited {
                start: at,
                old_end: at,
                new_end: at,
            });
            let end = was.new_end.max(at + removed);
            self.edited = Some(Edited {
                start: was.start.min(at),
                old_end: was.old_end + end - was.new_end,
                new_end: end - removed + inserted,
            });
        }

        /// The statements bytes `from..to` are in, by their places.
        fn among(&self, from: usize, to: usize) -> std::ops::Range<usize> {
            let first = self.at(from);
            let end = self.statements.partition_point(|s| s.start < to);
            first..end.max(first)
        }

        /// The statement byte `at` is in.
        fn at(&self, at: usize) -> usize {
            self.statements
                .partition_point(|s| s.start <= at)
                .saturating_sub(1)
        }

        /// **The statements brought up to `text`**: the lines an edit touched
        /// read again, every statement it did not kept with its tree, and the
        /// tree of the one it did told of it.
        fn settle(&mut self, text: &str) {
            if self.lines.is_none() {
                let lines = Lines::read(self.language, text);
                self.statements = apart(lines.pieces(), text.len(), Statement::unread);
                self.lines = Some(lines);
                return;
            }
            let Some(edited) = self.edited.take() else {
                return;
            };
            let Edited {
                start,
                old_end,
                new_end,
            } = edited;
            // a parse that stopped goes on when its statement is elsewhere
            let carried = self.stopped.and_then(|at| {
                let len = self.statements.get(self.at(at))?.len;
                let to = if at >= old_end && at > start {
                    at - old_end + new_end
                } else if at + len <= start {
                    at
                } else {
                    return None;
                };
                Some((to, len))
            });
            self.move_statements(text, edited);
            if let Some((at, len)) = carried
                && let Some(s) = self.statements.get(self.at(at))
                && (s.start, s.len) == (at, len)
            {
                self.stopped = Some(at);
            } else {
                self.restart();
            }
        }

        /// [`settle`](Self::settle) after an edit.
        fn move_statements(&mut self, text: &str, edited: Edited) {
            let Edited {
                start,
                old_end,
                new_end,
            } = edited;
            let Some(lines) = self.lines.as_mut() else {
                return;
            };
            // the places of the text before, which only its lines still know
            let touched = self
                .statements
                .partition_point(|s| s.start <= start)
                .saturating_sub(1);
            let (was_start, was_end) = {
                let s = &self.statements[touched];
                (s.start, s.end())
            };
            let first_row = lines.at(was_start).0;
            let place = |at: usize| {
                let (row, from) = lines.at(at);
                Point {
                    row: row - first_row,
                    column: at - from.max(was_start),
                }
            };
            let (old_place, end_place) = (place(old_end.min(was_end)), place(was_end));
            // an edit that reaches past its statement may have moved the next
            // one within lines that read the same
            let within = old_end < was_end || touched + 1 == self.statements.len();
            if !lines.edit(text, start, old_end, new_end) && within {
                // every statement stands where it did, moved with its text
                for s in &mut self.statements[touched + 1..] {
                    s.start = s.start + new_end - old_end;
                }
                let s = &mut self.statements[touched];
                s.len = s.len + new_end - old_end;
                s.edit(text, start, (old_end, old_place), new_end);
                return;
            }
            let mut was = std::mem::take(&mut self.statements).into_iter().peekable();
            let mut take = |at: usize| {
                while was.next_if(|s| s.start < at).is_some() {}
                was.next_if(|s| s.start == at)
            };
            let starts = lines.pieces();
            // what follows the edit starts where this one did: the edit put
            // text before it, and its tree is its own
            let pushed = old_end == was_start && starts.iter().any(|(at, _)| *at == new_end);
            self.statements = apart(starts, text.len(), |at, len, top| {
                let end = at + len;
                let kept = if end <= start {
                    take(at)
                } else if at >= new_end {
                    take(at - new_end + old_end)
                } else if at == was_start && !pushed {
                    take(at).map(|mut s| {
                        s.len = len;
                        // one edit says it when the statement ends in the text
                        // it ended in; else all that follows is another
                        if was_end >= old_end && end + old_end == was_end + new_end {
                            s.edit(text, start, (old_end, old_place), new_end);
                        } else {
                            s.edit(text, start, (was_end, end_place), end);
                        }
                        s
                    })
                } else {
                    None
                };
                match kept {
                    Some(s) if s.len == len => Statement {
                        start: at,
                        top,
                        ..s
                    },
                    _ => Statement::unread(at, len, top),
                }
            });
        }

        /// **Statement `i` parsed**: a short one whole, a long one within
        /// `budget` if one is given. Answers whether it is, or whether the
        /// parse stopped at its time, to be carried on by the next call for it.
        fn read(&mut self, text: &str, i: usize, budget: Option<Duration>) -> bool {
            let (start, end) = match self.statements.get(i) {
                Some(s) if !s.fresh => (s.start, s.end()),
                _ => return true,
            };
            let long = end - start > LONG;
            if long && self.stopped != Some(start) {
                self.restart();
            }
            let budget = budget.filter(|_| long);
            let parser = if long {
                self.long.as_mut()
            } else {
                self.parser.as_mut()
            };
            let Some(parser) = parser else {
                return true;
            };
            let started = Instant::now();
            let mut time = |_: &ParseState| match budget {
                Some(b) if started.elapsed() >= b => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            };
            let bytes = &text.as_bytes()[start..end];
            let mut read = |at: usize, _: Point| bytes.get(at..).unwrap_or_default();
            let options = ParseOptions::new().progress_callback(&mut time);
            let s = &mut self.statements[i];
            match parser.parse_with_options(&mut read, s.tree.as_ref(), Some(options)) {
                Some(tree) => {
                    (s.tree, s.fresh) = (Some(tree), true);
                    if long {
                        self.stopped = None;
                    }
                    true
                }
                None => {
                    self.stopped = Some(start);
                    false
                }
            }
        }

        /// **The trees of what is shown brought up to `text`**, within
        /// `budget` if one is given: answers whether they are, or whether a
        /// parse stopped at its time, to be carried on by the next call.
        pub fn parse(&mut self, text: &str, budget: Option<Duration>) -> bool {
            if self.parser.is_none() || self.shown.0 >= self.shown.1 {
                return true;
            }
            self.settle(text);
            let started = Instant::now();
            let left = || budget.map(|b| b.saturating_sub(started.elapsed()));
            // the one that stopped first, so each is carried on to its end
            let carried = self.carried();
            let mut read = false;
            for i in carried
                .into_iter()
                .chain(self.among(self.shown.0, self.shown.1))
            {
                if self.statements[i].fresh {
                    continue;
                }
                let left = left();
                if (read && left.is_some_and(|l| l.is_zero())) || !self.read(text, i, left) {
                    return false;
                }
                read = true;
            }
            true
        }

        /// The shown statement whose parse stopped; one no longer shown is
        /// given up.
        fn carried(&mut self) -> Option<usize> {
            let i = self.at(self.stopped?);
            if self.among(self.shown.0, self.shown.1).contains(&i) {
                return Some(i);
            }
            self.restart();
            None
        }

        /// **What each part of `text` from byte `from` to `to` is**: runs of
        /// one kind each, in order and apart, the bytes nothing names left
        /// out. A statement seen for the first time is parsed here; one an edit
        /// left behind answers by its tree as it stands, and a long one with
        /// none yet by its lines, for what is inside a string or a comment.
        pub fn spans(&mut self, text: &str, from: usize, to: usize) -> Vec<Span> {
            let to = to.min(text.len());
            self.shown = (from, to);
            let Some(h) = highlights(self.language).filter(|_| from < to) else {
                return Vec::new();
            };
            self.settle(text);
            self.carried();
            let mut out = Vec::new();
            for i in self.among(from, to) {
                let s = &self.statements[i];
                if s.tree.is_none() && (s.len <= LONG || self.stopped.is_none()) {
                    self.read(text, i, Some(FIRST));
                }
                let s = &self.statements[i];
                let (a, b) = (s.start.max(from), s.end().min(to));
                if s.tree.is_some() {
                    s.spans(h, self.language, text, (a, b), &mut out);
                } else if let Some(lines) = &self.lines {
                    out.extend(lines.inside(a, b).into_iter().map(|(start, end, string)| {
                        let kind = if string { Kind::String } else { Kind::Comment };
                        Span { start, end, kind }
                    }));
                }
            }
            out
        }

        /// Statement `i` with its tree, when that is of the text by now or
        /// after a moment's parse.
        fn fresh(&mut self, text: &str, i: usize) -> Option<(&Statement, &Tree)> {
            // what is parsed for the view is not given up for a question
            if self.stopped.is_none_or(|at| self.at(at) == i) {
                self.read(text, i, Some(ASKED));
            }
            let s = self.statements.get(i).filter(|s| s.fresh)?;
            Some((s, s.tree.as_ref()?))
        }

        /// **The bracket at byte `at`, by the tree**: the code's, with the
        /// one it pairs with, or a character of a string or a comment. None
        /// when the tree cannot say: there is none, or it is behind the text.
        ///
        /// A bracket pairs with the first of its closing kind among the
        /// nodes beside it, the nested pairs counted: a pair is the start
        /// and the end of one node's children.
        pub fn bracket(&mut self, text: &str, at: usize) -> Option<Bracket> {
            self.settle(text);
            let (s, tree) = self.fresh(text, self.at(at))?;
            let start = s.start;
            let found = bracket(tree, &text[start..s.end()], at - start)?;
            Some(match found {
                Bracket::Code(Some(other)) => Bracket::Code(Some(start + other)),
                other => other,
            })
        }

        /// **What stands at the top level around byte `at`**, as byte ranges:
        /// the statement there, and the comments beside it; with the bytes they
        /// are all of. None in a text with no language.
        pub fn top_level(&mut self, text: &str, at: usize) -> Option<TopLevel> {
            self.settle(text);
            let parser = self.parser.as_mut()?;
            let i = self
                .statements
                .partition_point(|s| s.start <= at)
                .saturating_sub(1);
            let first = i - self.statements[..=i].iter().rev().position(|s| s.top)?;
            let after = self.statements[first + 1..].iter().position(|s| s.top);
            let last = after.map_or(self.statements.len(), |n| first + 1 + n) - 1;
            let (start, end) = (self.statements[first].start, self.statements[last].end());
            let cut = if first < last {
                // one cut in its parts is read whole for this
                parser.parse(&text[start..end], None)
            } else {
                self.read(text, first, None);
                self.statements[first].tree.clone()
            };
            let tree = cut?;
            let root = tree.root_node();
            let mut cursor = root.walk();
            let nodes = root
                .children(&mut cursor)
                .map(|n| (start + n.start_byte(), start + n.end_byte()))
                .collect();
            Some((nodes, (start, end)))
        }

        /// **Whether byte `at` is inside a string or a comment**, by the
        /// tree; none when it cannot say. A place just after a string's
        /// closing quote is outside it.
        pub fn in_text(&mut self, text: &str, at: usize) -> Option<bool> {
            self.parser.as_ref()?;
            self.settle(text);
            let at = at.min(text.len());
            let (s, tree) = self.fresh(text, self.at(at))?;
            let at = at - s.start;
            let mut node = tree
                .root_node()
                .descendant_for_byte_range(at.saturating_sub(1), at);
            while let Some(n) = node {
                if is_text_node(n.kind()) && n.start_byte() < at && at < n.end_byte() {
                    return Some(true);
                }
                node = n.parent();
            }
            Some(false)
        }

        /// How many trees are kept: what was parsed of the text.
        #[cfg(test)]
        pub fn parsed(&self) -> usize {
            self.statements.iter().filter(|s| s.tree.is_some()).count()
        }
    }

    /// The statements that start at `starts` in a text of `len` bytes, each
    /// made of its start, its length and whether it is of the top level.
    fn apart(
        starts: Vec<(usize, bool)>,
        len: usize,
        mut make: impl FnMut(usize, usize, bool) -> Statement,
    ) -> Vec<Statement> {
        let ends = starts.iter().skip(1).map(|(at, _)| *at).chain([len]);
        starts
            .iter()
            .zip(ends)
            .map(|(&(start, top), end)| make(start, end - start, top))
            .collect()
    }

    impl Statement {
        /// The tree told that bytes `from..old_end` of the text it is of are
        /// `from..new_end` of `text`; `old_end` comes with its place in the
        /// statement.
        fn edit(&mut self, text: &str, from: usize, old_end: (usize, Point), new_end: usize) {
            self.fresh = false;
            let Some(tree) = self.tree.as_mut() else {
                return;
            };
            let start_position = point(&text[self.start..], from - self.start);
            tree.edit(&InputEdit {
                start_byte: from - self.start,
                old_end_byte: old_end.0 - self.start,
                new_end_byte: new_end - self.start,
                start_position,
                old_end_position: old_end.1,
                new_end_position: advance(start_position, &text[from..new_end]),
            });
        }

        /// What each part of bytes `from..to` of `text` is, by the tree as it
        /// stands, added to `out`.
        fn spans(
            &self,
            h: &Highlights,
            language: Language,
            text: &str,
            (from, to): (usize, usize),
            out: &mut Vec<Span>,
        ) {
            let Some(tree) = self.tree.as_ref() else {
                return;
            };
            let base = self.start;
            let text = &text[base..self.end()];
            let (from, to) = (from - base, to - base);
            let mut named = Vec::new();
            let mut cursor = QueryCursor::new();
            cursor.set_byte_range(from..to);
            let mut matches = cursor.matches(&h.query, tree.root_node(), text.as_bytes());
            while let Some(m) = matches.next() {
                for c in m.captures() {
                    let Some(mut kind) = h.kinds[c.index as usize] else {
                        continue;
                    };
                    let (a, b) = (c.node.start_byte(), c.node.end_byte());
                    // a tree behind the text may name a place an edit split
                    if Some(c.index) == h.keyword
                        && text.get(a..b).is_some_and(|w| control(language, w))
                    {
                        kind = Kind::Control;
                    }
                    named.push((a, b, m.pattern_index, kind));
                }
            }
            // outer before inner, and of one node the later pattern last:
            // what is painted last is what the bytes are. A regular
            // expression is one color whole, its slashes too, which the
            // grammar also names as operators.
            named.sort_by(|x, y| {
                (x.3 == Kind::Regexp)
                    .cmp(&(y.3 == Kind::Regexp))
                    .then(x.0.cmp(&y.0))
                    .then(y.1.cmp(&x.1))
                    .then(x.2.cmp(&y.2))
            });
            let mut by_byte = vec![None; to - from];
            for (a, b, _, kind) in named {
                let (a, b) = (a.max(from), b.min(to));
                if a < b {
                    by_byte[a - from..b - from].fill(Some(kind));
                }
            }
            let mut i = 0;
            while i < by_byte.len() {
                let kind = by_byte[i];
                let mut j = i + 1;
                while j < by_byte.len() && by_byte[j] == kind {
                    j += 1;
                }
                if let Some(kind) = kind {
                    out.push(Span {
                        start: base + from + i,
                        end: base + from + j,
                        kind,
                    });
                }
                i = j;
            }
        }
    }

    /// [`Syntax::bracket`] in one tree and its text.
    fn bracket(tree: &Tree, text: &str, at: usize) -> Option<Bracket> {
        let c = *text.as_bytes().get(at)?;
        let node = tree.root_node().descendant_for_byte_range(at, at + 1)?;
        if node.is_named() || node.start_byte() != at || node.end_byte() != at + 1 {
            return Some(Bracket::Text);
        }
        let (open, close, forward) = match c {
            b'(' => (b'(', b')', true),
            b'[' => (b'[', b']', true),
            b'{' => (b'{', b'}', true),
            b')' => (b'(', b')', false),
            b']' => (b'[', b']', false),
            b'}' => (b'{', b'}', false),
            _ => return Some(Bracket::Text),
        };
        let Some(parent) = node.parent() else {
            return Some(Bracket::Code(None));
        };
        let mut cursor = parent.walk();
        let children: Vec<_> = parent.children(&mut cursor).collect();
        let Some(i) = children.iter().position(|n| n.id() == node.id()) else {
            return Some(Bracket::Code(None));
        };
        let kind_of = |n: &tree_sitter::Node| {
            (!n.is_named() && !n.is_missing() && n.end_byte() == n.start_byte() + 1)
                .then(|| text.as_bytes()[n.start_byte()])
        };
        let (same, other) = if forward {
            (open, close)
        } else {
            (close, open)
        };
        let mut depth = 0usize;
        let mut step = |n: &tree_sitter::Node| -> Option<Option<usize>> {
            match kind_of(n) {
                Some(k) if k == same => depth += 1,
                Some(k) if k == other => {
                    if depth == 0 {
                        return Some(Some(n.start_byte()));
                    }
                    depth -= 1;
                }
                _ => {}
            }
            None
        };
        let found = if forward {
            children[i + 1..].iter().find_map(&mut step)
        } else {
            children[..i].iter().rev().find_map(&mut step)
        };
        Some(Bracket::Code(found.flatten()))
    }

    /// A copy holds the same trees, and a parser of its own.
    impl Clone for Syntax {
        fn clone(&self) -> Self {
            // a stopped parse is the parser's, so the copy starts its own
            Syntax {
                lines: self.lines.clone(),
                statements: self.statements.clone(),
                edited: self.edited,
                shown: self.shown,
                ..Syntax::new(self.language)
            }
        }
    }

    impl std::fmt::Debug for Syntax {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Syntax")
                .field("language", &self.language)
                .field("statements", &self.statements.len())
                .field("parsing", &self.parsing())
                .finish()
        }
    }
}

#[cfg(not(feature = "highlight"))]
mod tree {
    use super::{Bracket, Language, Span, TopLevel};

    /// Without the parser, a language and nothing more.
    #[derive(Clone, Debug)]
    pub struct Syntax {
        language: Language,
    }

    impl Syntax {
        pub fn new(language: Language) -> Syntax {
            Syntax { language }
        }

        pub fn language(&self) -> Language {
            self.language
        }

        pub fn reset(&mut self) {}

        pub fn parsing(&self) -> bool {
            false
        }

        pub fn edit(&mut self, _at: usize, _removed: usize, _inserted: usize) {}

        pub fn parse(&mut self, _text: &str, _budget: Option<std::time::Duration>) -> bool {
            true
        }

        pub fn spans(&mut self, _text: &str, _from: usize, _to: usize) -> Vec<Span> {
            Vec::new()
        }

        pub fn bracket(&mut self, _text: &str, _at: usize) -> Option<Bracket> {
            None
        }

        pub fn in_text(&mut self, _text: &str, _at: usize) -> Option<bool> {
            None
        }

        pub fn top_level(&mut self, _text: &str, _at: usize) -> Option<TopLevel> {
            None
        }
    }
}

pub use tree::Syntax;
