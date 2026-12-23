//! **A marker's or a section's card, put up over its ruler's window**: the
//! form [`clausters_apps::ruler::card`] says, shown as a popover where the
//! gesture that asked for it was -- a double click on the marker or the
//! section, or its menu's entry.
//!
//! A marker and a section are the ruler's, so the host is the hand's owner
//! of them, as it is of a Ctrl+click that adds one or a drag that moves one:
//! the card is the host's own dialog, put in the window's tree as the
//! preferences are, no client's, and freed as it closes. Nothing changes
//! until it is accepted; then the ruler's list is written and reported to
//! its owner through the one report every hand on the ruler makes
//! (`"markers"`, `"spans"`). What it edits is found again by what it was, so
//! a list a script changed under it is never written over the wrong one.

use std::collections::BTreeMap;

use clausters_apps::forms::{Dialogs, Said};
use clausters_apps::ruler::card::{self, Card};
use clausters_core::wire::osc::{OscMessage, OscType};
use serde_json::Value;

use super::guidef::GuiNode;
use super::status::Line;
use super::widget::{Marker, Span};
use super::{Host, HostEffect, diag};

/// What a card edits, as it was when it opened.
#[derive(Debug, Clone)]
enum Was {
    Marker(Marker),
    Span(Span),
}

/// **A card that is up**: the window it is over, the ruler whose marker or
/// section it edits, what that was, and the form.
#[derive(Debug)]
pub(crate) struct Up {
    window: i32,
    ruler: i32,
    was: Was,
    /// What its fields opened holding: a time not changed is kept.
    opened: BTreeMap<String, String>,
    /// The ids it was numbered with: the first, and how many.
    block: (i32, usize),
    dialogs: Dialogs<Card>,
}

impl Up {
    /// The card's dialog.
    fn id(&self) -> Option<i32> {
        let card = self.dialogs.up()?.form;
        self.dialogs
            .ids
            .get(clausters_apps::forms::Spec::prefix(card))
            .copied()
    }
}

/// The dialog of `up`, as a node of the tree.
fn node_of(up: &Up) -> Option<GuiNode> {
    serde_json::from_value(card::node(&up.dialogs))
        .map_err(|e| diag::warn!("a ruler's card: {e}"))
        .ok()
}

impl Host {
    /// **Opens the card of marker `index` of ruler `ruler`** in window
    /// `window` -- or of its section `index`, with `span` -- where the last
    /// press in the window was. Nothing happens under another dialog, nor for
    /// a marker or a section the ruler does not hold.
    pub(crate) fn open_ruler_card(&mut self, window: i32, ruler: i32, span: bool, index: usize) {
        if self.dialog(window).is_some() {
            return;
        }
        let Some(editor) = self
            .window_def(window)
            .and_then(|t| t.find(ruler))
            .and_then(|w| w.kind.editor())
        else {
            return;
        };
        let rate = editor.sample_rate.max(1.0);
        let (form, was, values) = if span {
            let Some(s) = editor.spans.as_ref().and_then(|s| s.get(index)) else {
                return;
            };
            let values = card::section(&s.label, s.start / rate, s.end / rate);
            (Card::Section, Was::Span(s.clone()), values)
        } else {
            let Some(m) = editor.marks().get(index) else {
                return;
            };
            let values = card::marker(&m.label, m.time / rate, m.color.as_deref());
            (Card::Marker, Was::Marker(m.clone()), values)
        };
        let width = card::widgets(form);
        let Some(base) = self
            .widget_ids
            .alloc_block(width)
            .and_then(|id| i32::try_from(id).ok())
        else {
            return diag::warn!("a ruler's card: the host's widget ids are spent");
        };
        let (dialogs, _) = card::opened(form, ruler, base, values.clone());
        let up = Up {
            window,
            ruler,
            was,
            opened: values,
            block: (base, width),
            dialogs,
        };
        let mut effects = Vec::new();
        if node_of(&up).is_some_and(|node| self.put_over(window, &node, &mut effects)) {
            self.ruler_cards.push(up);
        } else {
            // not put up: its ids go back at once
            for k in 0..width {
                if let Ok(k) = i64::try_from(k) {
                    self.widget_ids.free(i64::from(base) + k);
                }
            }
        }
        self.pending_effects.extend(effects);
    }

    /// **A window defined again under a card keeps it up**: its owner's tree
    /// does not name it.
    pub(super) fn keep_ruler_cards_up(&self, window: i32, node: &mut GuiNode) {
        for up in self.ruler_cards.iter().filter(|up| up.window == window) {
            if let Some(dialog) = node_of(up) {
                node.children.push(dialog);
            }
        }
    }

    /// **An event of a card's own widgets**, which no owner hears: `true`
    /// when it was one. A field keeps what is typed in it; `OK` gives the
    /// marker or the section what the card says, and the card goes, as it
    /// does on `Cancel`, Escape or a press off it.
    pub(super) fn ruler_card_event(&mut self, message: &OscMessage) -> bool {
        let Some(OscType::Int(widget)) = message.args.first() else {
            return false;
        };
        // what a form reads, as an application's turn reads it: the tag a
        // word, or a number written as one (a choice's index), and what
        // follows it
        let atoms: Vec<Value> = message
            .args
            .get(3..)
            .unwrap_or(&[])
            .iter()
            .map(super::document::atom)
            .collect();
        let tag = atoms
            .first()
            .map(clausters_editing::intake::text)
            .unwrap_or_default();
        let values = atoms.get(1..).unwrap_or(&[]);
        let Some(k) = self
            .ruler_cards
            .iter()
            .position(|up| up.dialogs.ids.values().any(|id| *id == *widget))
        else {
            return false;
        };
        let up = &mut self.ruler_cards[k];
        let Some(name) = up.dialogs.name(i64::from(*widget)).map(str::to_string) else {
            return true;
        };
        let said = up.dialogs.read(&name, &tag, values);
        let mut effects = Vec::new();
        match said {
            // what is refused stays on its card, to be put right
            Some(Said::Accept) => match self.give_ruler_card(k, &mut effects) {
                Ok(()) => self.close_ruler_card(k, &mut effects),
                Err(why) => {
                    let (window, ruler) = (self.ruler_cards[k].window, self.ruler_cards[k].ruler);
                    self.say(window, Line::of_reason(Some(ruler), why));
                    effects.push(HostEffect::Redraw(window));
                }
            },
            Some(Said::Cancel) => self.close_ruler_card(k, &mut effects),
            Some(Said::Field(..) | Said::Apart) | None => {}
        }
        self.pending_effects.extend(effects);
        true
    }

    /// Card `k` freed; its ids are given back as it is forgotten.
    fn close_ruler_card(&mut self, k: usize, effects: &mut Vec<HostEffect>) {
        if let Some(id) = self.ruler_cards[k].id() {
            self.free_own(id, effects);
        }
    }

    /// **Gives the marker or the section card `k` edits what the card
    /// says**, and reports the ruler's list when it changed: the one report
    /// every hand on the ruler makes. An error is why it is not given.
    fn give_ruler_card(
        &mut self,
        k: usize,
        effects: &mut Vec<HostEffect>,
    ) -> Result<(), &'static str> {
        let up = &self.ruler_cards[k];
        let (window, ruler, was) = (up.window, up.ruler, up.was.clone());
        let Some(open) = up.dialogs.up().cloned() else {
            return Ok(());
        };
        let opened = up.opened.clone();
        let Some(editor) = self.editor_mut(window, ruler) else {
            return Ok(());
        };
        let rate = editor.sample_rate.max(1.0);
        // a time changed on the card, in the axis' units
        let at = |secs: Option<f64>, held: f64| secs.map_or(held, |s| (s * rate).round());
        let report = match was {
            Was::Marker(was) => {
                let mut markers = editor.marks().to_vec();
                let Some(i) = markers.iter().position(|m| *m == was) else {
                    return Ok(());
                };
                let (label, time, color) = card::marker_said(&open, &opened);
                let now = Marker {
                    time: at(time, was.time),
                    label,
                    color,
                };
                if now == was {
                    return Ok(());
                }
                markers[i] = now;
                markers.sort_by(|a, b| a.time.total_cmp(&b.time));
                let report = super::markers::report(&markers);
                editor.markers = Some(markers);
                report
            }
            Was::Span(was) => {
                let mut spans = editor.spans.clone().unwrap_or_default();
                let Some(i) = spans.iter().position(|s| *s == was) else {
                    return Ok(());
                };
                let (label, start, end) =
                    card::section_said(&open, &opened, (was.start / rate, was.end / rate))?;
                let now = Span {
                    start: at(start, was.start),
                    end: at(end, was.end),
                    label,
                    color: was.color.clone(),
                };
                if now == was {
                    return Ok(());
                }
                spans[i] = now;
                let report = super::markers::spans_report(&spans);
                editor.spans = Some(spans);
                report
            }
        };
        self.report(window, ruler, report, effects);
        effects.push(HostEffect::Redraw(window));
        Ok(())
    }

    /// The ruler `ruler` of window `window`, to write.
    fn editor_mut(&mut self, window: i32, ruler: i32) -> Option<&mut super::widget::EditorProps> {
        self.window_def_mut(window)?
            .find_mut(ruler)?
            .kind
            .editor_mut()
    }

    /// The cards whose dialog is gone, forgotten, and their ids given back.
    pub(super) fn ruler_cards_forget_gone(&mut self) {
        let gone: Vec<Up> = {
            let registry = &self.registry;
            self.ruler_cards
                .extract_if(.., |up| up.id().is_none_or(|id| !registry.contains(id)))
                .collect()
        };
        for up in gone {
            let (base, width) = up.block;
            for k in (0..width).filter_map(|k| i64::try_from(k).ok()) {
                self.widget_ids.free(i64::from(base) + k);
            }
        }
    }
}

/// **The card up over window `window`**, for a test: what its fields hold,
/// and its widgets' ids by name (`marker:name`, `marker:ok`...).
#[cfg(test)]
pub(crate) fn card_of(
    host: &Host,
    window: i32,
) -> Option<(BTreeMap<String, String>, BTreeMap<String, i32>)> {
    let up = host.ruler_cards.iter().find(|up| up.window == window)?;
    Some((up.dialogs.up()?.values.clone(), up.dialogs.ids.clone()))
}
