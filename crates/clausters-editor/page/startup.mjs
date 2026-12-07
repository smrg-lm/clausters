// Default startup code, can be overridden in File > Preferences.
import * as clausters from "clausters";
import { ugens as ugn, signals as sig, boxes as box } from "clausters/defs";
import { builtins as bi } from "clausters";
Object.assign(globalThis, clausters, clausters.seq);

const session = (await Session.live()).activate();
const server = session.server;
const host = await session.gui();
