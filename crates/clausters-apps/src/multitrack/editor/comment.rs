//! **What is written about a track**, in the inspector: a text of as many
//! lines as it takes ([`Track::comment`]), of the one track held, by its
//! header or by its boxes. With none held, or several, the field is empty
//! and takes nothing, since a text is of one track.
//!
//! The field reports what it holds at every character, and each is written
//! where it is: a run of them is one entry of the history until the field is
//! left, another track is held or something else is edited, as the values of
//! a parameter are ([`crate::parameters::Gestures`]).

use super::*;
use clausters_document::multitrack::{Track, picture};
use clausters_document::{MultitrackIntent, NodeId};

/// The verb that writes about a track.
pub const COMMENT_TRACK_VERB: &str = "comment_track";

/// What the field is numbered by.
pub(super) const FIELD: &str = "track:comment";
/// How tall the field stands, in logical pixels: some six lines, and it
/// scrolls past them.
const HEIGHT: f64 = 96.0;

impl MultitrackEditor {
    /// **The one track held**, or the group held with only what it holds, as
    /// a press on its header holds it.
    fn commented(&self) -> Option<NodeId> {
        let held = self.held_tracks();
        let multitrack = self.multitrack();
        held.iter().copied().find(|&one| {
            let inside = clausters_document::multitrack::routing::descendants(&multitrack, one);
            held.iter().all(|t| *t == one || inside.contains(t))
        })
    }

    /// What the field shows, by its id.
    pub(super) fn comment_props(&self) -> Option<(i32, Map<String, Value>)> {
        let id = *self.dialogs.ids.get(FIELD)?;
        let held = self.commented();
        let multitrack = self.multitrack();
        let track: Option<&Track> = held.and_then(|id| multitrack.track(id));
        let label = track.map_or("Comment".into(), |t| {
            format!("Comment: {}", picture::label(t))
        });
        let text = track.and_then(|t| t.comment.as_deref()).unwrap_or_default();
        let hint = if track.is_some() {
            ""
        } else {
            "Hold one track"
        };
        let props = json!({"label": label, "value": text, "placeholder": hint,
                           "enabled": track.is_some()});
        Some((id, props.as_object()?.clone()))
    }

    /// The field, for the inspector's part of the track.
    pub(super) fn comment_field(&self) -> Vec<Value> {
        let field = self.comment_props().map(|(id, mut props)| {
            props.insert("type".into(), json!("text"));
            props.insert("id".into(), json!(id));
            props.insert("multiline".into(), json!(true));
            props.insert("h".into(), json!(HEIGHT));
            Value::Object(props)
        });
        field.into_iter().collect()
    }

    /// **The field is of another track from here on**, or of none.
    pub(super) fn comment_follows(&mut self) -> Vec<Correction> {
        self.comment_left();
        let shown = self.inspector_panel && self.has_document();
        let props = self.comment_props().filter(|_| shown);
        crate::parameters::stated_apart(props)
    }

    /// The run of characters typed is over: the next one is another entry.
    pub(super) fn comment_left(&mut self) {
        if let Some(id) = self.dialogs.ids.get(FIELD) {
            self.gestures.close(*id);
        }
    }

    /// **The field spoke**: `None` for a widget that is not it.
    pub(super) fn comment_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        if self.dialogs.name(widget)? != FIELD {
            return None;
        }
        let Some(text) = crate::turn::typed(tag, values) else {
            self.comment_left();
            return Some((None, Vec::new()));
        };
        let Some(track) = self.commented() else {
            return Some((None, Vec::new()));
        };
        let id = i32::try_from(widget).ok()?;
        let payload = commented_on(track, text);
        let (reason, mut corrections) =
            self.run(id, vec![payload], LABEL.into(), Drawn::Owner, None, out);
        // it holds what was typed, and may hold more by now
        if reason.is_none() {
            corrections.retain(|c| c.widget != widget);
        }
        Some((reason, corrections))
    }

    /// **`comment` written about `track`**, an empty one for none. One edit.
    pub(super) fn comment_track(
        &mut self,
        track: NodeId,
        comment: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        self.edited(vec![commented_on(track, comment)], LABEL.into(), out)
    }
}

/// What the history calls it.
const LABEL: &str = "comment on a track";

/// The edit that writes `comment` about `track`.
fn commented_on(track: NodeId, comment: &str) -> Value {
    let comment = Some(comment.to_string()).filter(|text| !text.is_empty());
    serde_json::to_value(MultitrackIntent::SetComment { track, comment }).unwrap_or_default()
}
