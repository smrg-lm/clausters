# pyright: basic
"""The multitrack's window state: what a window shows of a multitrack, saved in
the multitrack's file beside it.

Presentation, parallel to the model and never inside it: nothing here can
change what plays, and a multitrack round trips the same whether a view of it
exists or not. It is the multitrack application's, so it lives with it; the
web client's twin is ``gui/editing/multitrack-view.ts``.
"""

from dataclasses import dataclass, field
from typing import TYPE_CHECKING

from ...document import Span
from ...document._format import _read, _unknown_fields, _write

if TYPE_CHECKING:
    from ...document import Multitrack, TakeLane, Track


@dataclass
class TrackView:
    """How one track is drawn."""

    #: How tall its row is, in the window's own units. ``None`` is the window's
    #: default, which is what a track nobody resized has.
    height: "float | None" = None
    #: Whether the row is collapsed to its header.
    collapsed: bool = False
    #: Whether the track's other take lanes are shown under the one that plays --
    #: comping open, in a word. Closed by default: a track with six takes on it
    #: is one row until somebody asks to see them.
    take_lanes_shown: bool = False
    #: The colour the track is drawn in, carried and never read.
    color: "str | None" = None
    extra: dict = field(default_factory=dict)

    def _fields(self) -> dict:
        return {**self.extra, "height": self.height, "collapsed": self.collapsed,
                "take_lanes_shown": self.take_lanes_shown, "color": self.color}

    def write(self) -> dict:
        return _write("track_view", self._fields())

    @classmethod
    def read(cls, written: dict) -> "TrackView":
        return cls._of_whole(_read("track_view", written))

    @classmethod
    def _of_whole(cls, whole: dict) -> "TrackView":
        known = ("height", "collapsed", "take_lanes_shown", "color")
        return cls(
            height=whole.get("height"),
            collapsed=whole["collapsed"],
            take_lanes_shown=whole["take_lanes_shown"],
            color=whole.get("color"),
            extra=_unknown_fields(whole, *known),
        )


@dataclass
class TakeLaneView:
    """How one take lane is drawn."""

    #: How tall its row is when the track's take lanes are shown.
    height: "float | None" = None
    extra: dict = field(default_factory=dict)

    def _fields(self) -> dict:
        return {**self.extra, "height": self.height}

    def write(self) -> dict:
        return _write("take_lane_view", self._fields())

    @classmethod
    def read(cls, written: dict) -> "TakeLaneView":
        return cls._of_whole(_read("take_lane_view", written))

    @classmethod
    def _of_whole(cls, whole: dict) -> "TakeLaneView":
        return cls(height=whole.get("height"), extra=_unknown_fields(whole, "height"))


@dataclass
class MultitrackView:
    """One window's picture of one multitrack: where it is looking, how far it is
    zoomed, what the hand is holding, how tall each track is drawn.

    None of that is what the multitrack *is* -- a selection and a zoom are each
    window's and never the multitrack's -- and all of it is state a person
    loses on a reopen unless something writes it down. A file carries a
    **list** of these, because a multitrack drawn in two windows has two views and
    they disagree on purpose.

    Nothing here ever reaches the document or the history: a view is not edited
    through an intent, and an undo never puts a scroll back.
    """

    #: What the window is called, when a person named it.
    name: "str | None" = None
    #: The stretch of the timeline on screen, in seconds -- the zoom and the
    #: horizontal scroll, which are one fact and not two. ``None`` shows the
    #: whole multitrack.
    visible: "Span | None" = None
    #: How far down the tracks the window is scrolled, in its own units.
    scroll: float = 0.0
    #: The grid this window snaps to, in beats. Zero snaps nothing. It is here
    #: rather than in the multitrack because two windows over one multitrack may snap
    #: differently -- the arranger to a bar, the editor below it to a sixteenth.
    #: A musical grid over a multitrack in seconds, taken through its tempo map
    #: by the window: the ruler's configuration, not a unit of the placement.
    quant: float = 0.0
    #: Whether the window follows its content. ``False`` says the window is the
    #: reader's, and nothing moves it, which is what an editor wants.
    autofit: bool = True
    #: The time range the hand swept, in seconds, when it swept one.
    selection: "Span | None" = None
    #: What the hand is holding: regions, take lanes or tracks, by id. One list
    #: rather than one per kind, because the multitrack has one id space.
    selected: list = field(default_factory=list)
    #: What a keystroke is aimed at, which is not the same as what is selected.
    focused: "int | None" = None
    #: The region the detail editor below is showing, when the window has one.
    detail: "int | None" = None
    #: How each track is drawn, by the track's id.
    tracks: dict = field(default_factory=dict)
    #: How each take lane is drawn, by the take lane's id.
    take_lanes: dict = field(default_factory=dict)
    #: What the window's widgets that keep with the document were left as,
    #: by the names they keep it under: carried and never read, so a widget
    #: the window adds later is kept with nothing written here.
    kept: dict = field(default_factory=dict)
    extra: dict = field(default_factory=dict)

    def track(self, track: "Track") -> TrackView:
        """How ``track`` is drawn, or the default when nobody touched it."""
        return self.tracks.get(track._id, TrackView())

    def track_view(self, track: "Track") -> TrackView:
        """How ``track`` is drawn, to be edited -- created on first use, which
        is what makes "nobody has touched it" cost nothing to store."""
        return self.tracks.setdefault(track._id, TrackView())

    def take_lane(self, lane: "TakeLane") -> TakeLaneView:
        """How ``lane`` is drawn, or the default."""
        return self.take_lanes.get(lane._id, TakeLaneView())

    def take_lane_view(self, lane: "TakeLane") -> TakeLaneView:
        """How ``lane`` is drawn, to be edited. See `track_view`."""
        return self.take_lanes.setdefault(lane._id, TakeLaneView())

    def prune(self, multitrack: "Multitrack") -> bool:
        """Drops everything this view says about objects the multitrack no longer
        holds, and answers whether anything went.

        **State goes when the thing goes.** Keeping it is worse than losing it:
        a height kept for a track that is not the same track is a defect that
        looks like a feature.
        """
        held = set()
        for track in multitrack.write().get("tracks", []):
            held.add(int(track["id"]))
            for lane in track.get("take_lanes", []):
                held.add(int(lane["id"]))
                held.update(int(r["id"]) for r in lane.get("regions", []))
            held.update(int(a["id"]) for a in track.get("automation", []))
        before = (len(self.tracks), len(self.take_lanes), len(self.selected),
                  self.focused, self.detail)
        self.tracks = {id: v for id, v in self.tracks.items() if id in held}
        self.take_lanes = {id: v for id, v in self.take_lanes.items() if id in held}
        self.selected = [id for id in self.selected if id in held]
        if self.focused not in held:
            self.focused = None
        if self.detail not in held:
            self.detail = None
        return before != (len(self.tracks), len(self.take_lanes),
                          len(self.selected), self.focused, self.detail)

    def write(self) -> dict:
        """The view as the crate's JSON, written by the crate. Nothing said is
        nothing written."""
        span = lambda v: None if v is None else {"start": v.start, "end": v.end}  # noqa: E731
        return _write("multitrack_view", {
            **self.extra, "name": self.name, "visible": span(self.visible),
            "scroll": self.scroll, "quant": self.quant, "autofit": self.autofit,
            "selection": span(self.selection), "selected": list(self.selected),
            "focused": self.focused, "detail": self.detail,
            "tracks": {str(id): v._fields() for id, v in self.tracks.items()},
            "take_lanes": {str(id): v._fields() for id, v in self.take_lanes.items()},
            "kept": dict(self.kept),
        })

    @classmethod
    def read(cls, written: dict) -> "MultitrackView":
        """A view from the crate's JSON, read by the crate."""
        whole = _read("multitrack_view", written)
        known = ("name", "visible", "scroll", "quant", "autofit", "selection",
                 "selected", "focused", "detail", "tracks", "take_lanes", "kept")
        span = lambda v: None if v is None else Span(v["start"], v["end"])  # noqa: E731
        return cls(
            name=whole.get("name"),
            visible=span(whole.get("visible")),
            scroll=whole["scroll"],
            quant=whole["quant"],
            autofit=whole["autofit"],
            selection=span(whole.get("selection")),
            selected=list(whole["selected"]),
            focused=whole.get("focused"),
            detail=whole.get("detail"),
            tracks={int(id): TrackView._of_whole(v) for id, v in whole["tracks"].items()},
            take_lanes={int(id): TakeLaneView._of_whole(v)
                        for id, v in whole["take_lanes"].items()},
            kept=dict(whole.get("kept", {})),
            extra=_unknown_fields(whole, *known),
        )
