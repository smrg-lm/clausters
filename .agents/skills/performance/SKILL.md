---
name: performance
description: Programming rules for performance and the procedure for checking them (nothing drawn more than once or beyond what is seen, no call, read or message the answer does not need, no resource spent at rest), and how to count that work in a test rather than trust the picture. Consult before writing or changing anything that runs per frame, per drag step, per message, per column or per item of a list (a view, a renderer, a frame's slots, an application's turn, a reader, a handler), and when reviewing a change for its cost. The audio thread's own rules are realtime-audio's.
---

# Performance: check the work, not only the result

A picture can be right and cost twice what it should: the same samples drawn
under themselves look like one waveform until they are not, and a call made
once per item instead of once per batch gives the same answer. Neither is
found by looking at the result, so **every change that draws, reads, calls,
sends or allocates is checked for the work it does**, counted, the way its
result is checked. The audio thread is a stricter case with its own rules
([[realtime-audio]]); what follows holds everywhere else.

## The rules

- **Each thing is done once.** Data is drawn once in a place: a state of what
  is shown (held, muted, selected, under a fade, summed, previewed) is an ink,
  a frame, a mark or a factor of that one drawing, never a second drawing of
  the same data under or over it. A read is made once a frame and shared by
  whatever needs it (`trace::answering_once`, the frame's slots); a value is
  computed once per change of what it depends on, kept under a key of those
  dependencies, and never once per frame or once per caller.
- **Only what is seen, only what changed.** Work is bounded by the screen and
  by the clip, never by the size of the data: never finer than the screen,
  and a frame's work follows what moved ([[clausters-gui]], "The graphics
  knowledge that governs them"). An element says what a drag or a change
  reaches (`Element::in_hand`, `Element::reached` in
  `crates/clausters-gui/src/host/widget/element.rs`), or it is drawn whole
  on every step.
- **No call the answer does not need.** One call per batch, not per item; a
  lookup hoisted out of the loop that repeats it; no message, event or
  report sent when the state it carries did not change; no round trip to
  ask for what is already held. A walk over a list does not walk it again
  inside itself.
- **Nothing at rest.** A settled window does nothing on a period: no timer,
  no poll, no tick that redraws an unchanged picture ([[gui-apps]], "What
  does it cost at rest?"). A thread sleeps until there is work for it.
- **Resources follow their consumer.** Large data is shared (an `Arc`, a
  borrow, a mapped file), never copied to be read; nothing allocates in a
  loop that runs per column, per sample or per frame when it can reuse a
  buffer; what a view kept goes when the view goes.
- **On demand, at the pace of interaction.** Work is not front-loaded to
  save a later step, and a hand's gesture is answered first, the rest after
  it.

## The procedure

1. **Name the work before writing it.** For the event the change runs on (a
   frame, a drag step, a message, a column), write down what it should do:
   how many reads, pictures, calls, messages and allocations, and what they
   grow with. The answer grows with what is on screen or what changed, never
   with the length of a take or of a list nobody sees.
2. **Read the path for a second copy.** Before adding a drawing, a read or a
   call, find what already does it on that path. A new state that is drawn
   by drawing the thing again, a cache beside the one that exists, a call in
   a loop whose result does not depend on the loop: each is the defect, and
   the fix goes in the owner of the work, not beside it.
3. **Count it in a test.** Assert the work, not only the result: the slots a
   frame draws on a row, the vertices of a mesh
   (`Mesh::vertex_count`, `crates/clausters-gui-draw/src/paint.rs`), the
   rects a drag step redraws, the messages a turn sends, the reads a column
   makes. A test that holds "one picture on this row" or "no message when
   nothing changed" is what keeps the cost from coming back.
4. **Compare with the case without the change.** Adding a state, a layer or
   a mark must not raise the count beyond the mark itself: draw the same
   view with the state on and off, and the difference is what the state
   costs.
5. **Measure what a count cannot say**, in the release build, one short line
   per case, and only after the counts are right.
