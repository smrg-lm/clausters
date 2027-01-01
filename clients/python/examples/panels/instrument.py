#!/usr/bin/env python3
"""A window that plays: controls bound to a synth, a keyboard, and typed messages.

What a hand does in a window reaches the server in two ways. A control **bound**
to a node sends its value there by itself, and the program is not asked; anything
else arrives in the program, which does what it likes with it:

- a synth's controls drawn from its def, and bound;
- their undo, a window's own;
- a piano keyboard, each key a synth;
- a field that sends the OSC message typed in it.

Needs a display and a sound card. Run it cell by cell (``# %%``) or whole::

    python clients/python/examples/panels/instrument.py
"""

# %%
import sys
import time

from clausters import Session, Synth, SynthDef
from clausters.defs import DoneAction, Env, control, env_gen, out, sine
from clausters.defs.ugens import pan2
from clausters.gui import button, knob, label, number, piano, slider, text, view

FREQ = control("freq", 440.0, min=220.0, max=880.0, warp="exp", unit="Hz")
AMP = control("amp", 0.2, min=0.0, max=0.5)
session = Session.live().activate()
session.gui()

# %% [markdown]
# ## Controls bound to a synth
# A control of a def is a control of a window too: a knob given one has its name,
# its range and its first value. `bind` ties the whole window to a synth, by those
# names. A button over a gate holds the note while it is held, and one over a
# trigger fires once.

# %%
GATE = control("gate", 0.0)
FIRE = control("fire", 0.0, rate="tr")

held = env_gen(Env.asr(0.02, 1.0, 0.4), gate=GATE)
blip = env_gen(Env.perc(0.005, 0.35), gate=FIRE)
SynthDef("instrument_tone", out(0, pan2(sine(FREQ) * (held + blip) * AMP))).send()
synth = Synth("instrument_tone")

bound = view(
    knob(FREQ), slider(AMP), button(GATE, label="hold"), button(FIRE, mode="press", label="fire"),
    title="Bound", w=420, h=240, layout="row").open()
bound.bind(synth)
print("bound:", bound.controls)

synth.set({"fire": 1.0})
time.sleep(0.5)

# %% [markdown]
# ## A window's undo
# With `history` a window keeps what the hand did to its controls, and Ctrl+Z walks
# it back: what is bound follows. Two controls over one parameter are one value in
# it. What the program sets is not in it.

# %%
second = Synth("instrument_tone", {"freq": 660.0, "gate": 1.0, "amp": 0.1})
kept = view(
    knob(FREQ, value=660.0), number(name="typed", label="freq", min=220.0, max=880.0, step=1.0,
                                    value=660.0),
    slider(AMP, value=0.1), button(name="free", label="free the synth"),
    title="With its undo", history=True, w=420, h=240, layout="row").open()
kept.bind(second)
kept["typed"].bind("/node_set", second.id, "freq")
kept["free"].on_click(lambda: second.free())
time.sleep(0.5)
second.set({"gate": 0.0})

# %% [markdown]
# ## A keyboard
# A `piano` reports each key as it goes down and comes up, and the program makes a
# synth for each and lets it go. Where the key is pressed is its velocity. The strip
# above the keys moves along the range.

# %%
env = env_gen(Env.adsr(0.005, 0.1, 0.7, 0.4), gate=control("gate", 1.0),
              done_action=DoneAction.FREE_SELF)
SynthDef("instrument_voice", out(0, pan2(sine(control("freq", 440.0)) * env * control("amp", 0.2)))).send()
session.server.sync()
voices = {}


def play(pitch: int, velocity: int, down: int) -> None:
    """A key: its synth made when it goes down and released when it comes up."""
    if pitch in voices:
        voices.pop(pitch).set({"gate": 0.0})
    if down:
        voices[pitch] = Synth("instrument_voice", {
            "freq": 440.0 * 2.0 ** ((pitch - 69) / 12), "amp": velocity / 127 * 0.3})


def on_keys(tag, *payload) -> None:
    """What the keyboard says: a note, or the range it was moved to."""
    if tag == "note":
        play(*payload[:3])


keyboard = view(
    piano(name="keys", min=60, max=84, active_min=21, active_max=108),
    title="A keyboard", w=720, h=200).open()
keyboard["keys"].on_event(on_keys)

for key in (72, 76, 79):
    play(key, 90, 1)
    time.sleep(0.2)
for key in (72, 76, 79):
    play(key, 0, 0)

# %% [markdown]
# ## A message, typed
# A `text` reports its value as it is written. Here each one that reads as an OSC
# message is sent, so the pitch follows the typing. `focus` gives it the keyboard.

# %%
def number_or_text(word: str):
    """An argument as it reads: an integer, a float or a string."""
    try:
        return float(word) if "." in word else int(word)
    except ValueError:
        return word


def on_field(*payload) -> None:
    """Send what was typed, if it has an address and something after it."""
    if len(payload) > 1:
        return              # the keyboard came or went
    address, *words = payload[0].split()
    if address.startswith("/") and words:
        session.server.send_msg(address, *map(number_or_text, words))


typed = view(
    label("sent as it is typed", h=24.0),
    text(name="field", value=f"/node_set {synth.id} fire 1", h=40.0),
    title="A message", w=420, h=120, layout="col").open()
typed["field"].on_event(on_field)
typed["field"].focus()
on_field(f"/node_set {synth.id} freq 550 fire 1")
time.sleep(0.5)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    keyboard.wait()
    session.close()
else:
    print("up - play the keys, hold a button; session.close() to end")
