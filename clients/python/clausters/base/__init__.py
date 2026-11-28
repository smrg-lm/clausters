"""Base layer (port of ``sc3/base``).

The base layer:

- `builtins` -- numeric ops on scalars/lists, dispatched to
  the native core (f32, server-equivalent).
- `absobject` -- `AbstractObject`, the operator
  overloading base.
- `stream` -- `Stream`/`Routine` (the
  ``yield`` coroutine layer).
- `clock` -- `TempoClock` (native-backed, RT + NRT
  drives).
- `time` -- the beat<->second map (`TempoMap`) and the beat-grid and
  sample-axis conversions: the questions about time a clock is not needed to
  answer.
- `environment` -- `Environment`, an isolated place to make sound (server +
  random context); the base of both the default session and `Session`.
- `main` -- the default session (`main`), the ambient `Environment` and the
  process-wide execution registry.
- `rand` -- the random context: one seedable source (``main.seed`` +
  per-routine derived generators) behind every random value in the library.
- `netaddr` -- `NetAddr`, a target's host and port.
- `moment` -- `Moment`, when something is happening (a clock and an exact
  beat on it).
- `destination` -- `Destination` and `OscDestination`: where OSC goes, and how
  a `Moment` becomes wire time.
- `_oscinterface` / `_midiinterface`
  -- the RT/NRT destination interfaces.
- `_osclib` -- the OSC wire, through the core's codec.
"""

from .absobject import AbstractObject
from .appclock import AppClock
from .clock import TempoClock
from .time import TempoMap
from .destination import Destination, OscDestination
from .environment import Environment, RandomContext
from .ids import IdShare, WHOLE as WHOLE_SHARE, share_of
from .main import Main, main
from .moment import Moment
from .netaddr import NetAddr
# Every draw but `rand` itself: binding that name here would hide the module it
# lives in, which is `clausters.base.rand`. The function is `clausters.rand`.
from .rand import (
    Rng, betarand, bilinrand, cauchy, choose, coin, current_rng, exprand, gauss,
    hprand, irand, irand2, irrand, linrand, lprand, meanrand, poisson, rand2,
    rrand, scramble, seed, spawn_rng, sputter, sum3rand, tablerand, wchoose,
)
from .stream import FunctionStream, Routine, Stream, StopStream, YieldAndReset
from .timebase import (LogicalTimebase, ManualTimebase, MonotonicTimebase,
                       SampleClockTimebase, Timebase)
from ._midiinterface import (
    MidiNrtInterface,
    MidiReceiver,
    MidiRtInterface,
    MidiScore,
    MidiServer,
    parse_midi,
)
from ._oscinterface import (
    OscEmbedInterface,
    OscShmInterface,
    OscInterface,
    OscNrtInterface,
    OscReceiver,
    OscScore,
    OscTcpInterface,
    OscUdpInterface,
    OscWsInterface,
)

__all__ = [
    "AbstractObject",
    "AppClock",
    "TempoClock",
    "TempoMap",
    "Timebase",
    "MonotonicTimebase",
    "LogicalTimebase",
    "ManualTimebase",
    "SampleClockTimebase",
    "Environment",
    "RandomContext",
    "IdShare",
    "WHOLE_SHARE",
    "share_of",
    "Main",
    "main",
    "Moment",
    "NetAddr",
    # the random context: the stream type, the root seeding verb, the two
    # context readers, and the draws (the raw ones included, which is what
    # `base` is for)
    "Rng",
    "seed",
    "current_rng",
    "spawn_rng",
    "rand2",
    "rrand",
    "exprand",
    "linrand",
    "bilinrand",
    "sum3rand",
    "coin",
    "gauss",
    "irand",
    "irand2",
    "irrand",
    "choose",
    "wchoose",
    "tablerand",
    "scramble",
    "sputter",
    "lprand",
    "hprand",
    "meanrand",
    "betarand",
    "cauchy",
    "poisson",
    "Destination",
    "OscDestination",
    "Stream",
    "Routine",
    "FunctionStream",
    "StopStream",
    "YieldAndReset",
    "OscInterface",
    "OscUdpInterface",
    "OscTcpInterface",
    "OscWsInterface",
    "OscNrtInterface",
    "OscEmbedInterface",
    "OscShmInterface",
    "OscReceiver",
    "OscScore",
    "MidiRtInterface",
    "MidiNrtInterface",
    "MidiReceiver",
    "MidiScore",
    "MidiServer",
    "parse_midi",
]
