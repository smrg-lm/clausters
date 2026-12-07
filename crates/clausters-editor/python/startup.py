# The startup code a session runs where its user has none of their own:
# every name of the clausters library, and the session, its server and its
# GUI host as `session`, `server` and `host`, on the editor's engine and in
# its window. The page's `startup.mjs` is the same program in JavaScript.
from clausters import *
from clausters.seq import *
from clausters.defs import ugens as ugn
from clausters.defs import signals as sig
from clausters.defs import boxes as box
from clausters import builtins as bi

session = Session.live().activate()
server = session.server
host = session.gui()
