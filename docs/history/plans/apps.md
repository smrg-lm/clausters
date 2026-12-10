

  **Fixed 2026-12-10.** What was wrong: the status line wrote every
  event's tag and a sketch of its payload. Now `status::Line::of_event`
  reads the event against the widget that sent it: a refusal as before, a
  verb by its entry's label or the verb table's, a button by its label, a
  choice by its option, a labeled control by its label and value; an
  element's payload, the focus, a press, a release and an unlabeled
  control leave no line. Checked in a window, a strip's mute read "M on"
  and its fader, with no label, said nothing: a control is now named by
  its `tip` before its label, and the mixer's controls carry tips (Mute,
  Level, Meter point, a routing cell's track and destination).
