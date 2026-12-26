#!/usr/bin/env python3
"""Generate gui-vectors.json from the Python client's reference GuiDef builders.

The Python client is the reference GUI client; this script freezes the JSON
its builders emit for a set of trees, so the TS builders can assert they emit
the same in `tests/gui-parity.test.ts`. Each case names the TS expression that
must reproduce it -- the two surfaces are written independently (the TS one
takes camelCase options where Python takes snake_case keywords) and only the
emitted document is compared, which is exactly the contract: the wire is
shared, the language surface is not.

Every tree is stored as it goes on the wire -- through `to_json`, so the
client-only `name` key is stripped there too, and the comparison covers that.

It also writes gui-sweep-vectors.json, the **exhaustive** half: every builder
crossed with every option it declares, one option at a time. The hand-written
trees above are a sample -- they show the shapes a script actually writes -- and
a sample is blind to the prop nobody thought to put in one. `docs/gui-props.md`
compares the two clients' surfaces by **wire type**, folding every builder of a
type into one union (`waveform`, `plot` and `scope` all build a `signal`), so a
prop one builder of a type is missing is invisible there as well. This sweep is
the reading neither covers: keyed by builder, and executed rather than parsed,
so a prop that lands under the wrong key or with the wrong flag shape is a
failing case rather than a matching name.

Both files are committed; regenerate with:

    python3 gen-gui-vectors.py

(from clients/web/tests/, with the Python client importable -- the repo's
.venv has it installed editable).
"""

import inspect
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "python"))

from clausters.defs.ugens import Env  # noqa: E402
from clausters.gui import guidef as g  # noqa: E402


def cases():
    """(name, tree) for each reference GuiDef, as the wire document."""
    out = []

    # A control panel: the light widgets, the place props and a named widget
    # (the name is client-only and must not reach the JSON).
    out.append((
        "panel_controls",
        g.window(
            g.label("clausters", id=1, text_size=3.0, align="center", h=24),
            g.panel(
                g.knob(id=3, label="freq", min=50.0, max=2000.0, value=220.0,
                       name="freq"),
                g.slider(id=4, label="cutoff", min=20.0, max=20000.0,
                         value=800.0, vertical=True),
                g.slider(id=13, min=0.0, max=2.0, value=1.0, warp="fader",
                         vertical=True, ruler="left", readout=False),
                g.number(id=5, label="amp", min=0.0, max=1.0, value=0.2),
                g.number(id=11, label="fade", ruler=12, start=2.0, value=0.5,
                         stepper=True, change=True, mixed=False),
                id=2, layout="row", gap=10.0,
            ),
            g.panel(
                g.button(id=7, label="ping"),
                g.toggle(id=8, label="gate", value=True),
                g.choice(["sine", "saw", "pulse"], id=9, index=1, label="wave"),
                g.text(id=10, value="/node_set 1000 freq 440", multiline=False),
                id=6, layout="row", h=40,
            ),
            title="panel", w=480, h=420, layout="col", margin=8.0,
        ),
    ))

    # Containers: a scroll workspace configured down to a vertical view, a
    # theme group over a subtree, and a choice and a stack over one parameter.
    page = g.param(1, id=7, label="page")
    out.append((
        "containers",
        g.window(
            g.scroll(
                g.panel(id=2, x=0.0, y=0.0, w=200.0, h=1200.0,
                        theme={"panel_fill": "#101018", "accent": "#40c0a0"}),
                id=1, axis="y", zoom=False, content_h=1200.0, view_y=40.0,
                view_zoom=1.0, layout="free",
            ),
            g.choice(["one", "two"], id=3, index=page),
            g.stack(
                g.panel(id=5),
                g.panel(id=6),
                id=4, index=page, margin=4.0,
            ),
            title="workspace", layout="col", theme={"window_fill": "#0d0d12"},
            remember="workspace",
        ),
    ))

    # The heavy views, with their sources and the shared timeline chrome.
    out.append((
        "heavy_views",
        g.window(
            g.waveform(id=1, path="take.f32", channels=2, base_bucket=512,
                       ruler="beats", ruler_y="db", tempo=2.0, beat_at=0.0,
                       quant=4.0, sel_start=1000.0, sel_len=4000.0,
                       sel_min=-0.5, sel_max=0.75,
                       playhead_at=48000.0, playhead=32000.0,
                       playhead_loop_start=1000.0, playhead_loop_len=8000.0,
                       y_start=0.25, y_len=0.5, link=7,
                       overlay=True, measure="rms", fills=True),
            g.spectrogram(id=2, cache="take.stft", window_size=2048, hop=512,
                          sample_rate=48000.0, db_floor=-90.0, db_ceil=0.0,
                          freq_scale="note", colormap=1, wintype=4,
                          normalize=True, interpolate=True, tuning=432.0,
                          ruler="time",
                          ruler_y="hz", link=7, sel_min=400.0, sel_max=800.0,
                          sel_mask='{"cols":2,"rows":1,"bits":[1]}', brush=24.0, edit_window=4096,
                          gestures={"drag": "lasso"}),
            g.plot(id=3, data=[0.0, 0.5, -0.5, 1.0], view="spectrum",
                   fft_size=1024, db_floor=-100.0, freq_scale="log",
                   ruler="samples", ruler_y="off", label="render"),
            title="views", layout="col",
        ),
    ))

    # The live views: the audio server's buses, at both rates.
    out.append((
        "live_views",
        g.window(
            g.meter(10, id=1, rate="control", min=-1.0, max=1.0, label="bus"),
            g.scope(10, id=2, rate="control", min=-1.0, max=1.0),
            g.scope(0, id=3, channels=2, window_ms=20.0, trigger=0.0,
                    overlay=True, ruler=False, ruler_y="off"),
            g.phasescope(0, id=4, window_ms=30.0, hold=False),
            g.spectrum(0, id=5, channels=2, fft_size=2048, db_floor=-100.0,
                       db_ceil=0.0, freq_scale="bark", averaging=0.5,
                       peak_hold=True),
            g.nodetree(id=6, group=0, controls=True),
            g.meter(11, id=7, rate="control", min=-1.0, max=1.0, zones=True),
            title="live", layout="col",
        ),
    ))

    # The envelope editor: both point forms (tuples with a named shape and a
    # numeric curvature, and the flat wire quads), plus the `Env` round trip.
    out.append((
        "bpf_points",
        g.window(
            g.bpf(id=1, points=[(0.0, 0.0), (0.5, 1.0, "exp"), (1.0, 0.0, -4.0)],
                  min=0.0, max=1.0, duration=1.0, exp=False, label="env"),
            g.bpf(id=2, points=g.env_to_points(Env.adsr(0.01, 0.2, 0.6, 0.4))),
            g.bpf(id=3, points=[0.0, 0.0, 1, 0.0, 2.0, 1.0, 8, 0.0]),
            title="envelopes", layout="col",
        ),
    ))

    # A piano playing host-managed voices.
    out.append((
        "timeline_editors",
        g.window(
            g.piano(id=2, min=36, max=96, active_min=48, active_max=84,
                    velocity=100, channel=0, voice="piano_voice",
                    voice_args=[("amp", 0.3)], overview=True, pan=True),
            title="arrangement", layout="col",
        ),
    ))

    # The redraw: a view restated, naming the bulk it is not re-sending. `KEEP`
    # is a word about the host's own copy, so it must be the same word from both
    # clients -- and it is a *value* of an option the sweep already covers with
    # an array, which is exactly the kind of thing a sweep by option name is
    # blind to.
    out.append((
        "keep_the_bulk",
        g.window(
            g.waveform(id=4, data=g.KEEP, channels=2),
            g.signal(id=5, view="spectrogram", data=g.KEEP, channels=1),
            title="redraw", layout="col",
        ),
    ))

    # A take that is a list of segments over files, on the three views that
    # draw a take: the list is the wire's own structure, the same from both.
    segments = {
        "channels": 2, "sample_rate": 48000,
        "parts": [
            {"path": "/takes/a.w64", "peaks": "/takes/a.peaks", "start": 0,
             "frames": 48000, "source_channels": 2, "source_frames": 96000,
             "source_rate": 48000},
            {"path": "/takes/b.w64", "start": 100, "frames": 24000,
             "fade_in": 64, "fade_out": 64, "channels": [0, -1],
             "source_channels": 1, "source_frames": 48000, "source_rate": 44100},
        ],
    }
    out.append((
        "segments_over_files",
        g.window(
            g.waveform(id=1, segments=segments),
            g.spectrogram(id=2, segments=segments),
            g.signal(id=3, view="trace", segments=segments),
            title="segments", layout="col",
        ),
    ))

    # The free-standing ruler over a navigation group, the engraved page with
    # its whole cursor track, and the legacy boolean frequency-axis alias.
    out.append((
        "ruler_score_legacy",
        g.window(
            g.timeruler(id=1, h=24.0, link=7, ruler="beats", tempo=2.0,
                        beat_at=0.0, quant=4.0),
            g.score(id=2,
                    display_list={
                        "vb": [100.0, 50.0],
                        "glyphs": {"e0a4": "M0 0 L1 1 Z"},
                        "prims": [{"id": "n1", "kind": "glyph", "cp": "e0a4",
                                   "x": 10.0, "y": 20.0}],
                        "cursors": [{"t": 0.0, "x": 10.0, "y0": 0.0, "y1": 40.0}],
                        "step": 2.5,
                    },
                    playhead=250.0, playhead_at=48000.0,
                    playhead_loop_start=0.0, playhead_loop_len=4000.0,
                    sample_rate=48000.0, selected="n1", editable=True),
            g.spectrogram(id=3, data=[0.0, 0.5, -0.5, 1.0], log_freq=True),
            g.spectrum(0, id=4, log_freq=False, label="legacy"),
            g.spectrum(-1, id=5, band_range=18.0, bands=[
                {"name": "low", "freq": 120.0, "gain": 3.0, "shape": "low_shelf"},
                {"name": "body", "freq": 900.0, "gain": -6.0, "width": 0.7,
                 "unit": "rq"}]),
            title="ruler and score", layout="col",
        ),
    ))

    # The patcher and a shader canvas.
    out.append((
        "patch_canvas",
        g.window(
            g.patch(
                id=1,
                boxes=[
                    {"def": "gsrc", "inlets": [], "outlets": ["out"],
                     "x": 0.0, "y": 0.0},
                    {"def": "gsink", "inlets": ["in", {"name": "gain",
                                                       "rate": "control"}],
                     "outlets": [], "x": 0.0, "y": 120.0},
                ],
                cords=[0, 0, 1, 0], label="graph",
            ),
            g.canvas("return vec4<f32>(uv, u.params.x, 1.0);", id=2,
                     params=[0.5, 0.0, 0.0, 0.0], buses=[10, -1, -1, -1]),
            title="patch", layout="row",
        ),
    ))

    # The model's own vocabulary, built by the general builders rather than
    # reached through a shortcut: containers by axis count, one signal element
    # saying the point of the product, and the chrome nested on the axes it
    # belongs to.
    out.append((
        "model_vocabulary",
        g.window(
            g.layout(
                g.signal(id=2, view="trace", path="take.f32", channels=2,
                         navigable=True, selectable=True, base_bucket=512,
                         axes={"x": {"unit": "beats", "tempo": 2.0, "link": 1},
                               "y": {"unit": "db", "min": -1.0, "max": 1.0}}),
                g.signal(id=3, view="spectrum", bus=0, rate="audio", channels=2,
                         fft_size=2048, label="live"),
                id=1, flow="row", gap=4.0,
            ),
            g.plane(g.label("placed in content units", id=6, x=0.0, y=0.0),
                    id=5, axis="both", zoom=True, view_zoom=1.0),
            g.timeruler(id=9, h=24.0, axes={"x": {"unit": "beats", "link": 1}}),
            title="the model", flow="col",
        ),
    ))

    # The generic escape hatch: a node type this client does not name.
    out.append((
        "generic_node",
        g.window(
            g.node("gizmo", id=1, spin=2.5, mode="loose", w=64),
            title="generic",
        ),
    ))

    return [(name, json.loads(g.to_json(tree))) for name, tree in out]


#: Never swept: the client-side identity keys, the child lists, and the def
#: control a widget is built *from* -- a source of props, not a prop, and the
#: one parameter each client spells in its own object model.
NOT_SWEPT = {"id", "name", "children", "clips", "control"}

#: What a builder needs before it builds anything, whatever is being swept.
REQUIRED: dict = {"valueruler": {"rules": 1}, "overview": {"overviews": 1}}

#: What one builder means by an option every other builder spells otherwise.
#:
#: Sweeping the generic shape here would compare two clients stringifying a
#: float, which is a difference about `str(0.0)` and not about the builder.
PER_BUILDER = {
    # what a button is for, its height, and what a label is: each a name
    # the builder checks
    ("button", "variant"): "outline",
    ("button", "size"): "sm",
    ("label", "variant"): "caption",
    ("meter", "zones"): [[-1.0, "#d04040"], [-0.5, "meter_low", "lin"],
                         [0.0, "meter_mid", -3.0]],
    # `view` is a signal's presentation everywhere else; on these two it is
    # the control's own picture, and each refuses a name that is not one.
    ("choice", "view"): "tabs",
    ("meter", "view"): "figure",
    ("toggle", "view"): "switch",
    ("toggle", "variant"): "outline",
}

#: The payload options, whose value is a shape rather than a scalar. Every one
#: is normalized by the builder (flattened, de-interleaved, packed), so the
#: sweep is checking that both clients normalize it the same way, not just that
#: they carry it.
SHAPES = {
    "data": [0.125, -0.25, 0.5],
    "points": [[0.0, 0.0], [0.5, 1.0, "exp"], [1.0, 0.0]],
    "notes": [[0.0, 1.0, 60], [1.0, 0.5, 64, 90, 1]],
    "osc": [[0.5, "mark"], 1.5],
    "boxes": [{"def": "saw", "x": 10.0, "y": 20.0}],
    "cords": [0, 0, 1, 0],
    "options": ["a", "b", "c"],
    "rows": [["kick.wav", "12"], {"cells": ["loops"], "depth": 0, "open": False}],
    "columns": ["name", {"title": "size", "w": 80.0}],
    "selected": [0, 1],
    "sort": [1, "down"],
    "filter": ["wav", "f32"],
    "params": [0.25, 0.5, 0.75, 1.0],
    "buses": [4, 5],
    "voice_args": [("amp", 0.3), ("pan", -0.5)],
    "axes": {"x": {"unit": "beats", "tempo": 2.0}, "y": {"bit_depth": 16}},
    "gestures": {"drag": "pan"},
    "theme": {"accent": "#ff8800"},
    "menu": [{"label": "Open", "verb": "open"}, "-",
             {"label": "More", "menu": ["Quit"]}],
    "glyphs": {"E1D5": "M0 0h250v250h-250z"},
    "display_list": None,
}

#: A value for an option whose Python annotation names its type. The value only
#: has to survive the round trip, so one per type is enough -- except for the
#: string options that are enums, which take a member the host would accept.
BY_TYPE = {
    # a length and a text's size, each as the name of a role
    "Length": "control_h", "TextSize": "caption_scale",
    "float": 3.5, "int": 7, "bool": True, "str": "q", "dict": {"a": "b"}}

#: The string options whose value is read rather than carried, so an arbitrary
#: string would be a legal document that means nothing.
ENUMS = {
    "flow": "row", "layout": "row", "axis": "y", "rate": "control",
    "ruler": "beats", "ruler_y": "db", "view": "spectrogram",
    "freq_scale": "mel", "measure": "rms", "mode": "gate", "align": "center",
    "unit": "beats", "hidden": "sel", "layer": "take", "shader": "return frag;",
}


def sweep():
    """(builder, option, value, tree) for every option of every builder.

    The builders are read the way a script reaches them -- off the module, by
    signature -- so an option that exists only in a docstring is not swept and
    one added without a test is swept the day it lands.
    """
    out = []
    for name, fn in sorted(vars(g).items()):
        if not inspect.isfunction(fn) or name.startswith("_"):
            continue
        if fn.__module__ != g.__name__:
            continue
        if not getattr(fn, "__doc__", None):
            continue
        source = inspect.getsource(fn)
        if 'node("' not in source:
            continue
        for param in inspect.signature(fn).parameters.values():
            option = param.name
            if option in NOT_SWEPT:
                continue
            if param.kind in (param.VAR_KEYWORD, param.VAR_POSITIONAL):
                continue
            if (name, option) in PER_BUILDER:
                value = PER_BUILDER[(name, option)]
            elif option in SHAPES:
                value = SHAPES[option]
            elif option in ENUMS:
                value = ENUMS[option]
            else:
                hint = str(param.annotation)
                value = next(
                    (v for t, v in BY_TYPE.items() if t in hint), None)
            if value is None:
                continue
            kwargs = {**REQUIRED.get(name, {}), option: value}
            out.append((name, option, value, json.loads(g.to_json(fn(**kwargs)))))
    return out


def main():
    vectors = [{"name": n, "tree": t} for n, t in cases()]
    out_path = pathlib.Path(__file__).with_name("gui-vectors.json")
    out_path.write_text(json.dumps(vectors, ensure_ascii=False, indent=2) + "\n")
    print(f"wrote {out_path.name}: {len(vectors)} vectors")

    swept = [
        {"builder": b, "option": o, "value": v, "tree": t}
        for b, o, v, t in sweep()
    ]
    sweep_path = pathlib.Path(__file__).with_name("gui-sweep-vectors.json")
    sweep_path.write_text(json.dumps(swept, ensure_ascii=False, indent=1) + "\n")
    builders = len({c["builder"] for c in swept})
    print(f"wrote {sweep_path.name}: {len(swept)} options over {builders} builders")


if __name__ == "__main__":
    main()
