# Default startup code, can be overridden in File > Preferences.
from clausters import *
from clausters.seq import *
from clausters.defs import ugens as ugn
from clausters.defs import signals as sig
from clausters.defs import boxes as box
from clausters import builtins as bi

session = Session.live().activate()
server = session.server
host = session.gui()
