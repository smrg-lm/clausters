#!/usr/bin/env node
// A hand on the editor as a page, kept open between calls.
//
//   page.mjs NAME        run in the background (`up.sh NAME page` does)
//
// The session is a folder of target/explore/, by its NAME, and its steps are
// taken by do.sh, as the desktop's: this is the other end of the same folder.
// What differs from the desktop's hand (hand.py):
//
//   - the pointer, the wheel and the keys are the browser's own, at pixels of
//     the page, and the picture is the page as the browser shows it: what a
//     partial redraw leaves behind is in it;
//   - `wheel X Y DY [MODS]` turns the wheel, DY pixels down (up if negative);
//   - `choose PATH` answers the next file picker the page opens with a file of
//     the disk (Upload... in a dialog); several, separated by commas;
//   - `carry X Y PATH` brings files of the disk in from the desktop and holds
//     them over that place, `drop X Y PATH` lets them go there (several,
//     separated by commas);
//   - `console` prints what the page said in its console since the last time;
//   - there is one window, the page, and no `window`, no `play`.
//
// The microphone hears a pluck a second, and nothing sounds.
import { spawn } from "node:child_process";
import { appendFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../../..");
const WORK = join(REPO, "target/explore", process.argv[2]);
const SIZE = [1280, 800];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

for (const folder of ["in", "outbox", "shots", "downloads"]) mkdirSync(join(WORK, folder), { recursive: true });
cpSync(join(REPO, "target/explore/material"), join(WORK, "files"), { recursive: true });

/** The microphone: a decaying tone at the start of every second, mono. */
function plucks(path, seconds = 8, rate = 48000) {
  const samples = new Int16Array(seconds * rate);
  for (let i = 0; i < samples.length; i++) {
    const at = (i % rate) / rate;
    samples[i] = 16000 * Math.exp(-6 * at) * Math.sin(2 * Math.PI * 330 * at);
  }
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + samples.byteLength, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate * 2, 28);
  head.writeUInt16LE(2, 32);
  head.writeUInt16LE(16, 34);
  head.write("data", 36);
  head.writeUInt32LE(samples.byteLength, 40);
  writeFileSync(path, Buffer.concat([head, Buffer.from(samples.buffer)]));
}
const mic = join(WORK, "microphone.wav");
plucks(mic);

const port = await new Promise((done) => {
  const probe = createServer().listen(0, "127.0.0.1", () => {
    const { port } = probe.address();
    probe.close(() => done(port));
  });
});
const PAGE = `http://127.0.0.1:${port}/`;
const server = spawn(process.execPath, [join(REPO, "crates/clausters-editor/page/scripts/serve.mjs"), String(port)], { stdio: "ignore" });
const profile = join(WORK, "profile");
const browser = spawn(
  process.env.CHROME ?? "google-chrome",
  [
    "--headless=new", "--disable-gpu", "--no-sandbox", "--enable-unsafe-swiftshader", "--mute-audio", "--password-store=basic",
    "--no-first-run", "--autoplay-policy=user-gesture-required",
    "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", `--use-file-for-fake-audio-capture=${mic}`,
    `--window-size=${SIZE.join(",")}`, "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ],
  { stdio: "ignore", detached: true },
);
function end(code) {
  try {
    process.kill(-browser.pid, "SIGKILL");
  } catch {}
  server.kill();
  process.exit(code);
}
process.on("SIGTERM", () => end(1));

let debug;
for (let i = 0; i < 100 && !debug; i++) {
  await sleep(100);
  if (existsSync(join(profile, "DevToolsActivePort"))) debug = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n")[0];
}
if (!debug) {
  console.log("the browser did not start");
  end(1);
}
const target = await (await fetch(`http://127.0.0.1:${debug}/json/new?about:blank`, { method: "PUT" })).json();
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok) => socket.addEventListener("open", ok, { once: true }));
const waiting = new Map();
const said = [];
let next = 0;
let chosen = [];
const send = (method, params = {}) =>
  new Promise((ok, no) => {
    waiting.set(++next, (m) => (m.error ? no(new Error(`${method}: ${m.error.message}`)) : ok(m.result)));
    socket.send(JSON.stringify({ id: next, method, params }));
  });
socket.addEventListener("message", ({ data }) => {
  const m = JSON.parse(data);
  if (m.id) {
    waiting.get(m.id)?.(m);
    waiting.delete(m.id);
  } else if (m.method === "Runtime.consoleAPICalled") {
    said.push(`${m.params.type}: ${m.params.args.map((a) => a.value ?? a.description ?? "").join(" ")}`);
  } else if (m.method === "Runtime.exceptionThrown") {
    said.push(`exception: ${m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text}`);
  } else if (m.method === "Page.fileChooserOpened") {
    send("DOM.setFileInputFiles", { files: chosen, backendNodeId: m.params.backendNodeId }).catch((e) => said.push(`choose: ${e.message}`));
  }
});
await send("Page.enable");
// a download lands in the session, never in the reader's own folder
await send("Page.setDownloadBehavior", { behavior: "allow", downloadPath: join(WORK, "downloads") });
await send("Runtime.enable");
await send("Emulation.setDeviceMetricsOverride", { width: SIZE[0], height: SIZE[1], deviceScaleFactor: 1, mobile: false });
await send("Page.setInterceptFileChooserDialog", { enabled: true });
await send("Page.navigate", { url: PAGE });

const BITS = { alt: 1, ctrl: 2, meta: 4, shift: 8 };
const bits = (mods = "") => mods.split("+").reduce((sum, m) => sum | (BITS[m] ?? 0), 0);
const MODIFIERS = {
  ctrl: { key: "Control", code: "ControlLeft", windowsVirtualKeyCode: 17 },
  shift: { key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 },
  alt: { key: "Alt", code: "AltLeft", windowsVirtualKeyCode: 18 },
};
const CODES = { Enter: 13, Return: 13, Escape: 27, Delete: 46, Backspace: 8, Tab: 9, Home: 36, End: 35, Left: 37, Up: 38, Right: 39, Down: 40, PageUp: 33, PageDown: 34, space: 32 };
const mouse = (type, x, y, more = {}) => send("Input.dispatchMouseEvent", { type, x: Number(x), y: Number(y), ...more });
let held = {};
const press = (x, y, mods, button = "left", clickCount = 1) => {
  held = { button, buttons: button === "left" ? 1 : 2 };
  return mouse("mousePressed", x, y, { ...held, clickCount, modifiers: bits(mods) });
};
const move = (x, y, mods) => mouse("mouseMoved", x, y, { ...held, modifiers: bits(mods) });
const release = async (x, y, mods, clickCount = 1) => {
  await mouse("mouseReleased", x, y, { button: held.button ?? "left", clickCount, modifiers: bits(mods) });
  held = {};
};
async function key(name, mods = "") {
  const full = { Left: "ArrowLeft", Right: "ArrowRight", Up: "ArrowUp", Down: "ArrowDown", Return: "Enter", space: " " }[name] ?? name;
  const letter = name.length === 1 ? name.toUpperCase() : "";
  const shifted = letter && bits(mods) & 8 ? letter : full;
  const code = /[A-Z]/.test(letter) ? `Key${letter}` : /[0-9]/.test(letter) ? `Digit${letter}` : name === "space" ? "Space" : full;
  const event = { key: shifted, code, modifiers: bits(mods), windowsVirtualKeyCode: CODES[name] ?? (/[A-Z0-9]/.test(letter) ? letter.charCodeAt(0) : /^F\d+$/.test(name) ? 111 + Number(name.slice(1)) : 0) };
  const text = bits(mods) & 7 ? undefined : full === "Enter" ? "\r" : full.length === 1 ? shifted : undefined;
  // a hand's modifiers go down first and come up last: the host reads which
  // are held from their own keys
  const keys = mods.split("+").filter((m) => MODIFIERS[m]);
  const modifier = (type, m, held) => send("Input.dispatchKeyEvent", { type, ...MODIFIERS[m], modifiers: bits(held.join("+")) });
  for (let n = 0; n < keys.length; n++) await modifier("rawKeyDown", keys[n], keys.slice(0, n + 1));
  await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...event, text });
  await send("Input.dispatchKeyEvent", { type: "keyUp", ...event });
  for (let n = keys.length - 1; n >= 0; n--) await modifier("keyUp", keys[n], keys.slice(0, n));
}

const paths = (list) => list.split(",").map((path) => resolve(path.trim()));

async function step(line) {
  const [verb, ...a] = line.split(" ").filter(Boolean);
  const mods = (at) => a[at] ?? "";
  if (verb === "click" || verb === "double") {
    await move(a[0], a[1], mods(2));
    for (let n = 1; n <= (verb === "double" ? 2 : 1); n++) {
      await press(a[0], a[1], mods(2), "left", n);
      await release(a[0], a[1], mods(2), n);
    }
  } else if (verb === "context") {
    await move(a[0], a[1]);
    await press(a[0], a[1], "", "right");
    await release(a[0], a[1], "");
  } else if (verb === "drag" || verb === "path") {
    const count = a.length - (a.length % 2);
    const points = [];
    for (let i = 0; i < count; i += 2) points.push([Number(a[i]), Number(a[i + 1])]);
    const m = a[count] ?? "";
    await move(...points[0], m);
    await press(...points[0], m);
    for (let i = 1; i < points.length; i++) {
      for (let t = 1; t <= 10; t++) {
        await move(points[i - 1][0] + ((points[i][0] - points[i - 1][0]) * t) / 10, points[i - 1][1] + ((points[i][1] - points[i - 1][1]) * t) / 10, m);
        await sleep(16);
      }
    }
    await release(...points.at(-1), m);
  } else if (verb === "hover" || verb === "move") await move(a[0], a[1], mods(2));
  else if (verb === "press") await press(a[0], a[1], mods(2));
  else if (verb === "release") await release(a[0], a[1], mods(2));
  else if (verb === "wheel") {
    // the wheel turns where the pointer is
    await mouse("mouseMoved", a[0], a[1], {});
    await mouse("mouseWheel", a[0], a[1], { deltaX: 0, deltaY: Number(a[2]), modifiers: bits(mods(3)) });
  } else if (verb === "key") await key(a[0], mods(1));
  else if (verb === "type") for (const c of line.slice(5)) await key(c === " " ? "space" : c, /[A-Z]/.test(c) ? "shift" : "");
  else if (verb === "wait") await sleep(Number(a[0]) * 1000);
  else if (verb === "choose") chosen = paths(line.slice(7));
  else if (verb === "carry" || verb === "drop") {
    // everything a file manager offers with a file: copy it, move it, link to it
    const data = { items: [], files: paths(a.slice(2).join(" ")), dragOperationsMask: 19 };
    const drag = (type) => send("Input.dispatchDragEvent", { type, x: Number(a[0]), y: Number(a[1]), data });
    await drag("dragEnter");
    await drag("dragOver");
    if (verb === "drop") await drag("drop");
  }
  else if (verb !== "look" && verb !== "console") throw new Error(`no such step: ${verb}`);
  await sleep(250);
}

let shots = 0;
async function take(line) {
  const answer = { step: line };
  try {
    await step(line);
  } catch (e) {
    answer.error = String(e);
  }
  const path = join(WORK, "shots", `${String(++shots).padStart(3, "0")}-page.png`);
  writeFileSync(path, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  answer.pictures = [{ window: 0, app: "page", title: "the page", path }];
  if (line === "console") answer.pictures.push(...said.splice(0).map((text) => ({ window: 0, app: "console", title: text.slice(0, 400), path: "" , error: "" })));
  appendFileSync(join(WORK, "journal.jsonl"), `${JSON.stringify(answer)}\n`);
  return answer;
}

for (let i = 0; i < 150; i++) {
  await sleep(200);
  const { result } = await send("Runtime.evaluate", { expression: "!!document.querySelector('#dock canvas')", returnByValue: true });
  if (result.value) break;
}
await sleep(1500);
console.log("ready", (await take("look")).pictures[0].path);
writeFileSync(join(WORK, "ready"), "ready");
let last = Date.now();
while (Date.now() - last < 3600e3) {
  const asks = readdirSync(join(WORK, "in")).filter((f) => f.endsWith(".txt")).sort();
  if (!asks.length) await sleep(30);
  for (const ask of asks) {
    last = Date.now();
    const line = readFileSync(join(WORK, "in", ask), "utf8");
    unlinkSync(join(WORK, "in", ask));
    const answer = line === "stop" ? { stopped: true } : await take(line);
    const name = join(WORK, "outbox", ask.replace(".txt", ""));
    writeFileSync(`${name}.tmp`, JSON.stringify(answer));
    renameSync(`${name}.tmp`, `${name}.json`);
    if (line === "stop") end(0);
  }
}
end(0);
