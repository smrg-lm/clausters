"""Applications as pages of the editor's window, and views beside the code.

Open it in the editor and evaluate it a cell at a time (Ctrl+Enter):

    clausters-editor clients/python/examples/panels/applications.py

`open_app(x)` opens the application that edits ``x`` on a page of its own, its
menu in the editor's bar while its page is shown; `open_app(app=...)` opens one
over nothing, as the buttons at the bar's right end do. `edit(x)` opens the
view alone, a panel beside the code. Every application's editor reads what its
window holds with ``read()``, a copy and its version; `app_windows()` lists the
windows the host holds, whoever opened them, and `open_app(window=...)` takes
one no client holds. ``release()`` lets go of a window and leaves it open, as
a session that ends or restarts does. Its JavaScript twin is
clients/web/examples/panels/applications.js, for the editor's page.
"""

# %%
from clausters import Session, play, scope, edit, open_app, app_windows
from clausters.seq import INF, EventSequence, pbind, pseq

s = Session.live().activate()
a = EventSequence.from_rows([(60, 1), (62, 0.5), (64, 0.5), (67, 1), (72, 1)])

# %% the score editor over the sequence, on a page of its own
q = open_app(a, view="score", title="a")
print(q.title)

# %% an empty multitrack, on another page
mt = open_app(app="multitrack")
print(mt.title)

# %% the roll over the same sequence, beside the code: no menu, no toolbar
r = edit(a, title="a")

# %% what the roll and the page left in the sequence: drag a note first
a.to_rows("midinote", "dur")

# %% a copy of what the page holds now, and its version: a pattern plays a copy
melody, version = q.read()
print(version, melody.to_rows("midinote", "dur", line=True))

# %% the applications' windows the host holds, whoever opened them
app_windows()

# %% let go of the page: it stays, with its work, and is taken again by its id
q.release()
q = open_app(window=[w for w in app_windows() if w.app == "score" and not w.held][0])
q.read()

# %% a scope of the session's server, beside the code
p = play(pbind(instrument="default", degree=pseq([0, 2, 4, 7], INF), dur=0.25))
w = scope(0)

# %%
p.stop()
w.close()
r.close()

# %%
s.close()

"""
- A page tab's cross closes its application, asking first if it has changes.
- Measures > Insert After on the score's page says "select a measure or a note
  first" with nothing selected: the pick is the score editor's.
- Session > Restart takes the session's windows with it, but the
  applications': they stay, with what was done in them, and the next session
  takes them (`app_windows`, `open_app(window=...)`); what the bar's buttons
  opened stays.
"""
