//! **The notation mode**: a sequence edited as the page it reads as, or as the
//! events it holds.
//!
//! It is the window's choice, over every sequence but one written for MIDI,
//! and turning it on or off changes nothing in the sequence. A sequence that
//! stands as its page is written ([`EventSequence::stands_written`]) is edited
//! itself; any other is read into its page ([`EventSequence::notated`]), the
//! gesture is read against that, and what it changed there is written back to
//! the sequence ([`EventSequence::page_edited`]), whose times and levels as
//! played stay wherever the edit touched none.
//!
//! **What a page needs and the sequence does not say is asked once**, when the
//! mode is turned on, and kept in the sequence as one edit.

use super::*;
use std::ops::Deref;

/// Why notes are not recorded in the notation mode.
pub(super) const NOT_RECORDED: &str =
    "notes are recorded as they are played: turn the notation mode off to record";

/// The verb that turns the mode on and off.
pub const NOTATION_MODE: &str = "notation_mode";

/// How many pages are kept read: the one shown, and the one a gesture under
/// way began on.
const KEPT: usize = 2;

/// **The sequence as the roll shows it**: itself, held, or the page it reads
/// as.
pub(super) enum Shown<'a> {
    Itself(std::sync::MutexGuard<'a, EventSequence>),
    Page(Arc<EventSequence>),
}

impl Deref for Shown<'_> {
    type Target = EventSequence;

    fn deref(&self) -> &EventSequence {
        match self {
            Shown::Itself(held) => held,
            Shown::Page(page) => page,
        }
    }
}

/// The pages read last, each with the sequence it is of, the newest first.
pub(super) type Pages = std::cell::RefCell<Vec<(EventSequence, Arc<EventSequence>)>>;

/// **What the verb is asked with**: whether the mode is on, and what is
/// stated of the page.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Asked {
    on: Option<bool>,
    #[serde(flatten)]
    said: dialogs::Stated,
}

impl NotesEditor {
    /// The mode the roll edits `held` in: the window's choice, the one the
    /// sequence opens in until there is one, and never notation over MIDI.
    pub(super) fn mode_over(&self, held: &EventSequence) -> Mode {
        match (held.format(), self.notation) {
            (events::Format::Midi(_), _) | (_, Some(false)) => Mode::Events,
            (_, Some(true)) => Mode::Notation,
            (_, None) => Mode::of(held),
        }
    }

    /// Whether the roll is in notation mode.
    pub(super) fn notation(&self) -> bool {
        self.mode_over(&self.held()) == Mode::Notation
    }

    /// The sequence as the roll shows it, which a gesture is read against.
    pub(super) fn shown(&self) -> Shown<'_> {
        let held = self.held();
        match self.page_over(&held) {
            Some(page) => Shown::Page(page),
            None => Shown::Itself(held),
        }
    }

    /// **The page `held` is shown as**, where that is not `held` itself.
    pub(super) fn page_over(&self, held: &EventSequence) -> Option<Arc<EventSequence>> {
        if self.mode_over(held) != Mode::Notation || held.stands_written() {
            return None;
        }
        let mut pages = self.pages.borrow_mut();
        if let Some(at) = pages.iter().position(|(of, _)| of == held) {
            pages[..=at].rotate_right(1);
            return Some(Arc::clone(&pages[0].1));
        }
        let page = Arc::new(held.notated(None, None, None).ok()?);
        pages.truncate(KEPT - 1);
        pages.insert(0, (held.clone(), Arc::clone(&page)));
        Some(page)
    }

    /// **What `intent` makes of `start`**, read against the `page` it is shown
    /// as, if it is shown as one.
    pub(super) fn made(
        start: &EventSequence,
        page: Option<&EventSequence>,
        intent: EventsIntent,
    ) -> Result<EventSequence, String> {
        match page.filter(|page| !beside_the_page(&intent, start, page)) {
            Some(page) => {
                let mut after = page.clone();
                after.edit(intent)?;
                start.page_edited(page, &after)
            }
            None => {
                let mut left = start.clone();
                left.edit(intent)?;
                Ok(left)
            }
        }
    }

    /// Why the notation mode is not there over `held`, if it is not.
    pub(super) fn no_notation(&self, held: &EventSequence) -> Option<&'static str> {
        matches!(held.format(), events::Format::Midi(_)).then_some(roll::MIDI_HAS_NO_PAGE)
    }

    /// **The mode turned on or off**: the other of what it is where `values`
    /// say neither. Turned on by a menu it asks for what the page needs and
    /// the sequence does not say; by a script, it takes what it is told and
    /// reads what is left itself. The refusal, if any.
    pub(super) fn notation_verb(
        &mut self,
        values: &[Value],
        out: &mut Outcome,
        shown: &mut Vec<Correction>,
    ) -> Option<String> {
        let asked: Option<Asked> = crate::turn::verb_args(values);
        let on = (asked.as_ref().and_then(|asked| asked.on)).unwrap_or(!self.notation());
        if !on {
            self.notation = Some(false);
            out.restructure = true;
            return None;
        }
        let held = self.held().clone();
        if let Some(why) = self.no_notation(&held) {
            return Some(why.into());
        }
        if self.is_recording() {
            return Some(NOT_RECORDED.into());
        }
        let page = match held.notated(None, None, None) {
            Ok(page) => page,
            Err(why) => return Some(why),
        };
        let Some(asked) = asked else {
            if self.dialogs.numbered(dialogs::forms()) && dialogs::asks(&held) {
                let fields = dialogs::notation_of(&held, &page);
                shown.extend(forms::corrections(
                    self.dialogs.open(dialogs::Form::Notation, fields),
                ));
                return None;
            }
            return self.turn_on(&dialogs::Stated::default(), out);
        };
        self.turn_on(&asked.said, out)
    }

    /// The mode turned on, with what is `said` of the page kept in the
    /// sequence as one edit. The refusal, if any.
    pub(super) fn turn_on(&mut self, said: &dialogs::Stated, out: &mut Outcome) -> Option<String> {
        let held = self.held().clone();
        let stated = match said.over(&held) {
            Ok(stated) => stated,
            Err(why) => return Some(why),
        };
        // read before it is kept: what makes no page is refused
        if let Err(why) = stated.notated(None, None, None) {
            return Some(why);
        }
        // it is said of the sequence, and not of the page it is shown as
        let was = self.notation.replace(false);
        let intent = events::amend::between(&held, &stated).0;
        if !intent.changes_nothing()
            && let Some(why) = self.record(intent, "say how the page is written", out)
        {
            self.notation = was;
            return Some(why);
        }
        self.notation = Some(true);
        self.armed = false;
        out.restructure = true;
        None
    }
}

/// **Whether `intent` is of what the page and the sequence share**, and is
/// made on the sequence as it is: its tempo, its meters, its markers, its
/// parts, how it is read, and a curve the two hold alike.
fn beside_the_page(intent: &EventsIntent, start: &EventSequence, page: &EventSequence) -> bool {
    let alike = |id: u64| {
        let curves = |of: &EventSequence| of.get(id).map(|event| event.automation.clone());
        curves(start) == curves(page)
    };
    match intent {
        EventsIntent::Tempo { .. }
        | EventsIntent::Markers { .. }
        | EventsIntent::SetMeters { .. }
        | EventsIntent::SetParts { .. }
        | EventsIntent::SetReading { .. } => true,
        EventsIntent::Automation { .. } | EventsIntent::RemoveAutomation { .. } => {
            start.automation == page.automation
        }
        EventsIntent::EventAutomation { id, .. }
        | EventsIntent::RemoveEventAutomation { id, .. } => alike(*id),
        _ => false,
    }
}
