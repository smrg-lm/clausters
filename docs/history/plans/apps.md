

- ✅ **A box does not draw its channel matrix** *(2026-12-07, landing
  `X61`)*. A swapped, mono or polarity-inverted box sounds as its matrix
  says and is drawn with its take's channels as recorded, since the picture
  is the take's view over its peaks. **What is wanted:** the box's view
  composes the matrix in its routing form (a swap, a channel alone), as the
  design of `O42` asks, and says a gain form it cannot draw.
  **Fixed 2026-12-10.** The document's `Matrix::routing` gives a matrix's
  routing form (a gains matrix that is a routing included), and the
  multitrack's `routes` prop states it per box: the take channel each of
  the box's rows draws, or `mix`. The box's view hands the route to the
  frame, which reads it once (`routed`, for the traces and the textures
  alike): a swap crosses the rows, a channel alone is one row, a silent
  row is drawn empty. A matrix that mixes is drawn as recorded and the
  box's label says `(mix)`.
