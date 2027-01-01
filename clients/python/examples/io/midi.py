#!/usr/bin/env python3
"""MIDI: a pattern to a file, a file to a sound, a keyboard to the server.

A pattern does not know what plays it. Against a server its events are synths;
against a `MidiServer` they are the notes of a file or of a port. In the other
direction, the server takes MIDI itself: a channel **bound** to a def plays it,
polyphonic, without a message through here.

- a pattern written as a MIDI file, and the file read and played;
- a channel bound to an instrument, played and recorded;
- an MPE zone: a chord whose notes bend apart;
- the ports of this machine: one a keyboard plays into, one a pattern plays out of.

With no keyboard at hand, the third part sends the server what one would. It
boots its own server and needs an audio device. Run it cell by cell (``# %%``)
or whole::

    python clients/python/examples/io/midi.py
"""

# %%
import pathlib
import sys
import time

from clausters import Session
from clausters.base import MidiReceiver, MidiRtInterface, MidiServer
from clausters.defs import Group, Synth
from clausters.responders import MidiFunc
from clausters.seq import EventSequence, pbind, pseq, pwhite

#: Where a run leaves its files: ``examples/out/``, which git ignores.
OUT = pathlib.Path(__file__).resolve().parents[1] / "out"
OUT.mkdir(exist_ok=True)

session = Session.live().activate()
session.clock.set_tempo(2.0)
session.start()
server = session.server

# %% [markdown]
# ## A pattern as a file
# The pattern is the one that would play live. A `MidiServer` of its own keeps
# what it is given as a score, and the clock of an offline session goes through
# the pattern without waiting. The name of the instrument says nothing to MIDI; its
# notes, their lengths and their velocities are what is written.

# %%
phrase = pbind(
    degree=pseq([0, 2, 4, 7, 9, 7, 4, 2]),
    dur=pseq([0.5, 0.25, 0.25], repeats=3),
    amp=pwhite(0.15, 0.3),
    legato=0.9,
)


def as_midi(*patterns, **options) -> MidiServer:
    """Every pattern played into one MIDI score."""
    midi = MidiServer(**options)
    clock = Session.nrt().clock
    clock.set_tempo(2.0)
    for pattern in patterns:
        pattern.play(clock, midi)
    clock.render()
    return midi


midi = as_midi(phrase)
midi.write(OUT / "phrase.mid")
midi.write(OUT / "phrase.midiclip", fmt="clip")
print(f"phrase.mid and phrase.midiclip: {len(midi.score.events)} messages")

# %% [markdown]
# ## A file as events
# A MIDI file is read as a sequence of events, which plays like any other: here
# with the default instrument, and up a fifth.

# %%
take = EventSequence.from_smf((OUT / "phrase.mid").read_bytes())
for event in take.events:
    event["midinote"] = event.get("midinote") + 7
print(f"{len(take.events)} notes read")
session.play(take)
time.sleep(2.0)

# %% [markdown]
# ## A channel bound to an instrument
# From here on, notes on channel 0 play `default`, a voice each. With a keyboard
# on a port of the server (``clausters --midi``) this is all there is to do. The
# messages sent here with `midi_ump`, a word of 32 bits for each, are what it
# would send.
#
# The server can record what comes in while its transport plays, and writes the
# file itself.

# %%
def fingers(midi: MidiServer):
    """The messages of a score, each at its beat, sent as a keyboard sends them."""
    beat = 0.0
    for at, (status, key, value) in midi.score.sorted():
        if at > beat:
            yield at - beat
            beat = at
        server.midi_ump(0x2000_0000 | status << 16 | key << 8 | value)


server.midi_bind(0, "default")
rolling = Group()
server.transport_group(rolling)
server.midi_record(1)
server.transport_play()
session.play(fingers(midi))
time.sleep(2.0)
server.midi_record_stop(1, OUT / "played.mid", tempo=2.0)
server.transport_stop()
server.midi_unbind(0)
played = EventSequence.from_smf((OUT / "played.mid").read_bytes())
print(f"played.mid: {len(played.events)} notes recorded")

# %% [markdown]
# ## Each note on its own: MPE
# A bend moves a whole channel, and so a whole keyboard. In an **MPE zone** each
# note has a channel to itself, and with it its bend, its pressure and its slide.
# `MidiServer(zone=15)` writes one, from the keys `bend` (in semitones), `press`
# and `slide` of each event; `midi_bind_zone` is the server's end.
#
# The chord is heard twice: with the outer notes a quarter tone apart, and in
# tune.

# %%
server.midi_bind_zone(0, 15, "default")
chord = as_midi(*(
    pbind(midinote=pseq([note, note]), dur=2.0, legato=0.9, amp=0.15, bend=pseq([bend, 0.0]))
    for note, bend in ((64, 0.5), (67, -0.5), (71, 0.0))
), zone=15)
session.play(fingers(chord))
time.sleep(2.5)
server.midi_unbind(0)

# %% [markdown]
# ## The ports of this machine
# `MidiReceiver` opens a virtual input another program or a keyboard can be
# routed to, and a `MidiFunc` is called for each message of a kind. This is the
# way for what the server cannot decide by itself: here, each note plays a fifth.
# ``aconnect -l`` lists the ports on Linux, and ``aconnect`` joins two.

# %%
voices: dict[int, list[Synth]] = {}


def note_on(message, source):
    freq = 440.0 * 2.0 ** ((message["note"] - 69) / 12.0)
    amp = message["velocity"] / 127.0 * 0.2
    voices[message["note"]] = [Synth("default", {"freq": freq * ratio, "amp": amp}, server=server)
                               for ratio in (1.0, 1.5)]


def note_off(message, source):
    for voice in voices.pop(message["note"], []):
        voice.set({"gate": 0.0})


keyboard = MidiReceiver(port="clausters-in")
try:
    keyboard.start()
except (OSError, RuntimeError) as e:
    print(f"no MIDI ports on this machine: {e}")
else:
    MidiFunc(note_on, "note_on", recv=keyboard)
    MidiFunc(note_off, "note_off", recv=keyboard)
    print('listening on the port "clausters-in"')

# %% [markdown]
# ## A pattern out of a port
# The pattern written as a file plays live as well: a `MidiServer` over a
# `MidiRtInterface` sends each message at its beat, out of a port of this script.
# It makes no sound of its own. Join the port to a synthesizer, or to the port
# above and each note plays its fifth, and run the second cell again.

# %%
try:
    outside = MidiServer(interface=MidiRtInterface(port="clausters-out"))
except (OSError, RuntimeError) as e:
    outside = None
    print(f"no MIDI ports on this machine: {e}")

# %%
if outside is not None:
    phrase.play(server=outside)
    print('playing out of the port "clausters-out"')
    time.sleep(2.0)

# %%
if __name__ == "__main__" and not hasattr(sys, "ps1"):
    if outside is not None:
        outside.interface.close()
    keyboard.stop()
    session.close()
else:
    print("up - play a keyboard into the port; keyboard.stop(), session.close() to end")
