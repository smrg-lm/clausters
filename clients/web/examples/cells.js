/**
 * A page written as a notebook: what `# %%` is in a script.
 *
 * `page` says what the page is, and each `cell` is a title, some prose and a
 * function, with a button that runs it, its code to read and what it logged.
 * The cells run in order the first time (one waits for the one before it), and
 * then any of them again. "run all" runs what is left, which is also how
 * `tools/run-examples.mjs` runs a page as a test: `window.runCells()` rejects
 * with the first cell that throws.
 *
 * A page keeps what its cells share in variables of its module, as a script
 * does. `hear` plays what a page rendered to its storage; nothing else of the
 * client is in here.
 */
import { Buffer, Server, play } from "../dist/index.js";

const STYLE = `
  html, body { margin: 0; min-height: 100%; background: #0d0d12; color: #dddddd;
               font-family: system-ui, sans-serif; }
  main { padding: 16px; display: flex; flex-direction: column; gap: 12px;
         align-items: flex-start; max-width: 46rem; font-size: 13px; line-height: 1.5; }
  h1 { font-size: 18px; margin: 0; }
  h2 { font-size: 15px; margin: 12px 0 0; }
  a { color: #7fb4ff; }
  p, ul { margin: 0; }
  p + p { margin-top: 6px; }
  button, input, select { font: inherit; }
  button { padding: 4px 10px; }
  section { display: flex; flex-direction: column; gap: 8px; align-self: stretch; }
  pre { background: #1a1a22; padding: 8px 12px; margin: 0; font-size: 12px; overflow-x: auto; }
  pre.out { white-space: pre-wrap; }
  pre.out:empty { display: none; }
  pre.failed { outline: 1px solid #cc5555; }
  canvas { display: block; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
`;

const cells = [];
let main = null;
let all = null;
/** The cell whose output `log` writes to: the last one that ran. */
let current = null;

function element(tag, parent, html = "") {
  const made = document.createElement(tag);
  made.innerHTML = html;
  parent.append(made);
  return made;
}

/**
 * The page's title and what it shows. Called once, before the cells.
 *
 * `isolated` is for a page that opens an editing application, which runs over
 * shared memory: a browser grants it to a document served isolated, which
 * `tools/serve.py` does for an address that ends in `?isolated`, and the page
 * goes to that address by itself.
 */
export function page(title, prose, { isolated = false } = {}) {
  const query = new URLSearchParams(location.search);
  if (isolated && !globalThis.crossOriginIsolated && !query.has("isolated")) {
    query.set("isolated", "1");
    location.search = query.toString();
  }
  element("style", document.head).textContent = STYLE;
  main = document.querySelector("main") ?? element("main", document.body);
  const head = document.createElement("section");
  element("h1", head, title);
  element("div", head, prose);
  all = element("button", element("div", head), "run all");
  all.onclick = () => runCells().catch(() => {});
  main.prepend(head);
}

/**
 * One cell: its `title`, its `prose` (HTML) and the function it runs. What
 * the function answers is not used, and what it throws is written in its
 * output.
 */
export function cell(title, prose, body) {
  const section = element("section", main);
  element("h2", section, title);
  element("div", section, prose);
  const row = element("div", section);
  row.className = "row";
  const button = element("button", row, "run");
  const code = element("pre", element("details", row, "<summary>code</summary>"));
  code.textContent = String(body);
  const out = element("pre", section);
  out.className = "out";
  const it = { title, body, section, button, out, done: false };
  button.disabled = cells.length > 0;
  button.onclick = () => run(it).catch(() => {});
  cells.push(it);
}

/** A value as it is read: a record that has no text of its own, by its fields. */
function shown(value) {
  const text = String(value);
  return text === "[object Object]" ? JSON.stringify(value) : text;
}

/** One line in the output of the cell that is running, or that ran last. */
export function log(...what) {
  if (current) current.out.textContent += `${what.map(shown).join(" ")}\n`;
}

/** The time to hear something, in seconds: a page's `time.sleep`. */
export const wait = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));

/** A place in the cell that is running for one window, of that size: what a
 * page says to `open` where a script's window has the desktop. */
export function stage(width, height) {
  const place = element("div", current.section);
  place.style.cssText = `width: ${width}px; height: ${height}px; flex: none;`;
  // it goes with the window that was in it
  new MutationObserver(() => {
    if (place.childElementCount === 0) place.remove();
  }).observe(place, { childList: true });
  return place;
}

let player = null;

/** Each file of the page's storage, read into an engine of its own and played,
 * one after another: what a script leaves to a player of sound files. */
export async function hear(...paths) {
  player ??= await new Server().boot();
  for (const path of paths) {
    const take = await Buffer.read(path, { server: player });
    log(path);
    play(take);
    await wait(take.frames / take.sampleRate + 0.3);
    take.free();
  }
}

async function run(it) {
  for (const { button } of cells) button.disabled = true;
  all.disabled = true;
  current = it;
  it.out.textContent = "";
  it.out.classList.remove("failed");
  try {
    await it.body();
    it.done = true;
  } catch (error) {
    it.out.classList.add("failed");
    log(`error: ${error?.message ?? error}`);
    throw error;
  } finally {
    let before = true;
    for (const other of cells) {
      other.button.disabled = !before;
      before &&= other.done;
    }
    all.disabled = false;
  }
}

/** Every cell that has not run, in order; each again once they all have. */
export async function runCells() {
  const left = cells.filter((it) => !it.done);
  for (const it of left.length > 0 ? left : cells) await run(it);
  return cells.map((it) => `${it.title}\n${it.out.textContent}`).join("\n");
}

window.runCells = runCells;
