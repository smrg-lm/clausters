# Curves

A curve is a line through points over time: an envelope, a gain curve, the
automation of a parameter. The same gestures edit every curve, in the audio
editor's gain curve, in the multitrack's automation rows and in a curve's own
window.

| Gesture | What it does |
|---|---|
| Drag a point | moves it |
| `Ctrl` and a click | adds a point there; over a multitrack's tracks, on the line of the curve |
| `Ctrl` and a click on a point | removes it |
| Vertical drag on a segment | bends the segment |
| The right button on a segment | its shape: linear, exponential, S-curve, equal power, squared, cubed, hold or step |

Each gesture is one step of the history, undone with `Ctrl+Z`.

## A curve's own window

A curve a script holds opens in a window of its own with `edit`. It is a view,
not an application: it has a menu bar with File, Edit (undo and redo) and Help,
and no toolbar. A curve plays nothing here, has no grid and no clipboard, so a
key that asks for one of those says why on the status line, and the key sheet
does not list it. The script may give it something to play: then `Space`
calls it.

```python
from clausters import edit
from clausters.defs import Bpf

curve = Bpf([(0.0, 200.0, "lin"), (0.5, 4000.0, "exp"), (2.0, 800.0), (3.0, 200.0)])
editor = edit(curve, title="cutoff", min=20.0, max=5000.0)
# ... drag its points, then read them back: time, value, shape and bend
curve.to_points()
```

```javascript
import { edit } from "clausters";
import { Bpf } from "clausters/defs";

const curve = new Bpf([[0.0, 200.0, "lin"], [0.5, 4000.0, "exp"], [2.0, 800.0], [3.0, 200.0]]);
const editor = await edit(curve, { title: "cutoff", min: 20.0, max: 5000.0 });
// ... drag its points, then read them back: time, value, shape and bend
curve.toPoints();
```

`edit` takes a `Bpf`, an `Env` or a multitrack's `Automation`: anything that
gives and takes points. The curve passed in is the one edited. `min` and `max`
keep every point inside a range; `on_play` (`onPlay`) is what `Space` calls.
