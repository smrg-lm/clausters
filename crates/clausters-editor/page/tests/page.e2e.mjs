// The editor as a page, driven as a hand drives it: a client of the page's
// GUI host -- the protocol's own, as a script checks a host it did not start
// -- presses the editor's keys, types into it and reads its post window,
// and the browser gives the page the one gesture a page waits for before its
// audio. What it checks is the JavaScript session's behaviour as the editor's
// documentation describes it (page/docs/page.md), against the real clausters
// engine and GUI host the page brings up.
//
//   ./build.sh && npm test -- [chrome|firefox]
//   ./build.sh optimized && npm test -- [chrome|firefox] --optimized
//
// Chrome is driven over the DevTools protocol, Firefox over WebDriver BiDi.
// Needs a built clausters web package (clients/web, which ./build.sh builds;
// or CLAUSTERS_WEB) and the browser (CHROME or FIREFOX, else on the PATH).

import { spawn, execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL("..", import.meta.url));
const PORT = 8152;
const args = process.argv.slice(2);
const OPTIMIZED = args.includes("--optimized");
const BROWSER = args.find((arg) => !arg.startsWith("--")) ?? "chrome";
const PAGE = `http://127.0.0.1:${PORT}/`;

function which(names) {
  return names.find((b) => {
    try {
      execFileSync("which", [b], { stdio: "ignore" });
      return true;
    } catch {
      return false;
    }
  });
}
const bin =
  BROWSER === "firefox"
    ? (process.env.FIREFOX ?? which(["firefox"]))
    : (process.env.CHROME ?? which(["google-chrome", "chromium", "chromium-browser"]));
if (!bin || !["chrome", "firefox"].includes(BROWSER)) {
  console.error(`page.e2e: no ${BROWSER} to run the page in`);
  process.exit(2);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const server = spawn(process.execPath, [join(here, "scripts", "serve.mjs"), String(PORT), ...(OPTIMIZED ? ["--optimized"] : [])], { stdio: "inherit" });
// Firefox installed as a snap reads only profiles under its own folder.
const profile = mkdtempSync(
  BROWSER === "firefox" ? join(homedir(), "snap", "firefox", "common", "editor-page-") : join(tmpdir(), "editor-page-"),
);
const BIDI_PORT = 9372;
if (BROWSER === "firefox") {
  writeFileSync(
    join(profile, "user.js"),
    [
      // The browser's own autoplay policy, as a user's: the page's audio
      // starts at its first key, which the test presses.
      // Headless Firefox plays a page's audio aloud: silenced.
      'user_pref("media.volume_scale", "0.0");',
      'user_pref("browser.shell.checkDefaultBrowser", false);',
      'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
      'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
      "",
    ].join("\n"),
  );
}
const browser = spawn(
  bin,
  BROWSER === "firefox"
    ? ["--headless", "--no-remote", "--profile", profile, "--remote-debugging-port", String(BIDI_PORT), "--width=1400", "--height=900"]
    : [
        "--headless=new",
        "--mute-audio",
        "--disable-gpu",
        "--no-sandbox",
        "--enable-unsafe-swiftshader",
        "--window-size=1400,900",
        "--remote-debugging-port=0",
        `--user-data-dir=${profile}`,
        "about:blank",
      ],
  { stdio: "ignore", detached: true },
);

/** A socket that sends commands and answers each by its id. */
async function rpc(url) {
  let socket;
  for (let i = 0; i < 100; i++) {
    try {
      socket = new WebSocket(url);
      await new Promise((resolve, reject) => {
        socket.addEventListener("open", resolve, { once: true });
        socket.addEventListener("error", reject, { once: true });
      });
      break;
    } catch {
      socket = null;
      await sleep(200);
    }
  }
  if (!socket) throw new Error(`could not reach ${url}`);
  let nextId = 1;
  const waiting = new Map();
  const listeners = new Map();
  socket.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && waiting.has(msg.id)) {
      waiting.get(msg.id)(msg);
      waiting.delete(msg.id);
    } else if (msg.method && listeners.has(msg.method)) {
      listeners.get(msg.method)(msg.params);
    }
  });
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      waiting.set(id, (msg) =>
        msg.error ? reject(new Error(`${method}: ${msg.error.message ?? msg.message ?? msg.error}`)) : resolve(msg.result),
      );
      socket.send(JSON.stringify({ id, method, params }));
    });
  /** What the other end says unasked: `listener` hears each `method`. */
  send.on = (method, listener) => listeners.set(method, listener);
  return send;
}

/** Chrome, over the DevTools protocol. */
async function chrome() {
  let port;
  for (let i = 0; i < 100 && !port; i++) {
    try {
      port = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n")[0];
    } catch {
      await sleep(100);
    }
  }
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?${PAGE}`, { method: "PUT" })).json();
  const send = await rpc(target.webSocketDebuggerUrl);
  return {
    evaluate: async (expression) => {
      const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
    /** A click of the browser's own at (x, y): the page's first gesture. */
    click: async (x, y) => {
      for (const type of ["mousePressed", "mouseReleased"]) {
        await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      }
    },
    /** The next file picker the page opens answers `file`, a file on the
     *  disk, as a reader choosing it would. */
    chooseNext: async (file) => {
      await send("Page.enable");
      await send("Page.setInterceptFileChooserDialog", { enabled: true });
      send.on("Page.fileChooserOpened", ({ backendNodeId }) => {
        send("DOM.setFileInputFiles", { files: [file], backendNodeId }).catch(() => {});
      });
    },
    /** A key of the browser's own, which is a gesture of the reader's: what
     *  a page may open a file picker on. */
    press: async (key, code) => {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key, code, text: key === " " ? " " : undefined });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key, code });
    },
    /** The page loaded again, and the browser's question of whether to leave
     *  it answered that yes. */
    reload: async () => {
      await send("Page.enable");
      send.on("Page.javascriptDialogOpening", () => {
        send("Page.handleJavaScriptDialog", { accept: true }).catch(() => {});
      });
      await send("Page.reload");
    },
    /** Lets the page's downloads land in `dir`. */
    downloadInto: (dir) => send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: dir }),
    /** Ctrl+V of the browser's own with `text` on its clipboard: Control
     *  pressed and held, then V, which runs the browser's paste. */
    paste: async (text) => {
      const origin = new URL(PAGE).origin;
      await send("Browser.grantPermissions", { origin, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
      const { exceptionDetails } = await send("Runtime.evaluate", {
        expression: `navigator.clipboard.writeText(${JSON.stringify(text)})`,
        awaitPromise: true,
        userGesture: true,
      });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      const control = { key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17 };
      const v = { key: "v", code: "KeyV", windowsVirtualKeyCode: 86, modifiers: 2 };
      await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...control, modifiers: 2 });
      await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...v, commands: ["paste"] });
      await send("Input.dispatchKeyEvent", { type: "keyUp", ...v });
      await send("Input.dispatchKeyEvent", { type: "keyUp", ...control });
    },
  };
}

/** Firefox, over WebDriver BiDi. */
async function firefox() {
  const send = await rpc(`ws://127.0.0.1:${BIDI_PORT}/session`);
  await send("session.new", { capabilities: {} });
  const { context } = await send("browsingContext.create", { type: "tab" });
  await send("browsingContext.navigate", { context, url: PAGE, wait: "complete" });
  /** A BiDi value as the plain value it describes. */
  const plain = (v) => {
    if (!v) return undefined;
    if (v.type === "array") return v.value.map(plain);
    if (v.type === "object") return Object.fromEntries(v.value.map(([k, x]) => [k, plain(x)]));
    return v.value;
  };
  const evaluate = async (expression) => {
    const answer = await send("script.evaluate", { expression, target: { context }, awaitPromise: true, resultOwnership: "none" });
    if (answer.type === "exception") throw new Error(answer.exceptionDetails?.text ?? "an exception");
    return plain(answer.result);
  };
  return {
    evaluate,
    /** The page loaded again; the browser's question of whether to leave it is
     *  answered yes by the driver's default. */
    reload: () => send("browsingContext.reload", { context, wait: "complete" }),
    /** Ctrl+V of the browser's own with `text` on its clipboard: Control
     *  pressed and held, then V, which runs the browser's paste. */
    paste: async (text) => {
      const answer = await send("script.evaluate", {
        expression: `navigator.clipboard.writeText(${JSON.stringify(text)})`,
        target: { context },
        awaitPromise: true,
        userActivation: true,
      });
      if (answer.type === "exception") throw new Error(answer.exceptionDetails?.text ?? "the clipboard was not written");
      await send("input.performActions", {
        context,
        actions: [
          {
            type: "key",
            id: "keyboard",
            actions: [
              { type: "keyDown", value: "\uE009" },
              { type: "keyDown", value: "v" },
              { type: "keyUp", value: "v" },
              { type: "keyUp", value: "\uE009" },
            ],
          },
        ],
      });
    },
    /** A click of the browser's own at (x, y): the page's first gesture. */
    click: (x, y) =>
      send("input.performActions", {
        context,
        actions: [
          {
            type: "pointer",
            id: "mouse",
            actions: [
              { type: "pointerMove", x, y },
              { type: "pointerDown", button: 0 },
              { type: "pointerUp", button: 0 },
            ],
          },
        ],
      }),
  };
}

let failures = 0;
function check(ok, what) {
  console.log(`${ok ? "ok" : "FAIL"} - ${what}`);
  if (!ok) failures++;
}

async function finish(code) {
  try {
    process.kill(-browser.pid, "SIGKILL");
  } catch {}
  server.kill();
  rmSync(profile, { recursive: true, force: true });
  process.exit(code);
}

// The editor's windows, by the ids it gives them (crates/clausters-editor,
// app.rs): its own start past every id a client allocates.
const IDS = 1 << 24;
const POST_WIN = IDS + 1;
const POST = IDS + 2;
const DOCS_WIN = IDS + 3;
const DOCS = IDS + 4;
const BAR = IDS + 5;
const FILE = IDS + 1000;
const CODE = FILE + 2;
const TREE = IDS + 81;
try {
  const page = BROWSER === "firefox" ? await firefox() : await chrome();
  const evaluate = page.evaluate;
  /** The page, loaded, and a client of its host in it: the protocol's
   *  GuiHost over a link of its own, as a session's worker has one. */
  const attached = async () => {
    for (let i = 0; i < 300; i++) {
      const state = await evaluate("location.href + ' ' + document.readyState").catch(() => null);
      if (state === `${PAGE} complete`) break;
      await sleep(100);
    }
    await evaluate(`(async () => {
      const until = Date.now() + 30000;
      while (!document.querySelector("#dock canvas") && Date.now() < until) await new Promise((r) => setTimeout(r, 100));
      const c = await import("./clausters/dist/index.js");
      const p = await import("./clausters/dist/page.js");
      const gui = await p.guiHost();
      globalThis.check = await new c.GuiHost({ connection: await p.portConnection(gui.link().port) }).attach({ adoptAmbient: false });
      return true;
    })()`);
  };
  await attached();
  /** Something the test's client does in the page, `host` its GuiHost. */
  const host = (body) => evaluate(`(async (host) => { ${body} })(globalThis.check)`);
  /** The post window's text: all of it selected, and the selection read. */
  const post = () =>
    host(`
      host.set(${POST}, { focus: 1 });
      host.verb(${POST_WIN}, "select_all");
      const text = (await host.query(${POST})).props.selected ?? "";
      host.set(${CODE}, { focus: 1 });
      return String(text);
    `);
  /** Waits until the post window has `text` after `from` characters. */
  const waitFor = async (text, from = 0, ms = 15000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      const now = await post();
      if (now.slice(from).includes(text)) return true;
      await sleep(200);
    }
    return false;
  };
  /** A key on the file's window, as a hand presses it. */
  const key = (name, mods = "") => host(`host.pressKey(${FILE}, ${JSON.stringify(name)}, ${JSON.stringify(mods)})`);
  /** Replaces the document with `code`, whole, as a paste puts it (typed a
   *  key at a time, the code's own indentation and closing brackets would
   *  be added to it), and evaluates all of it. */
  const run = async (code, win = FILE) => {
    const pressed = (name, mods) => host(`host.pressKey(${win}, "${name}", "${mods}")`);
    await host(`host.set(${win + 2}, { focus: 1, text: ${JSON.stringify(code)} })`);
    await pressed("a", "ctrl");
    const from = (await post()).length;
    await host(`host.set(${win + 2}, { focus: 1 })`);
    await pressed("Enter", "shift");
    return from;
  };
  const interrupt = () => key(".", "ctrl");
  /** The code tab on screen: the active one of the dock's part that holds
   *  the editor's files. A change of project closes the files of the one
   *  left and opens those of the one gone to, so `FILE` is gone after it. */
  const codeTab = async () => {
    const parts = (node) => (node.parts ? node.parts.flatMap(parts) : [node]);
    const { layout } = await host(`return await host.dockCall({ verb: "layout" })`);
    return parts(layout).find((part) => part.tabs.some((id) => id >= FILE))?.active;
  };
  /** The panes of the page's dock that are not the editor's own. */
  const sessionPanes = () =>
    host(`return (await host.dockCall({ verb: "layout" })).members.filter((id) => id < ${IDS});`);

  // Until a key or a click the page may start no audio, so the session waits,
  // and an evaluation asked for meanwhile runs once it has started, after the
  // startup code.
  check(await waitFor("starts at the first key or click", 0, 30000), "the session waits for the page's first gesture");
  let at = await run("1 + 1");
  // the audio waits a while, as a reader's first click does
  await sleep(3000);
  await page.click(300, 300);
  check(await waitFor("JavaScript worker ready", 0, 30000), "the session starts in a worker at the first click");
  check(await waitFor("-> 2", at, 15000), "the evaluation asked for meanwhile runs");
  const order = await post();
  check(order.indexOf("Startup code") >= 0 && order.indexOf("Startup code") < order.indexOf("-> 2"), "after the startup code");
  check(!order.includes("-> GuiHost"), "the default startup code shows no value");
  check(order.includes("Shadowed globals: Event"), "the default startup code says it shadows the platform's Event");
  await sleep(1000);

  at = await run('const greeting = (name) => `Hello, ${name}`;\ngreeting("world")');
  check(await waitFor('-> "Hello, world"', at), "a value is shown after ->");

  at = await run("const greeting = 1;\ngreeting + 1");
  check(await waitFor("-> 2", at), "declaring a name again redefines it");

  at = await run('await new Promise((r) => setTimeout(r, 300));\n"half a second later"');
  check(await waitFor('-> "half a second later"', at), "await works at the top level");

  at = await run('import { Session } from "clausters";\ntypeof Session');
  check(await waitFor('-> "function"', at), "import works, from the clausters package");

  // The page's own startup code: every name of the library, and the session.
  at = await run('[typeof Synth, typeof pbind, typeof ugn, typeof bi, server === session.server].join(" ")');
  check(await waitFor('-> "function function object object true"', at), "the startup code makes the library's names and the session's");

  at = await run('setTimeout(() => console.log("from a timer"), 200);\n"scheduled"');
  check(await waitFor("from a timer", at), "output after the evaluation ended reaches the post window");

  at = await run("null.x");
  check(await waitFor("TypeError", at), "an error is shown");

  // Sound: the startup code's session, on the page's engine.
  at = await run('import { sine } from "clausters/defs";\nimport { play } from "clausters";\nawait play(sine(660).mul(0.05));\nawait new Promise((r) => setTimeout(r, 300));\n(await session.server.status()).synths');
  check(await waitFor("-> 1", at), "a synth plays on the page's engine");

  // A note played now sounds now: the engine's axis follows the wall clock
  // across the time its audio waited for the first gesture.
  at = await run('import { play } from "clausters";\nconst t0 = performance.now();\nplay({ freq: 440, amp: 0 });\nwhile ((await session.server.status()).synths === 0) await new Promise((r) => setTimeout(r, 5));\nperformance.now() - t0 < 200');
  check(await waitFor("-> true", at), "a note played now sounds within the latency");

  // A server handle as a Python script writes one: attach reaches the page's
  // engine, boot refuses since it is up.
  at = await run('import { Server } from "clausters";\nconst s = await new Server().attach({ adoptDefault: false });\nconst refused = await new Server().boot().then(() => "booted", (e) => e.message);\n[(await s.status()).synths >= 0, refused.includes("attach()")]');
  check(await waitFor("-> [ true, true ]", at), "new Server().attach() reaches the page's engine, and boot() refuses");

  // A routine, written as the Python client's.
  at = await run('import { Routine } from "clausters";\nvar notes = 0;\nfunction* test() {\n  for (i = 0; i < 4; i++) {\n    play({ freq: 440, amp: 0 });\n    notes++;\n    yield 0.25;\n  }\n}\nr = new Routine(test);\nr.play();\nawait new Promise((r) => setTimeout(r, 1500));\nnotes');
  check(await waitFor("-> 4", at), "a routine plays on the session's clock");

  // Ctrl+. while idle runs the interrupt hook: the session's sound stops.
  await interrupt();
  await sleep(600);
  at = await run("(await session.server.status()).synths");
  check(await waitFor("-> 0", at), "Ctrl+. stops what was sounding");

  // Ctrl+. while awaiting stops the evaluation; the names stay.
  at = await run("await new Promise(() => {})");
  await sleep(300);
  await interrupt();
  check(await waitFor("Interrupted", at), "Ctrl+. stops an evaluation that awaits");
  at = await run("greeting");
  check(await waitFor("-> 1", at), "and the session keeps its names");

  // A window from the session's code: a pane of the page's one dock.
  at = await run('import * as gui from "clausters/gui";\nconst host = await session.gui();\nconst level = host.open(gui.view({ title: "level" }, gui.slider({ name: "level" })));\nlevel.id');
  await waitFor("-> ", at);
  await sleep(500);
  check((await sessionPanes()).length === 1, "a window the session opens is a pane of the dock");
  {
    const [level] = await sessionPanes();
    const { bars } = await host(`return await host.dockCall({ verb: "layout" })`);
    // the documentation's group, or the post window's while it is closed
    const home = bars.find((b) => b.panes.includes(DOCS_WIN)) ?? bars.find((b) => b.panes.includes(POST_WIN));
    const where = home?.panes.includes(DOCS_WIN) ? "the documentation" : "the post window";
    check(home?.panes.includes(level), `as a tab over ${where}, not a column of its own`);
  }

  // An application: the page is cross-origin isolated, so its host has them.
  at = await run('import { pbind, pseq } from "clausters/seq";\nimport { edit } from "clausters/gui";\nconst notes = await edit(await pbind({ midinote: pseq([60, 62, 64]), dur: 0.5 }).renderEvents());\nnotes.constructor.name');
  check(await waitFor('-> "NotesEditor"', at), "edit() of a rendered pattern opens the notes editor");
  await sleep(500);
  at = await run('const docked = await host.dockCall({ verb: "layout" });\ndocked.members.filter((id) => id < 2 ** 24).length');
  check(await waitFor("-> 2", at), "an application's window is a pane of the dock, and the session's dock calls are answered to it");


  // **One engine**: the page's engine is its host's applications' engine,
  // what the session's synths and the applications both play on.
  const one = await evaluate(`(async () => {
    const p = await import("./clausters/dist/page.js");
    const engine = await p.server();
    const gui = await p.guiHost();
    return engine === gui.engine && engine === await p.applicationsEngine(gui);
  })()`);
  check(one === true, "the page holds one engine: the host's applications' engine");

  // An infinite loop: the worker is terminated and the session started again.
  at = await run("for (;;) {}");
  await sleep(500);
  await interrupt();
  check(await waitFor("could not stop it, so it was started again", at), "Ctrl+. stops an infinite loop");
  check(await waitFor("JavaScript worker ready", at, 15000), "and a new session starts");
  await sleep(1500);
  check((await sessionPanes()).length === 0, "the old session's windows left the dock");
  at = await run("typeof greeting");
  check(await waitFor('-> "undefined"', at), "the stuck session's names are gone");

  // Restart clears every name.
  at = await run("const kept = 1;\nkept");
  await waitFor("-> 1", at);
  await host(`host.verb(${BAR}, "restart")`);
  check(await waitFor("JavaScript worker ready", at, 15000), "Restart starts a new session");
  await sleep(1500);
  at = await run("typeof kept");
  check(await waitFor('-> "undefined"', at), "Restart clears every name");

  // Completions from the TypeScript language service: the one that fits is
  // taken.
  await host(`host.set(${CODE}, { focus: 1 })`);
  await key("a", "ctrl");
  await host(`host.typeText(${FILE}, 'import { Session } from "clausters";\\nSession.li')`);
  let text = "";
  for (let i = 0; i < 30 && !text.includes("Session.live"); i++) {
    await key("space", "ctrl");
    await sleep(500);
    await key("Enter");
    text = await host(`return String((await host.query(${CODE})).props.text)`);
    // a list not up yet took no Enter: the line it broke is joined again
    if (!text.includes("Session.live")) await key("Backspace");
  }
  check(text.includes("Session.live"), "completions come from the package's types");

  // What the startup code defines, a document knows: `server.` completes.
  await key("a", "ctrl");
  await host(`host.typeText(${FILE}, 'server.sta')`);
  text = "";
  for (let i = 0; i < 30 && !text.includes("server.status"); i++) {
    await key("space", "ctrl");
    await sleep(500);
    await key("Enter");
    text = await host(`return String((await host.query(${CODE})).props.text)`);
    if (!text.includes("server.status")) await key("Backspace");
  }
  check(text.includes("server.status"), "the startup code's names complete in a document");

  // What it assigns to the global scope too: `pbin` completes to `pbind`,
  // a name of `seq` the startup code spreads with Object.assign.
  await key("a", "ctrl");
  await host(`host.typeText(${FILE}, 'pbin')`);
  text = "";
  for (let i = 0; i < 30 && !text.includes("pbind"); i++) {
    await key("space", "ctrl");
    await sleep(500);
    await key("Enter");
    text = await host(`return String((await host.query(${CODE})).props.text)`);
    if (!text.includes("pbind")) await key("Backspace");
  }
  check(text.includes("pbind"), "the names the startup code spreads into the global scope complete");

  // A paste is one edit of the browser's text: Ctrl+V in the editor puts
  // the clipboard in whole, its line breaks kept, and none of its
  // characters reaches the keys under the Control still held, where an `n`
  // was a new tab, an `o` the open dialog and a `+` a zoom.
  {
    const pasted = 'import { Session } from "clausters";\nconst one = 1 + 2;\nconsole.log("now", one);\n';
    const panes = () => host(`return (await host.dockCall({ verb: "layout" })).members.length`);
    const before = await panes();
    await host(`host.set(${CODE}, { focus: 1, text: "" })`);
    await page.click(300, 300);
    await page.paste(pasted);
    await sleep(800);
    text = await host(`return String((await host.query(${CODE})).props.text)`);
    check(text === pasted, "Ctrl+V pastes the browser's clipboard into the editor, whole");
    check((await panes()) === before, "and none of its characters is a chord: no tab or dialog opens");
  }

  // Saving into the page's storage, in the host's file dialog: it opens
  // with the keys on the name, its stem selected, so what is typed replaces
  // it, and Enter presses Save.
  await evaluate(`(async () => {
    await (await navigator.storage.getDirectory()).getDirectoryHandle("sketches", { create: true });
    return true;
  })()`);
  await key("a", "ctrl");
  await host(`host.typeText(${FILE}, "// a sketch\\n1 + 1\\n")`);
  await key("s", "ctrl");
  await sleep(800);
  await host(`host.pressKey(${BAR}, "a", "ctrl"); host.typeText(${BAR}, "/sketches/one.mjs");`);
  await sleep(300);
  await host(`host.pressKey(${BAR}, "Return");`);
  await sleep(1000);
  const saved = await evaluate(`(async () => {
    try {
      const root = await navigator.storage.getDirectory();
      const dir = await root.getDirectoryHandle("sketches");
      return (await (await dir.getFileHandle("one.mjs")).getFile()).text();
    } catch (e) {
      return String(e);
    }
  })()`);
  check(saved === "// a sketch\n1 + 1\n", "a file is saved into the page's storage");
  const tab = await host(`return (await host.dockCall({ verb: "layout" })).panes.find((p) => p.id === ${FILE})?.title`);
  check(tab === "one.mjs", "and its tab takes the file's name");

  // **The file dialog manages the storage it shows**, as every
  // application's does: a new folder and a rename named in its list, the
  // file selected deleted (asked in a dialog over this one), and in a page the copies to and from
  // the disk. Driven by the keys: the dialog opens with them on its files,
  // and Shift+Tab from there goes back through the places beside them, then
  // the tools, the last first, past those with nothing to act on: a download
  // and a delete are reached with a file selected, the others with none.
  {
    const TOOLS = { upload: 4, folder: 2, download: 5, delete: 2 };
    const press = (name, mods = "") => host(`host.pressKey(${BAR}, ${JSON.stringify(name)}, ${JSON.stringify(mods)})`);
    const sketches = () =>
      evaluate(`(async () => {
        const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle("sketches");
        const out = [];
        for await (const [name, handle] of dir.entries()) out.push(name + (handle.kind === "directory" ? "/" : ""));
        return out.sort().join(" ");
      })()`);
    /** The Open dialog, up again where the hand left it, the keys on its
     *  files. */
    const reopen = async () => {
      await press("Escape");
      await sleep(300);
      await key("o", "ctrl");
      await sleep(1000);
    };
    /** Selects the row `n` rows down in the folder shown. */
    const select = async (n) => {
      for (let i = 0; i < n; i++) await press("Down");
      await sleep(200);
    };
    /** Types `text` over the name being typed in the list, and gives it. */
    const name = async (text) => {
      await press("a", "ctrl");
      await host(`host.typeText(${BAR}, ${JSON.stringify(text)})`);
      await press("Return");
      await sleep(800);
    };
    /** Presses `tool`, from the files -- with the browser's own key where
     *  the tool needs the reader's gesture (a file picker). */
    const tool = async (which, gesture = false) => {
      for (let i = 0; i < TOOLS[which]; i++) await press("Tab", "shift");
      if (gesture) await page.press(" ", "Space");
      else await press("space");
      await sleep(800);
    };
    const disk = mkdtempSync(join(tmpdir(), "editor-page-disk-"));
    // it opens in the folder of the file in the tab, /sketches
    await key("o", "ctrl");
    await sleep(1000);
    await tool("folder");
    await name("kept");
    check((await sketches()) === "kept/ one.mjs", "New folder makes the folder named in the list");
    await reopen();
    await select(2); // kept/, one.mjs
    await press("F2");
    await name("two.mjs");
    check((await sketches()) === "kept/ two.mjs", "F2 renames the file selected where it is listed");
    if (page.downloadInto) {
      await page.downloadInto(disk);
      await reopen();
      await select(2);
      await tool("download");
      await sleep(1000);
      let got = "";
      try {
        got = readFileSync(join(disk, "two.mjs"), "utf8");
      } catch {}
      check(got === "// a sketch\n1 + 1\n", "Download hands the file selected to the browser");
    }
    if (page.chooseNext) {
      writeFileSync(join(disk, "brought.mjs"), "// from the disk\n");
      await page.chooseNext(join(disk, "brought.mjs"));
      await reopen();
      await tool("upload", true);
      await sleep(1000);
      check((await sketches()) === "brought.mjs kept/ two.mjs", "Upload copies a file from the disk into the folder shown");
      writeFileSync(join(disk, "brought.mjs"), "// another\n");
      await page.chooseNext(join(disk, "brought.mjs"));
      await reopen();
      await tool("upload", true);
      await sleep(1000);
      const kept = await evaluate(`(async () => {
        const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle("sketches");
        return (await (await dir.getFileHandle("brought.mjs")).getFile()).text();
      })()`);
      check(kept === "// from the disk\n", "and takes the place of none that is there");
    }
    await reopen();
    await select(page.chooseNext ? 3 : 2);
    await tool("delete");
    await press("Return");
    await sleep(800);
    check((await sketches()).includes("two.mjs"), "Delete asks in a dialog of its own, where Enter is Cancel");
    await tool("delete");
    await press("Tab");
    await press("space");
    await sleep(800);
    check((await sketches()) === (page.chooseNext ? "brought.mjs kept/" : "kept/"), "and its Delete deletes the file selected, and nothing else");
    await press("Escape");
    rmSync(disk, { recursive: true, force: true });
  }

  // **A project of the page's storage**: the folder made one from the menu,
  // its tree in the dock, the session started again in it, importing its
  // modules and keeping its defs there; and the folder copied out of the page,
  // as a zip, and back in.
  {
    const press = (name, mods = "") => host(`host.pressKey(${BAR}, ${JSON.stringify(name)}, ${JSON.stringify(mods)})`);
    /** Every file of folder `path` of the storage, with its text. */
    const held = (path) =>
      evaluate(`(async () => {
        const out = [];
        const walk = async (dir, at) => {
          for await (const [name, handle] of dir.entries()) {
            if (handle.kind === "directory") await walk(handle, at + name + "/");
            else out.push(at + name + ": " + (await (await handle.getFile()).text()));
          }
        };
        try {
          let dir = await navigator.storage.getDirectory();
          for (const part of ${JSON.stringify(path)}.split("/")) dir = await dir.getDirectoryHandle(part);
          await walk(dir, "");
        } catch {}
        return JSON.stringify(out.sort());
      })()`);
    const until = async (test, ms = 10000) => {
      for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) if (await test()) return true;
      return false;
    };
    /** The folder `path` shown in the dialog that is up. */
    const goTo = async (path) => {
      await press("l", "ctrl");
      await press("a", "ctrl");
      await host(`host.typeText(${BAR}, ${JSON.stringify(path)})`);
      await press("Return");
      await sleep(800);
    };
    await evaluate(`(async () => {
      const piece = await (await navigator.storage.getDirectory()).getDirectoryHandle("piece", { create: true });
      const parts = await piece.getDirectoryHandle("parts", { create: true });
      const out = await (await parts.getFileHandle("level.mjs", { create: true })).createWritable();
      await out.write("export const level = 41;\\n");
      await out.close();
      return true;
    })()`);
    let from = (await post()).length;
    await host(`host.verb(${BAR}, "new_project")`);
    await sleep(1000);
    await goTo("/piece");
    await press("Tab");
    await press("Return");
    check(await until(async () => (await held("piece")).includes("clausters-project.json")), "New Project makes a folder of the storage one");
    const tree = () => host(`return String((await host.query(${TREE}))?.props?.path ?? "")`).catch(() => "");
    check(await until(async () => (await tree()) === "/piece"), "its tree is in the dock");
    check(await waitFor("JavaScript worker ready", from, 20000), "and the session starts again in it");
    await host(`host.verb(${BAR}, "new_file")`);
    await sleep(800);
    const files = (await host(`return (await host.dockCall({ verb: "layout" })).panes`)).map((p) => p.id).filter((id) => id >= FILE);
    from = await run(`import { level } from "./parts/level.mjs"; level + 1`, Math.max(...files));
    check(await waitFor("-> 42", from), "which imports a module of the project, read from the storage");
    from = await run(
      `import { FaustDef, Project, Session, SynthDef } from "clausters"; import { control, out, sine } from "clausters/defs"; ` +
        `const s = await Session.live(); await new SynthDef("piece_tone", out(0, sine(660).mul(control("amp", 0)))).send(s.server); ` +
        `await FaustDef.fromSource("piece_faust", "process = 0;").send(s.server); ` +
        `(await Project.find()).root`,
      await codeTab(),
    );
    check(await waitFor('-> "/piece"', from, 30000), "is in the project");
    const inside = await held("piece");
    check(inside.includes("defs/synthdefs/piece_tone.json") && inside.includes("defs/faustdefs/piece_faust.json"),
      "and keeps its defs of both families in it");

    // a delete in the tree: asked first, and of the entry selected
    const gone = (what) =>
      evaluate(`(async () => {
        const piece = await (await navigator.storage.getDirectory()).getDirectoryHandle("piece");
        if (${JSON.stringify(what)} === "make") await piece.getDirectoryHandle("0 gone", { create: true });
        for await (const name of piece.keys()) if (name === "0 gone") return false;
        return true;
      })()`);
    await gone("make");
    await host(`host.set(${TREE}, { refresh: 1, focus: 1 })`);
    await sleep(800);
    const inTree = (name) => host(`host.pressKey(${TREE - 1}, ${JSON.stringify(name)})`);
    await inTree("Home");
    await sleep(300);
    const askDelete = async () => {
      await host(`host.verb(${TREE - 1}, "project:delete")`);
      await sleep(800);
    };
    await askDelete();
    await press("Return");
    await sleep(800);
    check(!(await gone()), "the tree's Delete asks first, where Enter is Cancel");
    await askDelete();
    await press("Tab");
    await press("space");
    check(await until(() => gone()), "and its Delete deletes the folder selected");
    check((await held("piece")) === inside, "and nothing else of the project");

    // a project already in the storage, opened again: a folder at its root
    await host(`host.verb(${BAR}, "close_project")`);
    check(await until(async () => (await tree()) !== "/piece"), "Close Project leaves the folder");
    from = (await post()).length;
    await host(`host.verb(${BAR}, "open_project")`);
    await sleep(1000);
    await goTo("/piece");
    await press("Tab");
    await press("Return");
    check(await until(async () => (await tree()) === "/piece"), "and Open Project opens it again");
    check(await waitFor("JavaScript worker ready", from, 20000), "with the session started again in it");
    from = await run(
      `import { Session as Live } from "clausters"; ((await (await Live.live()).server.queryDefs(["piece_tone"]))[0]).exists`,
      await codeTab(),
    );
    check(await waitFor("-> true", from), "on the engine, where the project's defs are known again");

    // out of the page: the folder as a zip, unpacked on the disk
    const disk = mkdtempSync(join(tmpdir(), "editor-page-project-"));
    const dirs = JSON.parse(await evaluate(`(async () => {
      const out = [];
      for await (const [name, handle] of (await navigator.storage.getDirectory()).entries()) {
        if (handle.kind === "directory" && !name.startsWith(".")) out.push(name);
      }
      return JSON.stringify(out.sort());
    })()`));
    await evaluate(`(() => {
      const made = URL.createObjectURL.bind(URL);
      URL.createObjectURL = (blob) => { globalThis.__downloaded = blob; return made(blob); };
      return true;
    })()`);
    await host(`host.verb(${BAR}, "opfs")`);
    await sleep(1000);
    await goTo("/");
    for (let i = 0; i <= dirs.indexOf("piece"); i++) await press("Down");
    await sleep(200);
    for (let i = 0; i < 5; i++) await press("Tab", "shift");
    await press("space");
    await until(() => evaluate("Boolean(globalThis.__downloaded)"));
    const zip = await evaluate(`(async () => {
      const bytes = new Uint8Array(await globalThis.__downloaded.arrayBuffer());
      let text = "";
      for (const byte of bytes) text += String.fromCharCode(byte);
      return btoa(text);
    })()`);
    writeFileSync(join(disk, "piece.zip"), Buffer.from(zip, "base64"));
    execFileSync("python3", ["-m", "zipfile", "-e", join(disk, "piece.zip"), disk]);
    const onDisk = readdirSync(join(disk, "piece"), { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => join(entry.parentPath, entry.name))
      .map((file) => `${relative(join(disk, "piece"), file)}: ${readFileSync(file, "utf8")}`)
      .sort();
    check(JSON.stringify(onDisk) === inside, "Download of a folder is a zip of it, with every file as it is");
    if (process.env.KEEP_PROJECT) cpSync(join(disk, "piece"), process.env.KEEP_PROJECT, { recursive: true });

    // and back in, under another name
    if (page.chooseNext) {
      renameSync(join(disk, "piece"), join(disk, "returned"));
      await page.chooseNext(join(disk, "returned"));
      await press("Escape");
      await sleep(300);
      await host(`host.verb(${BAR}, "opfs")`);
      await sleep(1000);
      await goTo("/");
      for (let i = 0; i < 3; i++) await press("Tab", "shift");
      await page.press(" ", "Space");
      check(await until(async () => (await held("returned")) === inside), "Upload a folder copies one from the disk whole");
    }
    await press("Escape");
    rmSync(disk, { recursive: true, force: true });

    from = (await post()).length;
    await host(`host.verb(${BAR}, "close_project")`);
    check(await waitFor("JavaScript worker ready", from, 20000), "Close Project starts the session again, in none");
    from = await run(
      `import { Session as Live } from "clausters"; ((await (await Live.live()).server.queryDefs(["piece_tone"]))[0]).exists`,
      await codeTab(),
    );
    check(await waitFor("-> false", from), "where the project's defs are not known");
  }

  // The documentation: the editor's book and the package's.
  const documents = await host(`return (await host.query(${DOCS})).props.documents`);
  check(documents > 3, "the documentation holds the editor's book and the package's");
  const books = await host(`return (await host.query(${DOCS})).props.books`);
  const own = (typeof books === "string" ? JSON.parse(books) : books).find((b) => b.prefix === "");
  const chapters = own.parts.flatMap((p) => p.chapters.map((c) => c.path));
  check(
    chapters.join() ===
      "page.md,editor.md,projects.md,files.md,applications.md,audio.md,multitrack.md,notes.md,score.md,curves.md",
    "the editor's book is the page's: its start, the shared chapters and the applications, not the desktop's Python session",
  );

  // An application the bar opens is on a page of its own, where the bar
  // shows its menu: the session's tools, entries of the editor's menu, go
  // with the editor's menu, and are there again on the editor's page.
  {
    const interrupt = () => host(`return (await host.query(${BAR + 4})).props.shown`);
    const shownTool = async (want) => {
      for (let i = 0; i < 30; i++) {
        if (Boolean(await interrupt()) === want) return true;
        await sleep(100);
      }
      return false;
    };
    const panes = async () => (await host(`return (await host.dockCall({ verb: "layout" })).panes`)).map((p) => p.id);
    const held = await panes();
    // **A folder somebody put among the working folders is not one**: the
    // sweep an application makes on its way in leaves it, and takes only
    // the folders a tab made and marked
    await evaluate(`(async () => {
      let dir = await navigator.storage.getDirectory();
      for (const name of [".cache", "clausters", "work", "ProjectTest"]) dir = await dir.getDirectoryHandle(name, { create: true });
      const file = await (await dir.getFileHandle("take.wav", { create: true })).createWritable();
      await file.write("samples");
      await file.close();
    })()`);
    await host(`host.verb(${BAR}, "app:notes")`);
    check(await shownTool(false), "the session's tools are not on an application's page");
    // **File > OPFS, in every application's menu and the editor's**: the
    // page's storage over the window, where a folder is made and deleted,
    // and which closes with nobody hearing of it
    const notes = (await panes()).find((id) => !held.includes(id));
    const work = await evaluate(`(async () => {
      let dir = await navigator.storage.getDirectory();
      for (const name of [".cache", "clausters", "work"]) dir = await dir.getDirectoryHandle(name);
      const out = [];
      for await (const [name, handle] of dir.entries()) {
        if (handle.kind !== "directory") continue;
        const marked = await handle.getFileHandle(".clausters-work").then(() => true, () => false);
        out.push(name + (marked ? ":marked" : ""));
      }
      return out.sort().join(" ");
    })()`);
    check(/(^| )ProjectTest( |$)/.test(work), `a folder put among the working folders stays (${work})`);
    check(/:marked/.test(work), "beside the application's working folder, marked as its own");
    const fileMenu = async (win) => {
      const menu = await host(`return (await host.query(${win})).props.menu`);
      const bar = typeof menu === "string" ? JSON.parse(menu) : menu;
      return bar.find((m) => m.label === "File").menu.map((e) => e.label ?? e).join(" ");
    };
    check((await fileMenu(BAR)).includes("Save As... - OPFS - Preferences..."), "the editor's File menu has OPFS, after saving");
    check((await fileMenu(notes)).includes(" - OPFS - "), "and so has an application's");
    const root = () =>
      evaluate(`(async () => {
        const out = [];
        for await (const name of (await navigator.storage.getDirectory()).keys()) out.push(name);
        return JSON.stringify(out.sort());
      })()`);
    const before = await root();
    for (const win of [notes, BAR]) {
      const press = (name, mods = "") => host(`host.pressKey(${win}, ${JSON.stringify(name)}, ${JSON.stringify(mods)})`);
      const back = async (n) => {
        for (let i = 0; i < n; i++) await press("Tab", "shift");
        await press("space");
        await sleep(800);
      };
      await host(`host.verb(${win}, "opfs")`);
      await sleep(1000);
      await back(2); // New folder: with nothing selected, the last tool
      await press("a", "ctrl");
      await host(`host.typeText(${win}, "0 managed")`);
      await press("Return");
      await sleep(800);
      check((await root()) === JSON.stringify([...JSON.parse(before), "0 managed"].sort()), `OPFS makes a folder in the page's storage (${win === BAR ? "the editor" : "an application"})`);
      await back(2); // Delete: the folder made is selected
      await press("Tab");
      await press("space");
      await sleep(800);
      check((await root()) === before, "and deletes the one selected");
      await press("Escape");
      await sleep(300);
    }
    await host(`await host.dockCall({ verb: "page", name: "Code" })`);
    check(await shownTool(true), "and are back on the editor's page");
  }

  // Closing the last tab, its changes let go in the close form, closes it as
  // any other: a pane saying no file is open holds its place in the dock.
  {
    const files = async () =>
      (await host(`return (await host.dockCall({ verb: "layout" })).panes`)).filter((p) => p.id >= FILE);
    const discard = (win) =>
      host(`host.pressKey(${win}, "Tab", "shift"); host.pressKey(${win}, "Tab", "shift"); host.pressKey(${win}, "Return");`);
    const closeTab = async (win) => {
      await host(`host.set(${win + 2}, { focus: 1 }); host.typeText(${win}, "z");`);
      await sleep(300);
      await host(`host.verb(${win}, "close_tab")`);
      await sleep(500);
      await discard(win);
      await sleep(800);
    };
    for (let open = await files(); open.length > 1; open = await files()) await closeTab(open[open.length - 1].id);
    const [last] = await files();
    await closeTab(last.id);
    const panes = await host(`return (await host.dockCall({ verb: "layout" })).panes`);
    const held = panes.find((p) => p.title === "No file open");
    check((await files()).length === 0 && Boolean(held), "closing the last tab leaves no file open, and says so");
    check(JSON.stringify(held?.rect) === JSON.stringify(last.rect), "in the tab's place, the dock as it was");
  }

  // A window's canvas pastes without asking the browser for its clipboard:
  // a browser that fires no `paste` on a canvas answers a read with a button
  // the person has to press, so Ctrl+V on a take must not read. Last, since
  // it leaves a window with a change in it.
  {
    await evaluate(`(async () => {
      const rate = 48000, frames = rate;
      const data = new Int16Array(frames * 2);
      for (let i = 0; i < data.length; i++) data[i] = Math.round(Math.sin(i * 0.01) * 8000);
      const bytes = new Uint8Array(44 + data.byteLength);
      const v = new DataView(bytes.buffer);
      const w = (o, s) => { for (let i = 0; i < 4; i++) bytes[o + i] = s.charCodeAt(i); };
      w(0, "RIFF"); v.setUint32(4, 36 + data.byteLength, true); w(8, "WAVE"); w(12, "fmt ");
      v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 2, true);
      v.setUint32(24, rate, true); v.setUint32(28, rate * 4, true); v.setUint16(32, 4, true);
      v.setUint16(34, 16, true); w(36, "data"); v.setUint32(40, data.byteLength, true);
      bytes.set(new Uint8Array(data.buffer), 44);
      const f = await (await navigator.storage.getDirectory()).getFileHandle("e2e-take.wav", { create: true });
      const s = await f.createWritable(); await s.write(bytes); await s.close();
      // what the host writes and reads of the browser's clipboard, counted
      const clip = navigator.clipboard;
      const write = clip.writeText.bind(clip), read = clip.readText.bind(clip);
      globalThis.__written = null; globalThis.__reads = 0;
      clip.writeText = (t) => { globalThis.__written = t; return write(t).catch(() => {}); };
      clip.readText = () => { globalThis.__reads++; return read(); };
      return true;
    })()`);
    const take = await host(`return await host.openApp("audio", { path: "/e2e-take.wav" }, 60)`);
    const history = () => host(`return await host.callApp(${take}, { query: "history" }, 30)`);
    for (let i = 0; i < 100 && (await host(`return (await host.callApp(${take}, { query: "actions" }, 30))?.save?.pending`)); i++) {
      await sleep(100);
    }
    await sleep(500);
    await host(`host.verb(${take}, "select_all"); host.verb(${take}, "copy"); return true`);
    let copied = null;
    for (let i = 0; i < 50 && !copied; i++) {
      await sleep(100);
      copied = await evaluate("globalThis.__written");
    }
    await page.click(700, 450);
    await sleep(300);
    const before = (await history()).version;
    await page.paste(copied ?? "");
    let after = before;
    for (let i = 0; i < 50 && after === before; i++) {
      await sleep(100);
      after = (await history()).version;
    }
    check(after !== before, "Ctrl+V on a take's window pastes the take's copy");
    check((await evaluate("globalThis.__reads")) === 0, "and asks the browser for no read of its clipboard");
  }

  // A page left with work unsaved, as a crash or a reload leaves it: it opens
  // again as it was, not saved, with nothing asked. Last, since it is another
  // page.
  {
    // on whichever page: an application's is a page of its own, shown as it
    // opens
    const files = async () =>
      (await host(`return (await host.dockCall({ verb: "layout" })).members`)).filter((id) => id >= FILE);
    const unsaved = async () => (await host(`return (await host.dockCall({ verb: "unsaved" })).unsaved`));
    const text = "// kept across a reload\n";
    await host(`host.verb(${BAR}, "new_file"); return true`);
    await sleep(800);
    const tab = (await files()).pop();
    await host(`host.set(${tab + 2}, { focus: 1, text: "" }); host.typeText(${tab}, ${JSON.stringify(text.trim())}); return true`);
    check((await unsaved()).length === 1, "the take pasted into is unsaved");
    // what a hand leaves for some seconds is kept
    await sleep(12000);
    await page.reload();
    await sleep(500);
    await attached();
    let found = [];
    let takes = [];
    for (let i = 0; i < 100 && !(found.length && takes.length); i++) {
      await sleep(200);
      found = [];
      for (const id of await files()) {
        const { props } = await host(`return await host.query(${id + 2})`);
        if (String(props.text ?? "").trim() === text.trim() && Number(props.dirty)) found.push(id);
      }
      takes = await unsaved();
    }
    check(found.length === 1, "an unsaved file opens again after a reload, not saved");
    check(takes.length === 1, "and so does an application's document");
    check((await post()).includes("Opened again with the changes the last run did not save"), "and the post window says so");
  }

  console.log(failures ? `${failures} failed` : "all passed");
  await finish(failures ? 1 : 0);
} catch (error) {
  console.error(error);
  await finish(1);
}
