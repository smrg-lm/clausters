"""C5 leftover: ergonomic defaults without global state. A Session bundles a
Server and a clock explicitly, and several coexist (no globals)."""

import pytest
from pathlib import Path

from clausters import Session
from clausters.base import LogicalTimebase, MonotonicTimebase, TempoClock
from clausters.defs import Server
from clausters.seq import pbind, pseq
from clausters.defs import Group, Synth


def _embed_or_skip():
    try:
        from clausters import _native
        _native.lib()
    except OSError as e:
        pytest.skip(f"clausters-ffi not built: {e}")


def test_session_and_default_are_the_same_kind_of_environment():
    # The default session and an explicit Session share one base: both are
    # Environments (server + isolated random context). main *is* a session.
    from clausters import main, default_session
    from clausters.base import Environment

    assert issubclass(Session, Environment)
    assert isinstance(main, Environment)
    assert default_session is main
    for env in (main, Session.nrt()):
        assert hasattr(env, "server") and hasattr(env, "seed") and hasattr(env, "rng")


def test_nrt_session_plays_and_renders():
    _embed_or_skip()
    s = Session.nrt()
    s.clock.set_tempo(2.0)
    s.play(pbind(instrument="default", freq=pseq([262.0, 330.0, 392.0, 523.0]),
                 dur=0.5, amp=0.2))
    try:
        _st0 = s.render()
        samples, frames = _st0.samples, _st0.frames
    except (OSError, RuntimeError, AttributeError) as e:
        pytest.skip(f"embed library not built/usable: {e}")
    assert frames > 0
    assert max(abs(x) for x in samples) > 0.0


def test_nrt_render_with_workers_is_bit_identical():
    # A parallel group of independent voices: `workers` must only change
    # wall-clock time, never the samples.
    _embed_or_skip()
    from clausters.defs import SynthDef, control, out, sine

    def build():
        s = Session.nrt()
        server = s.server
        SynthDef(
            "par_voice", out(0.0, sine(control("freq", 330.0)) * 0.1)).send(server)
        band = Group(server=server)
        server.send_msg("/group_parallel", band.id, 1)
        voices = [Synth("par_voice", {"freq": 220.0 * (i + 1)},
                               target=band.id, server=server) for i in range(4)]

        def score():
            yield 0.5
            server.send_bundle(*[("/node_free", v.id) for v in voices])

        from clausters.base.stream import Routine
        s.clock.play(Routine(score))
        return s

    try:
        a = build().render(channels=2)
        b = build().render(channels=2, workers=2)
        seq, frames = a.samples, a.frames
        par, frames2 = b.samples, b.frames
    except (OSError, RuntimeError, AttributeError) as e:
        pytest.skip(f"embed library not built/usable: {e}")
    assert frames == frames2 and frames > 0
    assert list(seq) == list(par)


def test_boot_workers_becomes_the_cli_flag(monkeypatch):
    # Server().boot(workers=N) must launch `clausters --workers N` (before any
    # explicit server_args, so those stay the escape hatch that wins).
    import clausters.launch as launch
    from clausters.launch import DEFAULT_PORT

    captured = {}

    class FakeProcess:
        # Only the host is a class attribute, as the real launcher's is: a boot
        # starts a process on this machine, and `boot` reads it off the class to
        # refuse a handle pointing at another one. The port is per instance --
        # it is passed through to `--port`.
        host = "127.0.0.1"

        def __init__(self, options=None, **kwargs):
            captured.update(kwargs)
            self.shm = None

        def start(self):
            return self

    monkeypatch.setattr(launch, "ServerProcess", FakeProcess)
    server = Server(transport="udp").boot(
        workers=3, server_args=("--tcp",), adopt_default=False)
    try:
        assert captured["extra_args"] == ["--workers", "3", "--tcp"]
        # The handle's own port is what the process is told to bind.
        assert captured["port"] == DEFAULT_PORT
    finally:
        server.interface.close()
    # None emits no flag: the server keeps its config-file default.
    Server(transport="udp").boot(adopt_default=False).interface.close()
    assert captured["extra_args"] == []


def _embed_session_or_skip():
    """An embedded live session, or skip if the embed library is unusable here
    (not built with embed,realtime, or no audio device available)."""
    _embed_or_skip()
    from clausters import Session
    from clausters.errors import LibraryError, ServerError
    try:
        session = Session.embed(latency=0.1)
        session.clock.set_tempo(4.0)
        return session
    except (LibraryError, ServerError, OSError) as e:
        pytest.skip(f"embedded server not available: {e}")


def test_embed_session_drives_in_process_server():
    # The embedded server is just another OSC destination: the same Session /
    # pbind API drives it, request/reply works through the embed interface, and
    # the in-process engine actually advances.
    s = _embed_session_or_skip()
    try:
        embed = s.server.interface.server          # the Clausters handle
        assert s.server.status().groups >= 1       # request/reply over embed

        s.play(pbind(instrument="default", freq=pseq([440.0, 550.0, 660.0]),
                     dur=0.25, amp=0.2))
        c0 = embed.clock
        s.run(0.6)
        assert embed.clock > c0                     # engine ran in-process
        assert s.server.query_tree().id == 0        # another reply path
    finally:
        s.close()


def test_embed_session_anchors_to_the_sample_clock_by_default():
    # Like live, an embed session is on the sample clock out of the box -- but
    # through a direct in-process read of the shared counter (EmbedSampleClock),
    # with no UDP tracker: no socket, no round trips, no timeout to burn.
    from clausters.base.timebase import SampleClockTimebase
    from clausters.defs.clocksync import EmbedSampleClock

    s = _embed_session_or_skip()
    try:
        assert isinstance(s.timebase, SampleClockTimebase)
        assert s.clock.timebase is s.timebase
        assert isinstance(s.server._sample_clock, EmbedSampleClock)
        # the timebase reads the handle's counter directly
        embed = s.server.interface.server
        assert s.clock.timebase.current_sample() == pytest.approx(embed.clock, abs=8192)
        # a clock made in the session is on the same time
        with s:
            assert TempoClock(2.0).timebase is s.timebase
    finally:
        s.close()


def test_embed_session_is_independent_from_others():
    # No global state: an embedded session coexists with an offline one, each
    # with its own server and clock.
    s = _embed_session_or_skip()
    try:
        b = Session.nrt()
        assert s.server is not b.server
        assert s.clock is not b.clock
        b.close()
    finally:
        s.close()


def test_two_sessions_are_independent():
    _embed_or_skip()
    a = Session.nrt()
    b = Session.nrt()
    a.play(pbind(instrument="default", freq=pseq([100.0, 200.0]), dur=0.5))
    b.play(pbind(instrument="default", freq=pseq([1000.0, 2000.0, 3000.0]), dur=0.5))
    a.clock.render()
    b.clock.render()

    # each session kept its own score (2 notes vs 3, each = /synth_new + /node_free)
    assert len(a.server.interface.score.bundles) == 2 * 2
    assert len(b.server.interface.score.bundles) == 3 * 2
    # and they are genuinely separate objects -- no shared global
    assert a.server is not b.server
    assert a.clock is not b.clock


def test_an_offline_server_has_no_sample_clock():
    # An NRT (score) server has no live clock: its session is on logical time,
    # and asking it for a sample timebase is refused rather than ignored.
    s = Session.nrt()
    assert isinstance(s.clock.timebase, LogicalTimebase)
    with pytest.raises(RuntimeError, match="offline server"):
        s.server.sample_timebase()
    s.close()


def test_a_live_session_with_no_server_answering_raises():
    # No server is listening on this port. A clock's timebase is fixed when it
    # is made, so the session cannot fall back to wall-clock time afterwards:
    # it raises and says why, instead of pacing silently on another time.
    server = Server("127.0.0.1", 59999)
    with pytest.raises(RuntimeError, match="fixed when it is made"):
        server.sample_timebase(timeout=0.2)
    assert server._sample_clock is None, "the dead reader is released"
    session = Session(server, timebase=MonotonicTimebase())
    assert isinstance(session.clock.timebase, MonotonicTimebase)
    session.close()


def test_quant_snaps_to_the_clock_grid():
    # quant delays the start to the next multiple of `quant` beats on the
    # clock's own grid (beats() is the logical beat while not running).
    clock = TempoClock(tempo=2.0)
    clock._logical_beat = 0.0
    assert clock._quant_delay(4) == 0.0          # on a boundary -> now
    clock._logical_beat = 3.5
    assert clock._quant_delay(4) == pytest.approx(0.5)
    clock._logical_beat = 5.0
    assert clock._quant_delay(2) == pytest.approx(1.0)   # next even beat is 6
    assert clock._quant_delay(None) == 0.0       # no quant -> now
    assert clock._quant_delay(0) == 0.0


def test_quant_on_a_joined_wall_clock_transport():
    import time as _t

    # A wall-clock client joined to a transport whose origin was ~1 s ago at
    # tempo 2 bps -> ~2 beats elapsed; the next bar (quant 4) is ~2 beats off.
    clock = TempoClock(tempo=2.0)
    clock._transport = ("wall", _t.time() - 1.0, 2.0)
    assert 1.8 < clock.grid_beat() < 2.2
    assert 1.8 < clock._quant_delay(4) < 2.2


# ---- adopting a host, and being the ambient session without a block ----


class _FakeHost:
    """As much of a GuiHost as the seams below touch."""

    def __init__(self):
        self.stopped = False

    def stop(self):
        self.stopped = True


def test_gui_host_is_none_until_the_session_has_one():
    # The read-only half of gui(): it answers without launching anything, which
    # is the whole reason a caller that must not boot a process asks it.
    s = Session.nrt()
    assert s.gui_host is None
    s.close()


def test_activate_makes_the_session_ambient_without_a_block():
    from clausters import main

    s = Session.nrt()
    assert main.current_session is None
    assert s.activate() is s
    assert main.current_session is s
    assert s.deactivate() is s
    assert main.current_session is None
    s.close()


def test_deactivate_leaves_another_sessions_slot_alone():
    from clausters import main

    mine, theirs = Session.nrt(), Session.nrt()
    theirs.activate()
    mine.deactivate()                 # never held it: this must not unseat theirs
    assert main.current_session is theirs
    theirs.close()
    assert main.current_session is None    # closing gives the slot up
    mine.close()


def test_a_with_block_survives_an_activated_session():
    # `with` saves and restores, so the block is nested inside the ambient
    # session rather than replacing it -- what a long-lived driver needs, where
    # the session is ambient for the process's life and a block may still open
    # one.
    from clausters import main

    ambient, inner = Session.nrt(), Session.nrt()
    ambient.activate()
    with inner:
        assert main.current_session is inner
    assert main.current_session is ambient
    ambient.close()


if __name__ == "__main__":
    import traceback

    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            try:
                fn()
                print(f"ok   {name}")
            except BaseException as e:  # noqa: BLE001
                kind = type(e).__name__
                skip = kind in ("Skipped", "OutcomeException")
                print(f"{'skip' if skip else 'FAIL'} {name}: {e}")
                if not skip:
                    traceback.print_exc()


# ---- the catalog contrast: ugens.py against the server's own /ugen_query ----

# The kinds whose Python signature does not line up with the wire order, so the
# positional contrast below cannot apply to them. They are split by *why*,
# because the two halves have very different standing -- and the test asserts the
# union is exact, so a new divergence has to be declared here on purpose rather
# than silently dropping a kind from the check.

# Forced by the wire putting a variadic run last: Python cannot have a plain
# positional parameter after `*args`, so the ergonomic order is the only one
# available. These will not change.
_WIRE_ORDER_FORCED = {
    "EnvGen": "the Env comes first in Python, its array last on the wire",
    "IEnvGen": "the Env comes first in Python, its array last on the wire",
    "TWindex": "the weights' list comes before normalize in Python, after it on the wire",
    "Klang": "the partials' lists come first in Python, their triples last on the wire",
    "Klank": "the partials' lists come after the input in Python, their triples last on the wire",
    "SendReply": "reply_id follows trig on the wire, but must be keyword-only here",
    "SendPeakRMS": "the signals lead in Python; the rate, lag and id lead on the wire",
    "Lufs": "the channels lead in Python; the reading, the reset and the gate lead on the wire",
    "Dseq": "repeats leads on the wire; the value list is the leading argument here",
    "Drand": "repeats leads on the wire; the value list is the leading argument here",
    "Dxrand": "repeats leads on the wire; the value list is the leading argument here",
    "Dshuf": "repeats leads on the wire; the value list is the leading argument here",
    "Dser": "repeats leads on the wire; the value list is the leading argument here",
    "Dwrand": "repeats and the size lead on the wire; the value and weight lists lead here",
    "ScopeOut": "the signals lead in Python; the buffer leads on the wire",
    "LocalBuf": "the frames lead in Python, as in every buffer's shape; the channels lead on the wire",
    "SetBuf": "the value list comes before offset in Python, after offset and its count on the wire",
    "PackFFT": "the magnitude and phase list comes before the run's bounds in Python, after them on the wire",
}

# Once four kinds took their **static** (non-signal) fields as ordinary
# positional parameters, interleaved with real inputs: `Poll` (its `label` sat
# *between* two genuine inputs), `DiskIn`, `DiskOut` and `PV_Kernel`. They are
# behind a `*` now, the way `fft` and `conv` always were, so they line up with
# the wire and are contrasted like everything else. The list is kept, empty,
# because its emptiness is the claim: nothing is excused for this reason any
# more, and a new entry here would be a deliberate step back.
_WIRE_ORDER_STATIC_FIELDS_POSITIONAL: dict[str, str] = {}

# Not a divergence in the same sense: these rows end in a `chan` index the
# *builder* fills, once per channel, because a UGen has one output and a panner
# has two. The caller never passes it, so the Python signature is the wire's
# minus its last input -- by construction, for every row of the family.
_WIRE_CHANNEL_IS_THE_BUILDERS = {
    "Pan2": "built twice, one row per output channel",
    "Hilbert": "built twice, one row per output channel",
    "LinPan2": "built twice, one row per output channel",
    "Balance2": "built twice, one row per output channel",
    "Rotate2": "built twice, one row per output channel",
    "MidSide": "built twice, one row per output channel",
    "StereoWidth": "built twice, one row per output channel",
    "PanAz": "built numchans times; numchans leads in Python, trails on the wire",
    "Pan4": "built four times, one row per output channel",
    "PanB": "built four times, one row per output channel",
    "PanB2": "built three times, one row per output channel",
    "BiPanB2": "built three times, one row per output channel",
    "DecodeB2": "built numchans times; numchans leads in Python, trails on the wire",
    "FreeVerb2": "built twice, one row per output channel",
    "GVerb": "built twice, one row per output channel",
    "GrainIn": "built numchans times; numchans leads in Python, trails on the wire",
    "GrainSin": "built numchans times; numchans leads in Python, trails on the wire",
    "GrainFM": "built numchans times; numchans leads in Python, trails on the wire",
    "GrainBuf": "built numchans times; numchans leads in Python, trails on the wire",
    "TGrains": "built numchans times; numchans leads in Python, trails on the wire",
    "Warp1": "built once a channel of the buffer; their count leads in Python",
    "StereoConvolution2L": "built twice, one row per output channel",
    "MFCC": "built numcoeff times, one row per coefficient",
    "BeatTrack": "built four times, one row per output channel",
    "BeatTrack2": "built six times, one row per output channel",
    "Pitch": "built twice, one row per output channel",
}

_WIRE_ORDER_DIFFERS = {
    **_WIRE_ORDER_FORCED,
    **_WIRE_ORDER_STATIC_FIELDS_POSITIONAL,
    **_WIRE_CHANNEL_IS_THE_BUILDERS,
}

def _builder_lists():
    """The server's builder descriptions
    (`crates/clausters-server/src/dsp/registry/builders/*.toml`): which kinds
    have a generated builder, and which a hand-written one or none, with why."""
    import tomllib

    root = Path(__file__).resolve().parents[3]
    generated, hand, operator = set(), {}, {}
    for path in sorted((root / "crates/clausters-server/src/dsp/registry/builders").glob("*.toml")):
        with open(path, "rb") as fp:
            module = tomllib.load(fp)
        generated.update(u["kind"] for u in module.get("ugen", []))
        hand.update((e["kind"], e["why"]) for e in module.get("hand", []))
        operator.update((e["kind"], e["why"]) for e in module.get("operator", []))
    return generated, hand, operator


# Kinds with no builder of their own, because an operator on a graph node builds
# them. The contrast below **fails** on a kind that is in neither this list nor
# the callables: a kind the server grew and no client can write is exactly what
# the signature check cannot see, since a missing builder has no signature to
# disagree with. `Meter` sat unwritten for a week for that reason.
_NO_CALLABLE = _builder_lists()[2]


def _python_callables_by_kind():
    """Maps each wire kind to the `clausters.defs.ugens` callable that builds
    it, read from the ``Ugen("Kind", ...)`` literal in the source rather than
    guessed from the function name (``in_`` -> ``In``, ``oscn`` -> ``OscN``)."""
    import ast
    import inspect

    from clausters.defs import ugens as U

    out = {}
    for name, fn in vars(U).items():
        if name.startswith("_") or not inspect.isfunction(fn):
            continue
        try:
            tree = ast.parse(inspect.getsource(fn).lstrip())
        except (OSError, SyntaxError):
            continue
        for node in ast.walk(tree):
            if (isinstance(node, ast.Call)
                    and isinstance(node.func, ast.Name) and node.func.id == "Ugen"
                    and node.args and isinstance(node.args[0], ast.Constant)):
                out.setdefault(node.args[0].value, fn)
    return out


def test_ugen_catalog_matches_the_python_callables():
    """`/ugen_query` is the server's own catalog; `clausters.defs.ugens` is the
    client's hand-written mirror of it. This is what keeps the two from
    drifting: for every kind whose Python signature maps 1:1 onto the wire, the
    input names and defaults must agree exactly."""
    import inspect
    import struct

    s = _embed_session_or_skip()
    try:
        catalog = s.server.query_ugens()
        assert catalog, "a synth-enabled server must report a catalog"
        by_kind = _python_callables_by_kind()

        checked = 0
        for u in catalog:
            fn = by_kind.get(u.name)
            if fn is None:
                # **A kind with no callable is the failure this cannot see
                # otherwise.** Everything below contrasts a signature against
                # the wire, and a builder that was never written has no
                # signature to disagree with -- so without this the check is
                # silent about the one drift that matters most, a UGen the
                # server grew that nobody can write.
                assert u.name in _NO_CALLABLE, (
                    f"{u.name} has no Python builder and is not declared as "
                    f"built another way -- the packages move together, so a "
                    f"kind the server grew needs one here too"
                )
                continue
            if u.name in _WIRE_ORDER_DIFFERS:
                continue
            params = [p for p in inspect.signature(fn).parameters.values()
                      if p.kind in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD)]
            assert [p.name for p in params] == [i.name for i in u.inputs], (
                f"{u.name}: Python names {[p.name for p in params]} but the "
                f"server names {[i.name for i in u.inputs]}"
            )
            for p, i in zip(params, u.inputs):
                if p.default is inspect.Parameter.empty:
                    continue
                # `None` is a client-side sentinel, not a value: the filter
                # builders take `rq=None` so that `q=` can be given instead and
                # the pair resolved together (see `_resonance`). The name
                # contrast above still covers those slots; only the number is
                # unavailable here.
                if p.default is None:
                    continue
                # The server's defaults are f32 and arrive widened, so 0.1
                # comes back as 0.10000000149...: compare at f32 precision.
                as_f32 = struct.unpack("f", struct.pack("f", float(p.default)))[0]
                assert as_f32 == i.default, (
                    f"{u.name}.{i.name}: Python default {p.default} != "
                    f"server default {i.default}"
                )
            checked += 1

        assert checked > 25, f"only contrasted {checked} kinds"

        # The exception list must be exact: every entry still exists in both
        # catalogs, so a renamed or removed kind cannot leave a stale excuse
        # behind that silently drops a UGen from the contrast.
        kinds = {u.name for u in catalog}
        for name in _WIRE_ORDER_DIFFERS:
            assert name in kinds, f"{name} is no longer in the server catalog"
            assert name in by_kind, f"{name} has no Python callable any more"
        # The same exactness for the other list, and the other way round: an
        # entry here must still be a live kind that still has no callable, so a
        # builder written later cannot leave its own excuse standing.
        for name in _NO_CALLABLE:
            assert name in kinds, f"{name} is no longer in the server catalog"
            assert name not in by_kind, (
                f"{name} has a Python callable now -- make it a builder in "
                f"the server's builder descriptions instead of an operator"
            )
        # A generated builder is the wire's row by construction, so only a
        # hand-written one can depart from it: an excuse naming any other kind
        # is stale.
        hand = _builder_lists()[1]
        for name in _WIRE_ORDER_DIFFERS:
            assert name in hand, (
                f"{name} is excused here but its builder is not a hand-written one"
            )
    finally:
        s.close()


def _run_script(body: str) -> str:
    """Runs `body` in a fresh interpreter and answers its stderr -- the exit
    warning below only exists at the end of a program, so it cannot be observed
    from inside this one."""
    import subprocess
    import sys

    done = subprocess.run([sys.executable, "-c", body], capture_output=True,
                          text=True, cwd=str(Path(__file__).resolve().parents[1]))
    assert done.returncode == 0, done.stderr
    return done.stderr


def test_a_score_left_on_a_clock_nobody_drove_says_so():
    # `Routine(f).play(session.clock)` only *schedules*: the clock's driver is
    # started by session.start()/run(), and offline by session.render(). A
    # program that never does either ends with its routines still queued, and
    # the failure looks exactly like silence -- no exception, nothing logged.
    queued = """
from clausters import Session
from clausters.base import Routine
s = Session.nrt()
def f():
    yield 1.0
Routine(f).play(s.clock)
"""
    assert "never started" in _run_script(queued)

    # Driven, so there is nothing to say -- and a queue built before the drive
    # is the normal shape, which is why the warning waits for the exit.
    assert "never started" not in _run_script(queued + "s.clock.render()\n")
