"""Editing: the subdomain of the GUI where a picture writes back.

Everything that turns a gesture into a change of the data, and the change back
into a picture. It is a subpackage rather than a module because it is seven
collaborators and four editors, and because the boundaries between them are the
whole design:

- `Application` -- the window set: the host, the widget-id space, the
  acknowledgement, the socket drain and the walk of the undo order. Everything
  true of a **session on screen** rather than of one structure, so several
  editors can share one -- and an editor handed none is an application of one.
- `Editor` -- the generic one. It edits **one structure** and imports nothing
  from the multitrack: it opens a window through its `View`, turns a gesture
  into a payload through its `Domain`, answers the host through its
  `Application`, and records in the `Editing` context the data owns.
- `View` -- the `GuiDef` of one structure, and the registry from widget id to
  what it shows. The only per-domain thing on the graphic side.
- `Domain` -- the data adapter: gesture -> payload, payload -> the client object,
  the label and the coalesce key. It does not know how an edit inverts (that is
  the crate's `history::Editable`) and it does not draw.
- `Echo` -- the acknowledgement protocol: the stamp, the version, the floor, the
  corrections and the reason. Entirely generic, and testable with no structure
  at all.
- `Marking` -- what the hand marked: `selected`, `select` and `unselect`, for
  the editors whose operations act on it. A capability an editor takes, not a
  level of the hierarchy, so the points editor has none of it.
- `Counting` -- the tempo and the meter: `set_tempo`, `remove_tempo`,
  `set_meter` and `remove_meter`, for the editors whose window counts beats.
- The editing context it records in is the document's
  (`clausters.document.Editing`): the history, the version, and the views to
  tell. An editor **asks for it and never builds one**, which is what makes two
  windows over one thing walk one undo order.
- `trace` -- the path said out loud, at five points: an event routed, an entry
  recorded, a step of the pile, a publish, an acknowledgement. Silent unless
  asked (`CLAUSTERS_EDIT_LOG=1`, or `watch()`), because what a window in front
  of a person does wrong is otherwise visible to nobody.
`edit(x)` is how a person calls it: one verb over the fundamental structures,
dispatching on what the structure is -- `AudioEditor` over a
`clausters.SoundFile` (the handler of the GUI host's audio editor),
`PointsEditor` over a curve (a
`clausters.defs.Bpf`, an `clausters.defs.Env` or a
`clausters.document.Automation`),
`NotesEditor` over a `clausters.seq.Timeline`. Each is `Editor` with its own
domain and view in it and nothing else, which is what the split was for. A
`clausters.document.Multitrack` or a saved `clausters.document.DocumentFile` is
the GUI host's multitrack application, and `MultitrackEditor` its handler, as
`AudioEditor` is the audio editor's.
A running `clausters.defs.Node` is the one structure that is not a document:
`NodeEditor` opens its def's controls in a window the shared core generates
and the host binds to the node, with no history (`controls`).

`View` here is **not** `clausters.gui.guidef.View`, and only this one is reached
as `clausters.gui.editing.View`: the guidef one is a tree you can open, this one
is the picture of a structure plus the registry that resolves an event back to
it. `clausters.gui` goes on exporting the guidef `View`, so nothing a script
writes changes.
"""

from .application import BASE_ID, Application
from .audio import AudioEditor, AudioTransport, reads_in_place
from .domain import Domain
from .echo import Echo
from .controls import NodeEditor
from .counting import Counting
from .edit import AppWindow, app_windows, edit, open_app
from .multitrack_file import MultitrackFile
from .multitrack_view import MultitrackView, TakeLaneView, TrackView
from .editor import Editor, not_an_edit
from .events import NotesEditor
from .hosted import HostedEditor, HostedTransport
from .marking import Marking
from .multitrack import MultitrackEditor, MultitrackTransport
from .points import PointsDomain, PointsEditor, PointsView
from .samples import MEASURES, measures
from .score import ScoreEditor
from .trace import watch
from .view import View

__all__ = [
    "MultitrackFile",
    "MultitrackView",
    "TakeLaneView",
    "TrackView",
    "AudioEditor",
    "AudioTransport",
    "Application",
    "BASE_ID",
    "Counting",
    "Domain",
    "Echo",
    "Editor",
    "HostedEditor",
    "HostedTransport",
    "MEASURES",
    "Marking",
    "NodeEditor",
    "NotesEditor",
    "MultitrackEditor",
    "MultitrackTransport",
    "PointsDomain",
    "PointsEditor",
    "PointsView",
    "ScoreEditor",
    "View",
    "edit",
    "open_app",
    "app_windows",
    "AppWindow",
    "not_an_edit",
    "watch",
    "measures",
    "reads_in_place",
]
