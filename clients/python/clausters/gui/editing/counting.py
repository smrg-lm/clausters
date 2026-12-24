"""Counting: the tempo and the meter, for the editors whose window counts
beats.

`Counting` is a **capability**, as `clausters.gui.editing.Marking` is: a
multitrack and a sequence are read against a tempo and a meter, so their
editors take it, and an audio editor's take has neither. What each verb does
to the map is the document's rule, one for both.

A place is a **beat**, a quarter note, and a tempo is in **beats a second**,
as everywhere in the client; the window's panel (View > Tempo and meter)
shows it in beats a minute.
"""


class Counting:
    """The tempo and the meter of an editor's structure: `set_tempo`,
    `remove_tempo`, `set_meter` and `remove_meter`, the verbs of its panel.
    Composed into an editor beside `clausters.gui.editing.HostedEditor`;
    never used alone. Each is one edit, and answers whether anything
    changed."""

    def _verb_with(self, verb: str, args: dict) -> bool:
        """One verb of the editor's window, with what it is given; the
        composing editor's (`clausters.gui.editing.HostedEditor`)."""
        raise NotImplementedError

    def set_tempo(self, tempo: "float | None" = None, beat: "float | None" = None, *,
                  ramp: "bool | None" = None, to: "float | None" = None) -> bool:
        """**A tempo from ``beat`` on**, in beats a second: over the change
        that stands there, or as one more; the position cursor's beat when
        none is named. With ``ramp`` it goes gradually to the next change
        rather than holding, and with ``to`` the change in force at ``beat``
        is moved there. What is left out is as it stands. On a multitrack the
        regions placed in beats stay on theirs (`MultitrackEditor.track_timebase`)."""
        return self._verb_with("set_tempo", {"tempo": tempo, "beat": beat, "ramp": ramp, "to": to})

    def remove_tempo(self, beat: "float | None" = None) -> bool:
        """**The tempo change in force at ``beat`` taken away**, the position
        cursor's when none is named: the one before it goes on."""
        return self._verb_with("remove_tempo", {"beat": beat})

    def set_meter(self, beats: "int | None" = None, unit: "int | None" = None,
                  beat: "float | None" = None, *, to: "float | None" = None) -> bool:
        """**A meter of ``beats`` to a bar, each a ``unit``** (``4`` for a
        quarter), from the bar that holds ``beat`` on, or the position
        cursor's; with ``to``, the change in force at ``beat`` is moved to the
        bar that holds it. The changes after it stay on the bars they start.
        A sequence written as notation refuses it: its meters are its page's
        (`ScoreEditor`)."""
        return self._verb_with("set_meter", {"beats": beats, "unit": unit, "beat": beat, "to": to})

    def remove_meter(self, beat: "float | None" = None) -> bool:
        """**The meter change in force at ``beat`` taken away**, the position
        cursor's when none is named: the one before it goes on, and the
        changes after it stay on the bars they start."""
        return self._verb_with("remove_meter", {"beat": beat})
