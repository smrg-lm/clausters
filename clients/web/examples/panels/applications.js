// Applications as pages of the editor's window, and views beside the code.
//
// Upload it in the editor's page (File > Open > Upload...) and evaluate it a
// cell at a time (Ctrl+Enter). The twin of
// clients/python/examples/panels/applications.py.
//
// `openApp(x)` opens the application that edits `x`; `openApp(null, { app })`
// opens one over nothing. `edit(x)` opens the view alone. Every application's
// editor reads what its window holds with `read()`, a copy and its version;
// `appWindows()` lists the windows the host holds, whoever opened them, and
// `openApp(null, { window })` takes one no client holds. `release()` lets go of
// a window and leaves it open, as a session that ends or restarts does. The page's editor is
// not the host's dock yet, so here each opens in the windows panel and an
// application keeps its own menu bar.

// %%
import { Session, edit, openApp, play, scope, appWindows } from "clausters";
import { INF, EventSequence, pbind, pseq } from "clausters/seq";

const s = (await Session.live()).activate();
const a = EventSequence.fromRows([[60, 1], [62, 0.5], [64, 0.5], [67, 1], [72, 1]]);

// %% the score editor over the sequence, on a page of its own
let q = await openApp(a, { view: "score", title: "a" });
console.log(q.title);

// %% an empty multitrack, on another page
const mt = await openApp(null, { app: "multitrack" });
console.log(mt.title);

// %% the roll over the same sequence, beside the code: no menu, no toolbar
const r = await edit(a, { title: "a" });

// %% what the roll and the page left in the sequence: drag a note first
a.toRows(["midinote", "dur"]);

// %% a copy of what the page holds now, and its version: a pattern plays a copy
const [melody, version] = await q.read();
console.log(version, melody.toRows(["midinote", "dur"], { line: true }));

// %% the applications' windows the host holds, whoever opened them
await appWindows();

// %% let go of the page: it stays, with its work, and is taken again by its id
await q.release();
q = await openApp(null, { window: (await appWindows()).filter((w) => w.app === "score" && !w.held)[0] });
await q.read();

// %% a scope of the session's server, beside the code
const p = play(pbind({ instrument: "default", degree: pseq([0, 2, 4, 7], INF), dur: 0.25 }));
const w = await scope(0);

// %%
p.stop();
w.close();
await r.close();

// %%
s.close();

/*
- Measures > Insert After on the score's window says "select a measure or
  a note first" with nothing selected: the pick is the score editor's.
- Restart takes the session's windows away with it, but the applications':
  they stay, with what was done in them, and the next session takes them.
*/
