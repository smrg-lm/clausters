"""C2 base-layer tests.

The headline is the destination-swap seam: one routine + clock produces an NRT
score (rendered to audio) just by giving the **Server** an ``OscNrtInterface``
(C4: the clock only times; the Server emits). The rest unit-tests builtins
(native, f32), the operator-overloading base, the stream/routine protocol and
the native-backed clock math.
"""

import time

import pytest

from clausters.base.timebase import LogicalTimebase
from clausters.base import builtins as B
from clausters.base import (
    AbstractObject,
    OscNrtInterface,
    OscTcpInterface,
    Routine,
    StopStream,
    TempoClock,
)
from clausters.defs import Server


def _ffi_or_skip():
    try:
        from clausters import _native
        _native.lib()
    except OSError as e:
        pytest.skip(f"clausters-ffi not built: {e}")


# ---- builtins: scalar + list, f32 via the core ----

def test_builtins_scalar_and_list():
    _ffi_or_skip()
    assert B.add(1.5, 2.0) == pytest.approx(3.5)
    assert B.mul([1.0, 2.0, 3.0], 2.0) == [2.0, 4.0, 6.0]
    # two lists, cyclic extension of the shorter one (sc3 semantics)
    assert B.add([10.0, 20.0, 30.0, 40.0], [1.0, 2.0]) == [11.0, 22.0, 31.0, 42.0]
    assert B.sqrt([9.0, 16.0]) == [3.0, 4.0]


def test_builtins_are_f32_not_python_float():
    _ffi_or_skip()
    # 0.1 + 0.2 in f32 differs from Python's f64 0.30000000000000004; the
    # client matches the server because it rounds through the core.
    assert B.add(0.1, 0.2) != 0.1 + 0.2


def test_music_helpers():
    # Now computed through the core (f32), so they need the FFI like the rest.
    _ffi_or_skip()
    assert B.midicps(69) == pytest.approx(440.0)
    assert B.dbamp(0.0) == pytest.approx(1.0)
    assert B.cpsmidi(440.0) == pytest.approx(69.0)
    assert B.cpsoct(B.octcps(5.0)) == pytest.approx(5.0, abs=1e-4)


def test_perceptual_scales_round_trip_and_take_a_sequence():
    # `cpsmel`/`cpsbark` and their inverses: not unary ops, so f64 out of
    # `clausters_core::analysis::scale` -- which is why the round trip is exact rather
    # than approximate to f32.
    _ffi_or_skip()
    assert B.cpsmel(1000.0) == pytest.approx(1000.0, abs=0.1)
    assert B.cpsbark(1000.0) == pytest.approx(8.53, abs=0.05)
    assert B.melcps(B.cpsmel(440.0)) == pytest.approx(440.0)
    assert B.barkcps(B.cpsbark(440.0)) == pytest.approx(440.0)
    # zero hertz is -0.53 bark, the formula and not an error
    assert B.cpsbark(0.0) == pytest.approx(-0.53, abs=1e-2)
    # a sequence in, a sequence out, like every other builtin
    assert B.cpsmel([100.0, 1000.0]) == pytest.approx([B.cpsmel(100.0), 1000.0], abs=0.1)


def test_extended_ops_s3():
    # S3: the new opcodes reach the core and compute the expected values.
    _ffi_or_skip()
    assert B.hypot(3.0, 4.0) == pytest.approx(5.0)
    assert B.clip2(5.0, 1.0) == pytest.approx(1.0)
    assert B.absdif(2.0, 5.0) == pytest.approx(3.0)
    assert B.squared(3.0) == pytest.approx(9.0)
    assert B.reciprocal(4.0) == pytest.approx(0.25)
    assert B.sign(-2.0) == pytest.approx(-1.0)
    assert B.round(1.3, 0.5) == pytest.approx(1.5)
    assert B.sumsqr([1.0, 2.0], [2.0, 1.0]) == [pytest.approx(5.0), pytest.approx(5.0)]


def test_scsynth_operators_and_two_bounds():
    # The operators taken from scsynth's table, and clip/wrap/fold between two
    # bounds -- the general form of clip2/wrap2/fold2.
    _ffi_or_skip()
    assert B.idiv(-7.0, 2.0) == -4.0
    assert B.roundup(1.1, 0.5) == 1.5
    assert B.urshift(-1.0, 28.0) == 15.0
    assert B.amclip(3.0, -1.0) == 0.0 and B.amclip(3.0, 2.0) == 6.0
    assert B.scaleneg(-1.0, 0.5) == -0.5 and B.scaleneg(2.0, 0.5) == 2.0
    assert B.firstarg(3.0, 9.0) == 3.0
    assert B.bitnot(5.0) == -6.0
    assert B.hanwindow([0.0, 0.5, 1.5]) == [0.0, 1.0, 0.0]
    assert B.welwindow(0.5) == 1.0
    assert B.triwindow([0.25, 0.75]) == [0.5, 0.5]
    assert B.rectwindow([-0.1, 0.5]) == [0.0, 1.0]
    assert B.ramp([-1.0, 0.25, 2.0]) == [0.0, 0.25, 1.0]
    assert B.scurve(0.5) == 0.5
    assert B.clip([5.0, -5.0, 2.0], 1.0, 3.0) == [3.0, 1.0, 2.0]
    assert B.wrap(3.5, 1.0, 3.0) == 1.5
    assert B.fold(3.5, 1.0, 3.0) == 2.5
    # A sequence of bounds extends cyclically like any other operand.
    assert B.clip(2.0, [0.0, 2.5], 3.0) == [2.0, 2.5]
    # The symmetric operators are the special case -b..b.
    for x in (-3.3, -0.4, 0.9, 2.7):
        assert B.wrap(x, -1.25, 1.25) == B.wrap2(x, 1.25)
        assert B.fold(x, -1.25, 1.25) == B.fold2(x, 1.25)
        assert B.clip(x, -1.25, 1.25) == B.clip2(x, 1.25)


def test_numeric_functions_and_scales():
    # sclang's functions that are not operators, in f64 through the core.
    _ffi_or_skip()
    import math
    assert B.degrad(180.0) == pytest.approx(math.pi)
    assert B.raddeg(math.pi) == pytest.approx(180.0)
    assert B.cbrt(-27.0) == pytest.approx(-3.0)
    assert B.erf(0.0) == 0.0 and B.tgamma(5.0) == pytest.approx(24.0)
    assert B.zapgremlins([1e-20, 0.5, math.inf]) == [0.0, 0.5, 0.0]
    assert (B.wrap1(1.25), B.fold1(1.25)) == (-0.75, 0.75)
    assert (B.even(4), B.odd(4), B.graycode(5)) == (True, False, 7)
    assert B.nextpoweroftwo(8) == 8.0 and B.nextpoweroftwo(9) == 16.0
    assert B.previouspowerof(9, 2) == 8.0 and B.nextpowerofthree(9) == 9.0
    assert B.moddif(0.9, 0.1) == pytest.approx(0.2)
    assert B.snap(1.02) == 1.0 and B.snap(1.2) == 1.2
    assert B.softround(1.2, strength=0.5) == pytest.approx(1.1)
    assert B.gausscurve(0.0) == 1.0
    assert B.calcfeedback(1.0, 1.0) == pytest.approx(0.001)
    assert B.bilin([0.25, 0.75], 0.5, 0.0, 1.0, 10.0, 0.0, 100.0) == [5.0, 55.0]
    assert B.besselj(0, 0.0) == 1.0
    major = [0, 2, 4, 5, 7, 9, 11]
    assert B.degkey([0, 2, 7, -1], major) == [0.0, 4.0, 12.0, -1.0]
    assert B.degkey(1.1, major) == 3.0
    assert B.keydeg(3, major) == 1.5
    assert B.nearestinscale(6, major) == 7.0
    assert B.nearestinlist(3.4, [1, 3, 7]) == 3.0
    assert B.exp10(2.0) == 100.0
    assert B.degree_to_midinote(0, 0, 5, 0, major) == 60.0


def test_list_functions():
    # sclang's functions over a whole list, in f64 through the core.
    _ffi_or_skip()
    assert B.blend(1.0, 3.0, 0.25) == 1.5
    assert B.blend([0.0, 10.0], [4.0, 20.0, 30.0]) == [2.0, 15.0, 15.0]
    assert B.blendat([0, 10, 20, 30], 1.25) == 12.5
    assert B.blendat([0, 10, 20, 30], 3.5, "wrap") == 15.0
    assert B.blendat([0, 10, 20, 30], 3.5, "fold") == 25.0
    assert B.normalize([2, 4, 3]) == [0.0, 1.0, 0.5]
    assert B.normalizesum([1, 3]) == [0.25, 0.75]
    assert B.integrate([1, 2, 3]) == [1.0, 3.0, 6.0]
    assert B.differentiate([1, 3, 6]) == [1.0, 2.0, 3.0]
    assert B.resamp1([0, 10], 5) == [0.0, 2.5, 5.0, 7.5, 10.0]
    assert B.resamp0([0, 10, 20], 5) == [0.0, 10.0, 10.0, 20.0, 20.0]
    assert B.indexinbetween([1, 3, 7], 5) == 1.5
    assert B.indexofgreaterthan([1, 3, 7], 2) == 1
    assert B.indexofgreaterthan([1, 3, 7], 9) is None
    table = B.asrandomtable([1, 2, 4, 2, 1], 16)
    assert len(table) == 16 and all(0.0 <= v <= 1.0 for v in table)


def test_the_reshaping_functions_take_any_items():
    # sclang's Array functions that reorder, repeat or unfold a list; the order
    # is the core's over the indices, so the items need not be numbers.
    _ffi_or_skip()
    assert B.mirror([1, 2, 3]) == [1, 2, 3, 2, 1]
    assert B.mirror1(["a", "b", "c"]) == ["a", "b", "c", "b"]
    assert B.mirror2("ab") == ["a", "b", "b", "a"]
    assert B.stutter([1, 2], 3) == [1, 1, 1, 2, 2, 2]
    assert B.rotate([1, 2, 3]) == [3, 1, 2] and B.rotate([1, 2, 3], -1) == [2, 3, 1]
    assert B.pyramid([1, 2, 3]) == [1, 1, 2, 1, 2, 3]
    assert B.pyramid([1, 2, 3], 2) == [3, 2, 3, 1, 2, 3]
    assert B.pyramidg([1, 2, 3], 5) == [[1], [1, 2], [1, 2, 3], [1, 2], [1]]
    assert B.mirror([]) == [] and B.pyramidg([]) == []


def test_sputter_stammers_under_the_seed():
    _ffi_or_skip()
    from clausters import sputter
    from clausters.base.main import main

    main.seed(9)
    a = sputter(["a", "b", "c", "d"], 0.5, 20)
    main.seed(9)
    assert sputter(["a", "b", "c", "d"], 0.5, 20) == a
    assert a[0] == "a" and a[-1] == "d" and sorted(set(a)) == ["a", "b", "c", "d"]
    assert sputter([1, 2, 3], 0.0) == [1, 2, 3]
    assert sputter([1, 2, 3], 1.0, 4) == [1, 1, 1, 1]


def test_table_draws_and_scramble_come_from_the_context():
    _ffi_or_skip()
    from clausters import scramble, tablerand
    from clausters.base.main import main
    table = B.asrandomtable([1, 2, 4, 2, 1], 16)
    main.seed(5)
    a = [tablerand(table) for _ in range(4)], scramble("abcdef")
    main.seed(5)
    assert a == ([tablerand(table) for _ in range(4)], scramble("abcdef"))
    assert sorted(a[1]) == list("abcdef")


def test_smoothing_windows_s8():
    # S8: the FFT-chain windows are the shared core, exposed for binary parity
    # (same shape the server's FFT/IFFT applies).
    _ffi_or_skip()
    import math
    from clausters import _native

    n = 64
    hann = _native.window(_native.Window.HANN, n)
    assert len(hann) == n
    # Periodic Hann: starts at 0, symmetric, in [0, 1].
    assert hann[0] == pytest.approx(0.0, abs=1e-6)
    for i in range(1, n // 2):
        assert hann[i] == pytest.approx(hann[n - i], abs=1e-6)
    for k in range(n):
        assert hann[k] == pytest.approx(0.5 - 0.5 * math.cos(2 * math.pi * k / n), abs=1e-6)
    # Rectangular is all ones; an unknown type falls back to Hann (like the server).
    assert list(_native.window(_native.Window.RECTANGULAR, 8)) == [1.0] * 8
    assert list(_native.window(999, n)) == list(hann)


# ---- absobject: operator overloading dispatches by selector ----

class _Recorder(AbstractObject):
    """Records the composed expression instead of evaluating it."""

    def __init__(self, tag):
        self.tag = tag

    def _compose_unop(self, selector):
        return _Recorder((selector, self.tag))

    def _compose_binop(self, selector, other):
        return _Recorder((selector, self.tag, other))

    def _rcompose_binop(self, selector, other):
        return _Recorder((selector, other, self.tag))

    def _compose_narop(self, selector, *args):
        return _Recorder((selector, self.tag, args))


def test_operator_overloading_uses_selectors():
    x = _Recorder("x")
    assert (x + 1).tag == ("add", "x", 1)
    assert (2 * x).tag == ("mul", 2, "x")  # reflected
    assert (-x).tag == ("neg", "x")
    assert x.midicps().tag == ("midicps", "x")
    assert x.max(3).tag == ("max", "x", 3)


# ---- stream / routine ----

def test_routine_yields_and_finishes():
    def counter(_):
        yield 1
        yield 2
        yield 3

    r = Routine(counter)
    assert [r.next(), r.next(), r.next()] == [1, 2, 3]
    with pytest.raises(StopStream):
        r.next()
    r.reset()
    assert r.next() == 1


def test_routine_receives_inval_on_resume():
    seen = []

    def echo(first):
        got = first
        while True:
            got = yield got
            seen.append(got)

    r = Routine(echo)
    assert r.next("a") == "a"      # initial arg flows through
    assert r.next("b") == "b"      # sent into the yield
    assert seen == ["b"]


# ---- clock math (native-backed) ----

def test_clock_beat_second_math():
    _ffi_or_skip()
    clk = TempoClock(tempo=2.0)  # 2 beats/s
    assert clk.beats2secs(2.0) == pytest.approx(1.0)
    assert clk.secs2beats(1.0) == pytest.approx(2.0)


def test_clock_bar_beat_reads_the_grid():
    _ffi_or_skip()
    clk = TempoClock(tempo=2.0)
    # An explicit position: beat 9.5 on a 4-beat bar (0-based reads).
    assert clk.bar(4.0, beats=9.5) == pytest.approx(2.0)
    assert clk.beat_in_bar(4.0, beats=9.5) == pytest.approx(1.5)
    # Without a position it reads the clock's current beat (0 while stopped).
    assert clk.bar(4.0) == pytest.approx(0.0)


def test_set_tempo_pins_the_instant():
    """A tempo change must not move the music that already happened: the beat
    the clock is on keeps mapping to the second it already mapped to."""
    _ffi_or_skip()
    clk = TempoClock(tempo=2.0, timebase=LogicalTimebase())          # 2 beats/s -> beat 8 is second 4
    seen = {}

    def change():
        seen["at"] = clk.beats()
        seen["before"] = clk.beats2secs(seen["at"])
        clk.set_tempo(1.0)
        seen["after"] = clk.beats2secs(seen["at"])

    clk.sched_abs(8.0, change)
    clk.render()

    assert seen["at"] == pytest.approx(8.0)
    assert seen["before"] == pytest.approx(4.0)
    assert seen["after"] == pytest.approx(seen["before"])   # no discontinuity
    # ...and from there the new tempo governs: one beat is now one second.
    assert clk.beats2secs(9.0) == pytest.approx(5.0)


def test_a_tempo_change_leaves_the_beats_before_it_convertible():
    """The other half of pinning the instant, and what a single anchor could not
    do: after the change, the beats **before** it still report the seconds they
    actually fell on.

    The clock never asks -- it only reads its own now -- but a view of the structure
    asks constantly, and a clock that extrapolated its current slope backwards
    would answer that beat 4 happened at a second it did not.
    """
    _ffi_or_skip()
    clk = TempoClock(tempo=1.0, timebase=LogicalTimebase())

    def change():
        clk.set_tempo(2.0)

    clk.sched_abs(8.0, change)
    clk.render()
    assert clk.beats2secs(8.0) == pytest.approx(8.0)   # the pinned instant
    assert clk.beats2secs(4.0) == pytest.approx(4.0)   # before it: unchanged
    assert clk.beats2secs(12.0) == pytest.approx(10.0)  # after it: the new tempo
    # And the inverse holds across the breakpoint, both sides.
    assert clk.secs2beats(4.0) == pytest.approx(4.0)
    assert clk.secs2beats(10.0) == pytest.approx(12.0)


def test_the_conversions_are_the_affine_ones_while_one_tempo_governs():
    """The map is an addition, not a replacement: with a single tempo it
    computes the expression this clock always computed, term for term -- not a
    close number."""
    _ffi_or_skip()
    from clausters import _native

    for tempo in (1.0, 2.0, 0.75):
        clk = TempoClock(tempo=tempo)
        for b in (0.0, 1.0, 7.25, 100.0):
            assert clk.beats2secs(b) == _native.beats_to_secs(tempo, 0.0, 0.0, b)
            assert clk.secs2beats(b) == _native.secs_to_beats(tempo, 0.0, 0.0, b)


def test_a_tempo_ramp_lasts_the_integral_and_not_an_average():
    """An accelerando's length is a logarithm of the tempo ratio. Averaging the
    two tempos is the plausible wrong answer, and it is wrong by seconds."""
    _ffi_or_skip()
    import math

    clk = TempoClock(tempo=1.0)
    clk.set_tempo(2.0, over=4.0)                   # 1 -> 2 beats/s over 4 beats
    assert clk.beats2secs(4.0) == pytest.approx(math.log(2.0) / 0.25)
    assert clk.beats2secs(4.0) != pytest.approx(4.0 / 1.5)
    # After the ramp the tempo it reached governs.
    assert clk.map.tempo_at(6.0) == pytest.approx(2.0)


def test_the_tempo_is_the_one_sounding_and_not_the_ramps_destination():
    """`clock.tempo` reads the map at the current beat, so inside a ramp it is
    the tempo reached so far -- not the one being ramped to, which is what the
    affine cache holds and what this used to report."""
    _ffi_or_skip()
    clk = TempoClock(tempo=1.0)
    clk.set_tempo(2.0, over=8.0)               # 1 -> 2 bps over beats 0..8
    assert clk.tempo == pytest.approx(1.0), "at beat 0 the ramp has not moved"
    assert clk.map.tempo_at(4.0) == pytest.approx(1.5), "half way is half way"
    assert clk.map.last()[2] == pytest.approx(2.0), "the destination is the map's"

    # A constant tempo is unchanged, which is the whole of the non-regression:
    # with no ramp anywhere the property answers exactly what it always did.
    clk = TempoClock(tempo=2.5)
    assert clk.tempo == pytest.approx(2.5)
    clk.set_tempo(4.0)
    assert clk.tempo == pytest.approx(4.0)


def test_one_tempo_verb_spells_a_step_a_ramp_a_shape_and_an_envelope():
    """`set_tempo` is the whole gesture: no `over` is a step, `over` is a shape
    over a stretch, `unit` says what that stretch measures, and an envelope
    writes the lot in one call."""
    _ffi_or_skip()
    import math
    from clausters.defs.ugens.env import Env

    clk = TempoClock(tempo=1.0)
    clk.set_tempo(2.0)
    assert len(clk.map) == 1 and clk.tempo == pytest.approx(2.0)

    # An extent in seconds lands on the second it asked for -- solved, not
    # searched: db = dt / K, exact for every shape.
    clk = TempoClock(tempo=1.0)
    clk.set_tempo(4.0, over=3.0, unit="seconds")
    end = clk.map.segment(1)[0]
    assert clk.map.secs_at(end) == pytest.approx(3.0)
    assert end == pytest.approx(3.0 * (4.0 - 1.0) / math.log(4.0))

    # A geometric ramp is a different curve, not a different spelling of one.
    clk = TempoClock(tempo=1.0)
    clk.set_tempo(4.0, over=8.0, curve="exp")
    assert clk.map.secs_at(8.0) == pytest.approx(4.328085122667)
    assert clk.map.secs_at(8.0) != pytest.approx(3.6967849629863747)  # the straight one

    # "secs" is the same unit said another way, and a typo is refused rather
    # than quietly measured on the other axis.
    short = TempoClock(tempo=1.0)
    short.set_tempo(4.0, over=3.0, unit="secs")
    assert short.map.segment(1)[0] == pytest.approx(end)
    with pytest.raises(ValueError, match="unknown time unit"):
        short.set_tempo(2.0, over=1.0, unit="second")

    # A curvature of zero is the straight ramp, so the knob is continuous.
    a, b = TempoClock(tempo=1.0), TempoClock(tempo=1.0)
    a.set_tempo(4.0, over=8.0, curve=0.0)
    b.set_tempo(4.0, over=8.0)
    assert a.map.secs_at(8.0) == b.map.secs_at(8.0)

    # An envelope: finite duration, and what it reached simply holds.
    clk = TempoClock(tempo=1.0)
    clk.set_tempo(Env([1.0, 2.0, 2.0, 0.5], [4.0, 8.0, 2.0], curve="lin"))
    assert len(clk.map) == 4
    assert clk.map.segment(3)[0] == pytest.approx(14.0)
    assert clk.map.tempo_at(1_000.0) == pytest.approx(0.5)

    # A gate has nothing to mean for a tempo, so it is refused, not ignored.
    with pytest.raises(ValueError, match="finite duration"):
        clk.set_tempo(Env.adsr())


def test_a_clock_built_under_a_session_belongs_to_it():
    """A clock adopts the ambient session at construction, on the session's
    timebase, and the session keeps it and closes it. That back-reference is the only thing an ambient play can
    follow from inside a routine: a routine runs on its clock's thread, and
    `Session.activate` is thread-local."""
    _ffi_or_skip()
    from clausters import Session

    session = Session.nrt().activate()
    try:
        extra = [TempoClock(tempo=2.0) for _ in range(3)]
        assert [c.session for c in extra] == [session] * 3
        assert session.clocks == (session.clock, *extra)
        assert session.clocks[0] is session.clock, "the default is the first"

        # Each is on the session's timebase, and stays with the session it was
        # made in: another session refuses it.
        assert all(c.timebase is session.timebase for c in extra)
        other = Session.nrt()
        with pytest.raises(ValueError, match="another session"):
            other.adopt(extra[0])
        assert extra[0].session is session

        # The default cannot be released -- a session without one has no answer
        # for `play`.
        with pytest.raises(ValueError, match="default clock"):
            session.release(session.clock)
        session.release(extra[1])
        assert extra[1].session is None
        assert all(held is not extra[1] for held in session.clocks)
    finally:
        session.deactivate()

    # With no session ambient a clock belongs to nobody, as before.
    assert TempoClock(tempo=1.0).session is None


def test_one_sample_clock_reader_serves_every_clock_on_a_server():
    """There is one sample counter, so there is one model of it: a server builds
    its reader once and hands the same one to every clock on its samples, and
    `release_sample_clock` is what lets it go."""
    _ffi_or_skip()
    from clausters.defs import Server

    server = Server()
    reader = server.sample_clock()
    assert server.sample_clock() is reader, "one reader, built once"

    server.release_sample_clock()
    assert server._sample_clock is None
    assert server.sample_clock() is not reader, "released, so the next is fresh"
    server.release_sample_clock()


def test_stop_holds_the_beat_and_start_resumes_it():
    """`stop`/`start` is a transport, not a reset: the beat is held while
    stopped and picked up on restart, so what is still queued keeps its place
    in the music (`clear` is what drops it)."""
    _ffi_or_skip()
    clk = TempoClock(tempo=4.0)          # 4 beats/s: a beat every 0.25 s
    clk.start()
    try:
        time.sleep(0.3)
        clk.stop()
        held = clk.beats()
        assert held == pytest.approx(1.2, abs=0.3)

        time.sleep(0.2)
        assert clk.beats() == pytest.approx(held), "a stopped clock does not run"

        clk.start()
        assert clk.beats() == pytest.approx(held, abs=0.1)
        # The wall-clock origin moved with it, so the held beat still maps to
        # now -- which is what keeps a bundle's timetag honest across a stop.
        assert clk.beats2secs(clk.beats()) == pytest.approx(
            time.time() - clk.start_time, abs=0.1
        )
    finally:
        clk.stop()


def test_a_queued_routine_survives_a_stop_and_restart():
    _ffi_or_skip()
    clk = TempoClock(tempo=8.0)          # a beat every 0.125 s
    woke = []

    def tick():
        woke.append(clk.beats())
        return 1.0                       # once per beat

    clk.sched(0.0, tick)
    clk.start()
    try:
        time.sleep(0.3)
        clk.stop()
        during = len(woke)
        assert during >= 2

        time.sleep(0.3)
        assert len(woke) == during, "a stopped clock resumes nothing"

        clk.start()
        time.sleep(0.3)
        assert len(woke) > during, "the queued routine picked up where it was"
    finally:
        clk.stop()


def test_tcp_interface_constructs_and_frames():
    # C8: no longer a stub. It constructs without connecting and frames an OSC
    # packet with a 4-byte big-endian length prefix (full framing/reassembly
    # coverage is in tests/test_tcp.py).
    iface = OscTcpInterface(host="127.0.0.1", port=57110)
    assert iface.time_mode == "unix"
    framed = iface._frame(b"abcdef")
    assert framed == (6).to_bytes(4, "big") + b"abcdef"


# ---- the seam: one routine -> NRT score -> render ----

def test_routine_renders_through_nrt_interface():
    _ffi_or_skip()
    # The Server owns the interface and emits; the clock only times. Swap the
    # interface for an OscUdpInterface and the same routine plays live.
    server = Server(interface=OscNrtInterface())
    clock = TempoClock(tempo=2.0, timebase=LogicalTimebase())

    def arpeggio():  # finds its clock via main.current_routine; emits via the server
        for i, freq in enumerate([262.0, 330.0, 392.0, 523.0, 659.0]):
            node = 1000 + i
            server.send_bundle(("/synth_new", "default", node, 1, 0, "freq", freq, "amp", 0.2))
            server.send_bundle(("/node_free", node), delay_beats=0.9)
            yield 1.0
        server.send_bundle(("/node_free", 0))  # closes the render

    clock.play(Routine(arpeggio))
    clock.render()  # drain the queue logically; routine fills the score

    assert len(server.interface.score.bundles) > 5  # five notes + frees + close
    try:
        _st0 = server.render(sample_rate=48_000.0, channels=2)
        samples, frames = _st0.samples, _st0.frames
    except (OSError, RuntimeError, AttributeError) as e:
        pytest.skip(f"embed library not built/usable: {e}")
    assert frames > 0
    assert max(abs(s) for s in samples) > 0.0


if __name__ == "__main__":
    import traceback

    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            try:
                fn()
                print(f"ok   {name}")
            except BaseException as e:  # noqa: BLE001 -- smoke harness
                kind = type(e).__name__
                skip = kind in ("Skipped", "OutcomeException")
                print(f"{'skip' if skip else 'FAIL'} {name}: {e}")
                if not skip:
                    traceback.print_exc()


def test_the_score_interface_renders_and_reports_the_take():
    """The interface owns the score, so it owns the render: `Server.render`
    only forwards to it. Rendering through it directly is the same contract --
    a `RenderStats`, carrying the seed the render drew. (That the seed replays
    a *noisy* take is test_render_verb's job; this scene has no noise in it.)"""
    _ffi_or_skip()
    from clausters.render import RenderStats

    def scored():
        # Straight onto the interface: no clock in play, the times *are* the
        # score's seconds.
        nrt = OscNrtInterface()
        nrt.send_bundle(None, 0.0,
                        ("/synth_new", "default", 1000, 1, 0, "freq", 440.0, "amp", 0.2))
        nrt.send_bundle(None, 0.05, ("/node_free", 1000))
        return nrt

    try:
        take = scored().render(sample_rate=48_000.0, channels=1)
    except (OSError, RuntimeError, AttributeError) as e:
        pytest.skip(f"embed library not built/usable: {e}")
    assert isinstance(take, RenderStats)
    assert take.frames > 0 and take.samples is not None
    assert take.seed != 0, "the render reports the seed it drew"
    assert scored().render(sample_rate=48_000.0, channels=1).seed != take.seed

    again = scored().render(sample_rate=48_000.0, channels=1, seed=take.seed)
    assert again.seed == take.seed, "a given seed is the one reported back"
