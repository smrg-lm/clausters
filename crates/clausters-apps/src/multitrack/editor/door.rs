//! **The editor over JSON**: the one it is built from and the one verb call
//! both clients bind.

use super::*;

/// What [`call_json`] builds an editor from: the multitrack, its axis and its
/// sources, the window's chrome, and the version its history is at.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct New {
    #[serde(default)]
    multitrack: Value,
    #[serde(default)]
    empty: bool,
    #[serde(default)]
    rate: f64,
    #[serde(default)]
    version: i64,
    #[serde(default)]
    link: Option<i64>,
    #[serde(default)]
    transport: Value,
    #[serde(default)]
    title: String,
    #[serde(default)]
    w: i64,
    #[serde(default)]
    h: i64,
    /// `false` for a window with no menu bar and no tools ([`Window::bare`]).
    #[serde(default = "yes")]
    chrome: bool,
    /// The window's working folder ([`MultitrackEditor::workspace`]).
    #[serde(default)]
    workspace: Option<String>,
    /// The project its host is in ([`MultitrackEditor::project`]).
    #[serde(default)]
    project: Option<String>,
}

fn yes() -> bool {
    true
}

/// An editor built from a JSON request, or `None` for one that names no multitrack.
pub fn new_json(request: &str) -> Option<MultitrackEditor> {
    let parsed: New = serde_json::from_str(request).ok()?;
    let multitrack = if parsed.empty {
        Multitrack::new()
    } else {
        serde_json::from_value(parsed.multitrack.clone()).ok()?
    };
    Some(built(crate::multitrack::shared(multitrack), parsed))
}

fn built(multitrack: crate::multitrack::Shared, request: New) -> MultitrackEditor {
    let mut editor = MultitrackEditor::over(multitrack, request.rate, request.version);
    let transport = match request.transport {
        Value::Bool(true) => Transport::Unnumbered,
        Value::Object(_) => serde_json::from_value::<TransportIds>(request.transport)
            .map_or(Transport::Unnumbered, Transport::Numbered),
        _ => Transport::Absent,
    };
    editor.chrome(
        request.link,
        transport,
        &request.title,
        (request.w, request.h),
    );
    editor.document_open = !request.empty;
    editor.displayed_document = (!request.empty).then_some(0);
    editor.set_bare(!request.chrome);
    editor.workspace = request.workspace.filter(|w| !w.is_empty());
    editor.project = request.project.filter(|p| !p.is_empty());
    editor
}

/// **One verb of an editor, over JSON** -- the door both clients bind.
///
/// One door rather than one per verb because the verbs are the application's
/// surface, and a door per verb would be each binding restating it. `request`
/// names the `verb` and carries its arguments:
///
/// - `sync` -- `multitrack`, `sources`, `meters`, `cursor` (beats or `null`),
///   `window`, `controls` (the transport row's ids), `closeForm` (the close
///   form's: `stack`, `dialog`, `save`, `discard`, `cancel`), `asks` (whether
///   the window asks before a close loses work), `grid` (beats, `0` for
///   none), `autoFade` (milliseconds a new multitrack's boxes fade over, `0`
///   for none), `recordingPiece` (seconds, how long each piece of a take drawn
///   while it is recorded is), `snap` (the snap-to-grid switch): the state a caller holds,
///   handed over before the verbs that read it.
/// - `grid`, answered `{"grid": beats, "snap": bool, "relative": bool}`: the grid a
///   box lands on, whether a hand snaps to it, and whether a box moves by
///   whole steps of it.
/// - `policies`, answered `{"ripple", "overlap", "follows", "paste"}`: the policies
///   the window passes to every verb, its overlap as the verbs read it.
/// - `rewind`, `toggle`, `stop` -- `version`: the transport row's verbs, as a
///   script calls them, each an [`Outcome`].
/// - `clock` -- `position` (beats): `{"text"}`, what the clock reads.
/// - `window` -- `widget`, `ruler`: the window, as a GuiDef.
/// - `setWindow` -- `window` (an id or `null`).
/// - `props` -- `widget`.
/// - `notes` -- `{"placed": [...]}`, what the boxes over bound sequences play
///   ([`MultitrackEditor::placed_notes`]).
/// - `event` -- `addr`, `args`, `version`: an [`Outcome`].
/// - `apply` -- `payload`: an [`Applied`].
/// - `resync`, `settle`, `announce` -- `version`: an [`Answer`].
/// - `span` -- `span`: `[start, end]` in seconds, or `null`: the time range
///   the space bar plays and the multitrack draws, as a sweep leaves it. `{}`.
/// - `acknowledge` -- `seq`, `version`, `reason`: an [`Answer`].
///
/// An unknown verb answers `{}`.
pub fn call_json(editor: &mut MultitrackEditor, request: &str) -> String {
    let Ok(request) = serde_json::from_str::<Value>(request) else {
        return "{}".into();
    };
    call_value(editor, &request).to_string()
}

/// Execute a decoded editor call using the same verbs as [`call_json`].
pub fn call_value(editor: &mut MultitrackEditor, request: &Value) -> Value {
    let call = crate::multitrack::calls::Call::read(request);
    call.execute(
        editor,
        request.get("version").and_then(Value::as_i64).unwrap_or(0),
    )
}
