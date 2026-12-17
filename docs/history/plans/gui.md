

- ✅ **Each tick asks every widget for its needs twice** *(2026-12-14,
  reviewing the renderer's cost)*. With the mixer open a tick reads every
  tree's needs for the reasons the window ticks (`Host::tree_demand`, 85 to
  100 us in a release build), then ticks it (160 us), and deciding the
  frame walks the tree for its needs again (`live::tick_frame`,
  `LiveNeeds::of`); each asks every widget's `needs`, which builds its
  lists. **What it takes:** a tree's needs read when the tree changes (a
  def, a redefine, a set that changes what an element reads) and kept
  with it, and the tick walking only the elements that tick.
  **Fixed 2026-12-16**, by one walk rather than a kept answer: a tick reads
  a tree's needs once (`Host::tree_needs`, which says why the window ticks
  and what its tree asks for), and the frame the tick asks is decided from
  that reading (`live::tick_frame` takes it), on both fronts. Keeping the
  needs with the tree was not done: an element's needs follow its own
  state as well as its props (a multitrack's follow the takes it has been
  told of), so a kept answer would go stale with nothing to say it had,
  and the walk left is one a tick.
