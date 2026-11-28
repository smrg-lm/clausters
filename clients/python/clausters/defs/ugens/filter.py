"""Filters, delays and smoothers: what a signal is put through.

One state-variable implementation stands behind every two-pole name, one delay
line behind the nine `delay`/`comb`/`allpass` forms (chosen by interpolation),
and the one-pole smoothers that make a control move instead of jump.

The nine delay forms also run over a **pool buffer** (`buf_delay_n` and the
rest): same interpolation, same feedback, same arithmetic; what differs is
where the line lives. A pool buffer's contents are addressable, so the delay
can be inspected, resampled, saved or played by another node while it runs --
the shared case, which is the whole reason these exist beside the private
family. No `max_delay`: the buffer's own frame count is the bound. The buffer
is **not** zeroed by the UGen (allocating and clearing it are yours), a missing
buffer or a channel it does not have plays silence, and `bufnum`/`chan` being
inputs means a line can be moved between buffers with a `node.set`.
"""

from .graph import ChannelList, Ugen, _channel_binop, _channel_unop, chans
from .osc import _partials
from ._generated.filter import *  # noqa: F403 -- the builders that mirror the wire

# ---- filters ----------------------------------------------------------------
#
# One state-variable implementation stands behind every two-pole name; the row
# chooses the tap mix. Resonance travels on the wire as ``rq`` (the reciprocal
# of Q), which is scsynth's contract and the parameter with the clean domain:
# ``rq = 0`` is infinite Q, representable exactly, where ``Q = 0`` would divide
# by zero. Because ``rq`` is awkward to *think* in, each resonant builder also
# accepts ``q=``; a constant folds here at graph-build time and a signal
# composes one reciprocal, which is nothing next to the filter it feeds.


def _resonance(rq, q):
    """Resolves the mutually exclusive ``rq`` / ``q`` pair into a wire ``rq``."""
    if q is None:
        return 1.0 if rq is None else rq
    if rq is not None:
        raise TypeError("give either rq or q, not both")
    if isinstance(q, (int, float)):
        if q == 0:
            raise ValueError("q must be non-zero; use rq=0 for infinite Q")
        return 1.0 / q
    return _channel_unop(q, "recip")


def rlpf(signal, freq=440.0, rq=None, *, q=None) -> Ugen:
    """Resonant lowpass. Give the resonance as ``rq`` (1/Q, 0 = infinite) or
    as ``q``; unity gain at DC."""
    return Ugen("RLPF", [signal, freq, _resonance(rq, q)])


def rhpf(signal, freq=440.0, rq=None, *, q=None) -> Ugen:
    """Resonant highpass; unity gain at Nyquist. Resonance as in `rlpf`."""
    return Ugen("RHPF", [signal, freq, _resonance(rq, q)])


def bpf(signal, freq=440.0, rq=None, *, q=None) -> Ugen:
    """Bandpass with **unity gain at the centre**; ``rq`` is its bandwidth
    ratio. Resonance as in `rlpf`."""
    return Ugen("BPF", [signal, freq, _resonance(rq, q)])


def brf(signal, freq=440.0, rq=None, *, q=None) -> Ugen:
    """Band reject (notch); unity gain in both passbands, a true null at
    ``freq``. Resonance as in `rlpf`."""
    return Ugen("BRF", [signal, freq, _resonance(rq, q)])


def resonz(signal, freq=440.0, rq=None, *, q=None) -> Ugen:
    """Resonator with unity gain at the peak.

    The same structure and parameterization as `bpf` -- sclang ships two
    historically distinct two-pole resonators that promise the same thing, and
    here one implementation carries both names.
    """
    return Ugen("Resonz", [signal, freq, _resonance(rq, q)])


def svf(signal, freq=440.0, rq=None, low=1.0, band=0.0, high=0.0, *,
        q=None) -> Ugen:
    """The state-variable filter with its three tap gains as **signal inputs**,
    so the response itself can be modulated.

    Every classic response is a mix of the three taps, and each of these is a
    valid argument triple:

    | response | ``low`` | ``band`` | ``high`` |
    |---|---|---|---|
    | lowpass | 1 | 0 | 0 |
    | bandpass (peak gain Q) | 0 | 1 | 0 |
    | bandpass (unity peak) | 0 | ``rq`` | 0 |
    | highpass | 0 | 0 | 1 |
    | notch | 1 | 0 | 1 |
    | peak | -1 | 0 | 1 |
    | allpass | 1 | ``-rq`` | 1 |

    Sweeping between them costs the mix and nothing else: the three taps come
    out of the same pair of integrator updates. See `svf_morph` for the
    one-knob version.
    """
    return Ugen("Svf", [signal, freq, _resonance(rq, q), low, band, high])


def svf_morph(pos):
    """The ``(low, band, high)`` gains for a continuous lowpass -> bandpass ->
    highpass sweep, to splat into `svf`: ``svf(sig, freq, rq, *svf_morph(p))``.

    ``pos`` runs 0 -> 1 -> 2 and may be a signal, so the response becomes an
    automation lane like any other. The ordering lives here rather than on the
    wire, where committing to one arbitrary sequence of responses would exclude
    every other (notch, peak, allpass are all reachable through `svf` itself).
    """
    def clamp01(x):
        return _channel_binop(_channel_binop(x, "max", 0.0), "min", 1.0)

    low = clamp01(_channel_binop(1.0, "sub", pos))
    high = clamp01(_channel_binop(pos, "sub", 1.0))
    # A triangle peaking at pos == 1: 1 - |pos - 1|.
    band = clamp01(
        _channel_binop(1.0, "sub", _channel_unop(_channel_binop(pos, "sub", 1.0), "abs"))
    )
    return low, band, high


# ---- delays -----------------------------------------------------------------
#
# One line implementation behind nine names, chosen by interpolation (``N``
# none, ``L`` linear, ``C`` cubic) and by feedback (none, comb, allpass).
#
# ``max_delay`` is **static**: it sizes the line the server allocates when the
# synth is built, so it cannot grow later and a `delaytime` past it is clamped.
# Left unset it follows a constant ``delaytime``, which is what you want for a
# fixed delay; a *modulated* delaytime has to state the longest it will reach.


def _line(kind, delaytime, max_delay):
    """The static ``max_delay`` field, defaulted from a constant delay time."""
    if max_delay is None:
        if not isinstance(delaytime, (int, float)):
            raise TypeError(
                f"{kind}: a modulated delaytime needs an explicit max_delay "
                "(it sizes the line, and the line is allocated once)"
            )
        max_delay = delaytime
    return {"max_delay": float(max_delay)}


def delay_n(signal, delaytime=0.2, *, max_delay=None) -> Ugen:
    """Pure delay, no interpolation: the delay is rounded to whole samples."""
    return Ugen("DelayN", [signal, delaytime],
                static=_line("DelayN", delaytime, max_delay))


def delay_l(signal, delaytime=0.2, *, max_delay=None) -> Ugen:
    """Pure delay with linear interpolation -- a fractional delay, at the cost of
    a gentle lowpass that deepens toward Nyquist (about -1.6 dB at 9 kHz on a
    half-sample delay)."""
    return Ugen("DelayL", [signal, delaytime],
                static=_line("DelayL", delaytime, max_delay))


def delay_c(signal, delaytime=0.2, *, max_delay=None) -> Ugen:
    """Pure delay with four-point cubic interpolation -- about -0.36 dB at 9 kHz
    where `delay_l` loses 1.6 dB. The one to modulate."""
    return Ugen("DelayC", [signal, delaytime],
                static=_line("DelayC", delaytime, max_delay))


def comb_n(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Feedback comb, no interpolation. ``decaytime`` is the time for the echo
    train to fall 60 dB **counting from the first echo**, which is the direct
    path and always comes back at full level. A negative decay time inverts
    alternate echoes; zero leaves a single echo."""
    return Ugen("CombN", [signal, delaytime, decaytime],
                static=_line("CombN", delaytime, max_delay))


def comb_l(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Feedback comb with linear interpolation. Decay as in `comb_n`."""
    return Ugen("CombL", [signal, delaytime, decaytime],
                static=_line("CombL", delaytime, max_delay))


def comb_c(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Feedback comb with cubic interpolation. Decay as in `comb_n`."""
    return Ugen("CombC", [signal, delaytime, decaytime],
                static=_line("CombC", delaytime, max_delay))


def allpass_n(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Schroeder allpass, no interpolation: the magnitude response is exactly
    flat and only the phase is shaped, which is what makes it the diffusion
    stage of a reverb. Decay as in `comb_n`."""
    return Ugen("AllpassN", [signal, delaytime, decaytime],
                static=_line("AllpassN", delaytime, max_delay))


def allpass_l(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Schroeder allpass with linear interpolation."""
    return Ugen("AllpassL", [signal, delaytime, decaytime],
                static=_line("AllpassL", delaytime, max_delay))


def allpass_c(signal, delaytime=0.2, decaytime=1.0, *, max_delay=None) -> Ugen:
    """Schroeder allpass with cubic interpolation -- the one to modulate."""
    return Ugen("AllpassC", [signal, delaytime, decaytime],
                static=_line("AllpassC", delaytime, max_delay))


# ---- banks -------------------------------------------------------------------


def klank(signal, freqs, amps=None, times=None, freqscale=1.0, freqoffset=0.0, decayscale=1.0) -> Ugen:
    """A bank of fixed resonators `signal` excites: one per entry of `freqs`,
    at `amps` (1 unless given), each ringing `times` seconds (1 unless given)
    to -60 dB; the frequencies times `freqscale` plus `freqoffset`, the times
    times `decayscale`. Read at the synth's start."""
    return Ugen("Klank", [signal, freqscale, freqoffset, decayscale, *_partials(freqs, amps, times, 1.0)])


# ---- smoothers --------------------------------------------------------------


def var_lag(signal, time=0.1, start=None) -> Ugen:
    """A straight line to each new value of `signal`, taking `time` seconds.

    Where `lag` approaches a new value and never quite reaches it, this
    arrives, in `time` and exactly; changing `time` partway rescales what is
    left of the line. `start` is where the output begins, and is the signal
    itself unless given -- a glide in from `start` when it is.
    """
    return Ugen("VarLag", [signal, time, signal if start is None else start])


def hilbert(signal) -> ChannelList:
    """`signal` as its analytic pair, two channels 90 degrees apart across
    the audio band: the real part and the imaginary. Their magnitude
    `sqrt(re^2 + im^2)` is the signal's envelope."""
    return chans(*(Ugen("Hilbert", [signal, c]) for c in (0.0, 1.0)))


def free_verb2(signal, signal2, mix=0.33, room=0.5, damp=0.5) -> ChannelList:
    """`free_verb` of a pair: both channels' reverberators fed their sum, the
    right's lines a little longer. Returns the pair."""
    return chans(*(Ugen("FreeVerb2", [signal, signal2, mix, room, damp, c]) for c in (0.0, 1.0)))


def gverb(signal, roomsize=10.0, revtime=3.0, damping=0.5, inputbw=0.5, spread=15.0,
          drylevel=1.0, earlyreflevel=0.7, taillevel=0.5, maxroomsize=300.0) -> ChannelList:
    """A room ``roomsize`` metres across whose tail falls 60 dB in
    ``revtime`` seconds: a feedback delay network with early reflections.
    ``damping`` lowpasses the tail and ``inputbw`` the input; ``spread`` sets
    the two outputs apart. ``maxroomsize`` is a constant that sizes the
    lines. Returns the pair."""
    return chans(*(Ugen("GVerb", [signal, roomsize, revtime, damping, inputbw, spread, drylevel,
                                  earlyreflevel, taillevel, maxroomsize, c]) for c in (0.0, 1.0)))


from ._generated import filter as _wire  # noqa: E402 -- its list, read below

#: **What this family names**: the builders written here, then the ones
#: generated from the server's catalog (`_generated`).
__all__ = [
    "rlpf",
    "rhpf",
    "bpf",
    "brf",
    "resonz",
    "svf",
    "svf_morph",
    "delay_n",
    "delay_l",
    "delay_c",
    "comb_n",
    "comb_l",
    "comb_c",
    "allpass_n",
    "allpass_l",
    "allpass_c",
    "klank",
    "var_lag",
    "hilbert",
    "free_verb2",
    "gverb",
]
__all__ += _wire.__all__
