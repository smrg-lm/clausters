//! Multitrack calls decoded once at the application's boundary.
use serde::Deserialize;
use serde_json::Value;

use crate::turn::Event;
use clausters_document::multitrack::{edit::MultitrackIntent, handle::Request};

pub(super) struct Action {
    pub kind: Kind,
    // Missing keeps the current destination; explicit null is read-only.
    pub save_to: Option<Option<String>>,
}

impl Action {
    pub fn allows_empty(&self) -> bool {
        match &self.kind {
            Kind::Open { .. } | Kind::NewFile | Kind::Close | Kind::Closed | Kind::Sound => true,
            Kind::Verb { call } => call.allows_empty(),
            Kind::Event(event) => {
                let tag = event.args.get(3).and_then(Value::as_str);
                // a menu's pick names the verb after its tag
                let verb = if tag == Some(crate::turn::MENU) {
                    event.args.get(4).and_then(Value::as_str)
                } else {
                    tag
                };
                event.addr == "/gui_closed"
                    || matches!(verb, Some("close" | "new_file" | "open_file"))
            }
            _ => false,
        }
    }

    pub fn read(value: &Value) -> Result<Self, String> {
        let mut kind = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if let Kind::Open { snapshot, .. } = &mut kind {
            // Decode maps with numeric newtype keys through serde_json's
            // map-key reader, before internally tagged enum buffering.
            *snapshot = value
                .get("snapshot")
                .map(|snapshot| serde_json::from_value(snapshot.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            kind,
            save_to: value
                .get("saveTo")
                .map(|path| path.as_str().map(str::to_string)),
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub(super) enum Kind {
    Open {
        path: Option<String>,
        #[serde(skip)]
        snapshot: Option<Box<crate::multitrack::operations::Snapshot>>,
    },
    NewFile,
    CloseFile,
    Sound,
    Save {
        path: Option<String>,
    },
    Event(Event),
    /// Files brought in: a client's `import_audio` and `import_midi`.
    Import(crate::multitrack::import::Request),
    /// The multitrack's own sources placed: a client's `place`.
    Place(crate::multitrack::editor::Placing),
    /// A source's statistics measured: a client's `analyze`.
    Analyze {
        source: u64,
    },
    Verb {
        call: crate::multitrack::calls::Call,
    },
    Handle(Handle),
    Play {
        range: Option<[f64; 2]>,
        #[serde(default)]
        looping: bool,
    },
    Pause,
    Stop {
        #[serde(default)]
        mark: f64,
    },
    Locate {
        #[serde(default)]
        at: f64,
    },
    Playing,
    Undo,
    Redo,
    Close,
    Closed,
    /// A render, a freeze, an offline process and their undoing, by their
    /// own verbs: a client's `render`, `freeze`, `process`...
    #[serde(untagged)]
    Render(crate::multitrack::rendering::Asked),
}

#[derive(Deserialize)]
#[serde(try_from = "RawHandle")]
pub(super) struct Handle {
    pub call: HandleCall,
    pub label: String,
    pub record: bool,
    /// A lookup asked **whole** (`"whole": true`), answered with every
    /// field whose default is a value written out, as the handle answers
    /// one in the client's own process.
    pub whole: bool,
}

pub(super) enum HandleCall {
    Record(Vec<RecordLeg>),
    Request(Request),
}

#[derive(Deserialize)]
pub(super) struct RecordLeg {
    pub forward: MultitrackIntent,
    pub backward: MultitrackIntent,
}

#[derive(Deserialize)]
struct RawHandle {
    call: Value,
    #[serde(default = "edit_label")]
    pub label: String,
    #[serde(default = "yes")]
    pub record: bool,
}

fn edit_label() -> String {
    "edit".into()
}
fn yes() -> bool {
    true
}

impl TryFrom<RawHandle> for Handle {
    type Error = String;

    fn try_from(raw: RawHandle) -> Result<Self, Self::Error> {
        let whole = raw.call.get("whole").and_then(Value::as_bool) == Some(true);
        let call = if raw.call["verb"] == "record" {
            HandleCall::Record(
                serde_json::from_value(raw.call["legs"].clone()).map_err(|e| e.to_string())?,
            )
        } else {
            HandleCall::Request(serde_json::from_value(raw.call).map_err(|e| e.to_string())?)
        };
        Ok(Self {
            call,
            label: raw.label,
            record: raw.record,
            whole,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_omitted_save_destination_does_not_mean_read_only() {
        assert_eq!(Action::read(&json!({"verb":"open"})).unwrap().save_to, None);
        assert_eq!(
            Action::read(&json!({"verb":"open", "saveTo":null}))
                .unwrap()
                .save_to,
            Some(None)
        );
        assert_eq!(
            Action::read(&json!({"verb":"open", "saveTo":"session.json"}))
                .unwrap()
                .save_to,
            Some(Some("session.json".into()))
        );
    }

    /// **What the application asks of a pass that ended on its own** is
    /// every member's `playing`, with the window to tell: a multitrack reads
    /// it as its own.
    #[test]
    fn a_pass_ended_on_its_own_is_asked_as_any_member_s_playing() {
        let action = Action::read(&json!({"verb": "playing", "window": true})).unwrap();
        assert!(matches!(action.kind, Kind::Playing));
    }
}
