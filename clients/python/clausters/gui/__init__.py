"""Clausters GUI client: build GuiDefs and drive the ``clausters-gui`` host.

The GUI host is a second peer in the Clausters system -- a *GUI server* for the
language clients and itself a *client of the audio server* -- driven over the
same OSC encoding the audio server uses, with the ``/gui_*`` vocabulary. This
submodule is the Python side of that protocol: `clausters.gui.guidef` composes a
widget tree as JSON (the GUI analogue of a ``SynthDef``), and
`clausters.gui.host.GuiHost` sends it and reads widgets back.

The windowed host opens an OS window per ``window``-rooted GuiDef and renders
containers, the standard controls, the heavy editor-grade ``waveform`` and
``spectrogram`` views (multichannel lanes, time and Hz rulers, a draggable
selection, a playhead tracking the engine clock), the
shared-memory-backed ``meter``/``scope``, the audio-tap ``scope``
(oscilloscope), ``phasescope`` (goniometer) and ``spectrum`` (spectroscope), a
playable ``piano`` virtual keyboard (real key proportions, MIDI-shaped note
events, optionally host-managed server voices), a
live ``nodetree`` of the server's node graph, a static ``plot`` of a signal and
a drawable ``bpf`` envelope editor (the server's own ``EnvGen`` segment shapes;
edits flow back as flat ``"points"`` events -- see `env_to_points` /
`points_to_env` for the `clausters.defs.Env` round trip), the
``multitrack`` the multitrack editor draws (its tracks and their boxes on one
shared time axis, a box drawing a take or a piano-roll and carrying editable
automation curves) and a ``patch`` **patcher** of a
directed, typed signal graph (drag an outlet onto an inlet to wire it);
live updates flow through ``/gui_set`` and interactions come back as
``/gui_event``/``/gui_closed``. `clausters.gui.edit` opens the view of a
structure -- a sound file, a curve, a timeline, a `Multitrack` -- and
`clausters.gui.open_app` its application; the edit-backs land on that
structure, never on the widget tree.
`clausters.gui.playhead_sync.PlayheadSync` is the play/pause/stop/locate machinery
every time view shares: it keeps the views' playhead line in step with what
plays (a `clausters.seq.Timeline`, or the server's transport), whatever the view is -- a multitrack, a piano-roll, an engraved
page. A ``waveform`` can also name a server buffer, a
``meter``/``scope`` reads a control bus from the audio server's shared-memory
segment, and the audio-rate views read its audio taps (route a bus into a tap
with ``Bus.watch``). A widget can also be *bound*
(`clausters.gui.host.GuiHost.bind`) so its value flows straight to the audio
server, bypassing this script. A ``canvas`` runs a script-supplied WGSL shader
driven by OSC params and control buses. The stereo-field measurements the
phasescope draws -- `clausters.data.correlation` and
`clausters.data.lissajous` -- are plain functions of the data layer (shared
with the native host through ``clausters-core``) for headless analysis. See the ``examples/gui_*.py`` family (``gui_skeleton`` for the
headless protocol, ``gui_window``/``gui_panel`` for windows and controls,
``gui_meters`` for the audio-server client paths, ``gui_bind`` for the bound
low-latency control path, ``gui_nodetree`` for the live node tree, ``gui_plot``
for an NRT render plotted, ``gui_canvas`` for a shader, ``gui_scope`` for the
oscilloscope, ``gui_analyzer`` for the phasescope and live spectrum,
``gui_editor`` for the editor-grade waveform + spectrogram,
``gui_bpf`` for the drawable envelope editor,
``gui_oscsend`` for the editable ``text`` field typing an OSC message live).
"""

from . import editing, guidef
from .editing import MEASURES, Editor, edit, measures
from .editing.edit import AppWindow, app_windows, open_app
from .guidef import (
    bpf,
    button,
    canvas,
    choice,
    code,
    curve,
    dialog,
    dock,
    docs,
    entry,
    env_to_points,
    file_dialog,
    files,
    path_bar,
    ICON,
    KEEP,
    keys,
    knob,
    label,
    layout,
    menu,
    meter,
    node,
    nodes,
    nodetree,
    number,
    overview,
    pager,
    panel,
    pane,
    patch,
    peaks_cache_empty_file,
    peaks_cache_file,
    peaks_cache_stream_file,
    peaks_cache_update_file,
    spectrogram_cache_file,
    phasescope,
    piano,
    plane,
    plot,
    points_to_env,
    post,
    progress,
    row,
    samples_to_blob,
    samples_to_file,
    scope,
    page_json,
    score,
    score_view,
    scroll,
    separator,
    signal,
    slider,
    Source,
    source,
    spectrogram,
    spectrum,
    stack,
    table,
    tabs,
    text,
    timeruler,
    valueruler,
    toggle,
    toolbar,
    View,
    view,
    waveform,
    window,
)
from .handle import WidgetHandle, WindowHandle
from .param import Change, Param, param
from .host import DEFAULT_PORT, GuiHost, WidgetInfo, format_window_profile
from .playhead_sync import PlayheadSync
from .theme import Theme


#: The host registered by `set_ambient_host`, if any.
_ambient = None


def set_ambient_host(host):
    """Register the host the ambient visual verbs open their windows on, and
    return the one previously registered (``None`` if there was none).

    `clausters.plot` and `clausters.scope` resolve a host without being told
    one: the current session's, else a ``clausters-gui`` process they boot and
    own. That fallback assumes the host is a local process, which is the one
    assumption an out-of-process front cannot meet -- a host living somewhere
    this module knows nothing about (a canvas reached over a carrier of the
    caller's own, a test double collecting packets) has no process to boot.
    Registering one here puts it ahead of the fallback, so the verbs keep
    working unchanged and neither they nor `GuiHost` learn where it runs.

    Pass ``None`` to unregister and restore the ordinary resolution. The
    registered host is *not* owned here: whoever registered it stops it.
    """
    global _ambient
    previous, _ambient = _ambient, host
    return previous


def ambient_host():
    """The host registered by `set_ambient_host`, or ``None``."""
    return _ambient


def app_clock(host=None):
    """The `clausters.base.appclock.AppClock` of ``host``, or of the ambient one.

    The application's clock: **seconds**, on the thread the windows are drained
    on. It is where anything that touches a window belongs -- an animation, a
    periodic read-out, a follow-up to a gesture -- and it is what a routine on
    the musical `clausters.base.clock.TempoClock` reaches through
    ``app_clock().defer(...)``, since that thread must never block::

        app_clock().play(Routine(blink))        # a routine that yields seconds
        app_clock().sched(0.5, lambda: knob.set(value=1.0))
        app_clock().defer(lambda: win.close())  # from any other thread

    Asking for it starts the host's loop, exactly as opening an editor does.
    """
    from ..plot import _ambient_host

    return (host if host is not None else _ambient_host()).clock


__all__ = [
    "editing",
    "guidef",
    "GuiHost",
    "WidgetInfo",
    "format_window_profile",
    "DEFAULT_PORT",
    "set_ambient_host",
    "ambient_host",
    "app_clock",
    "Editor",
    "MEASURES",
    "edit",
    "measures",
    "open_app",
    "app_windows",
    "AppWindow",
    "PlayheadSync",
    "Theme",
    "Change",
    "Param",
    "param",
    "WidgetHandle",
    "WindowHandle",
    "View",
    "Source",
    "source",
    "KEEP",
    "node",
    "view",
    "window",
    "layout",
    "dock",
    "plane",
    "signal",
    "curve",
    "nodes",
    "keys",
    "panel",
    "pane",
    "scroll",
    "stack",
    "label",
    "knob",
    "slider",
    "number",
    "overview",
    "button",
    "toggle",
    "text",
    "choice",
    "entry",
    "menu",
    "ICON",
    "separator",
    "progress",
    "post",
    "code",
    "docs",
    "tabs",
    "pager",
    "toolbar",
    "dialog",
    "row",
    "table",
    "files",
    "path_bar",
    "file_dialog",
    "waveform",
    "spectrogram",
    "piano",
    "meter",
    "scope",
    "phasescope",
    "spectrum",
    "nodetree",
    "bpf",
    "env_to_points",
    "points_to_env",
    "plot",
    "page_json",
    "score",
    "score_view",
    "timeruler",
    "valueruler",
    "patch",
    "canvas",
    "samples_to_blob",
    "samples_to_file",
    "peaks_cache_file",
    "peaks_cache_empty_file",
    "peaks_cache_stream_file",
    "peaks_cache_update_file",
    "spectrogram_cache_file",
]
