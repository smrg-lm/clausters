// The startup code a session runs where its user has none of their own:
// every name of the clausters library, and the session, its server and its
// GUI host as `session`, `server` and `host`, on the page's engine and in
// the editor's window. The desktop's `startup.py` is the same program in
// Python; `Object.assign(globalThis, ...)` is its `from clausters import *`.
import * as clausters from "clausters";
import { ugens as ugn, signals as sig, boxes as box } from "clausters/defs";
import { builtins as bi } from "clausters";
Object.assign(globalThis, clausters, clausters.seq);

const session = (await Session.live()).activate();
const server = session.server;
const host = await session.gui();
