#!/usr/bin/env node
// Runs the pages of `examples/` as tests: each is opened in headless Chrome,
// its cells are run in order (`runCells`, examples/cells.js), and it fails when
// a cell throws, when the page logs an error, or when it does not end in time.
// A page with no cells only has to load.
//
//   node tools/run-examples.mjs                # every page
//   node tools/run-examples.mjs views/ basics/tempo
//   node tools/run-examples.mjs --jobs 4 --timeout 60 --lines 5
//
// Each page leaves its picture and what it logged in the repository's
// target/examples/web/. The browser makes no sound. Build the package first
// (`./build.sh`).
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join, relative } from "node:path";
import { parseArgs } from "node:util";

const root = join(import.meta.dirname, "..");
const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
        jobs: { type: "string", default: "3" },
        timeout: { type: "string", default: "90" },
        lines: { type: "string", default: "0" },
        size: { type: "string", default: "1280x1600" },
        list: { type: "boolean", default: false },
    },
});

const pages = readdirSync(join(root, "examples"), { recursive: true })
    .filter((path) => path.endsWith(".html") && !path.startsWith("out/"))
    .filter((path) => positionals.length === 0 || positionals.some((p) => path.includes(p)))
    .sort();
if (values.list) {
    console.log(pages.join("\n"));
    process.exit(0);
}
if (pages.length === 0) {
    console.error("no page has that in its path");
    process.exit(2);
}

const out = join(root, "../../target/examples/web");
mkdirSync(out, { recursive: true });
mkdirSync(join(root, "browser-profiles"), { recursive: true });
const profile = mkdtempSync(join(root, "browser-profiles/examples."));

const freePort = () => new Promise((done) => {
    const probe = createServer().listen(0, "127.0.0.1", () => {
        const { port } = probe.address();
        probe.close(() => done(port));
    });
});
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const [port, debugging] = [await freePort(), await freePort()];
const files = spawn("python3", [join(root, "tools/serve.py"), String(port), "127.0.0.1"],
    { stdio: "ignore" });
const browser = spawn(process.env.CHROME ?? "google-chrome", [
    "--headless=new", "--no-sandbox", "--disable-gpu", "--enable-unsafe-swiftshader",
    "--mute-audio",
    // Several pages at once: the ones behind keep their timers.
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
    "--password-store=basic", "--autoplay-policy=no-user-gesture-required",
    "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
    "--disable-dev-shm-usage", "--disable-background-networking", "--disable-breakpad",
    "--no-first-run", `--remote-debugging-port=${debugging}`, `--user-data-dir=${profile}`, "about:blank",
], { stdio: "ignore", detached: true });

function end() {
    try {
        process.kill(-browser.pid, "SIGKILL");
    } catch {
        // it has ended already
    }
    files.kill();
}
process.on("SIGINT", () => { end(); process.exit(130); });
process.on("SIGTERM", () => { end(); process.exit(143); });

/** One page's DevTools connection: commands by id, and its events by name. */
async function connect(url) {
    const socket = new WebSocket(url);
    await new Promise((done, fail) => { socket.onopen = done; socket.onerror = fail; });
    const waiting = new Map();
    const heard = new Map();
    let last = 0;
    socket.onmessage = ({ data }) => {
        const message = JSON.parse(data);
        if (message.id === undefined) heard.get(message.method)?.(message.params);
        else {
            waiting.get(message.id)(message);
            waiting.delete(message.id);
        }
    };
    return {
        on: (method, handler) => heard.set(method, handler),
        send: (method, params = {}) => new Promise((done, fail) => {
            waiting.set(++last, ({ result, error }) => (error ? fail(new Error(error.message)) : done(result)));
            socket.send(JSON.stringify({ id: last, method, params }));
        }),
        close: () => socket.close(),
    };
}

async function run(path) {
    const started = Date.now();
    // A window of its own: of the tabs of one window only the front one is
    // visible, and a hidden page is given no frame to draw.
    const { targetId } = await chrome.send("Target.createTarget",
        { url: "about:blank", newWindow: true, width, height });
    const tab = await connect(`ws://127.0.0.1:${debugging}/devtools/page/${targetId}`);
    const faults = [];
    const described = ({ exceptionDetails: { exception, text } }) =>
        exception?.description ?? exception?.value ?? text;
    tab.on("Runtime.exceptionThrown", (event) => faults.push(described(event)));
    tab.on("Runtime.consoleAPICalled", ({ type, args }) => {
        if (type === "error") faults.push(args.map((a) => a.value ?? a.description).join(" "));
    });
    const loaded = new Promise((done) => { tab.on("Page.loadEventFired", done); });
    let said = "";
    const body = (async () => {
        await tab.send("Runtime.enable");
        await tab.send("Page.enable");
        const isolated = readFileSync(join(root, "examples", path), "utf8").includes("isolated: true");
        const url = `http://127.0.0.1:${port}/examples/${path}${isolated ? "?isolated" : ""}`;
        await tab.send("Page.navigate", { url });
        await loaded;
        const { result, exceptionDetails } = await tab.send("Runtime.evaluate", {
            expression: "globalThis.runCells?.()", awaitPromise: true, returnByValue: true,
        });
        if (exceptionDetails) faults.push(described({ exceptionDetails }));
        else said = result.value ?? "";
        const { result: source } = await tab.send("Runtime.evaluate",
            { expression: "document.documentElement.outerHTML.includes('/cells.js')" });
        if (source.value && said === "" && !exceptionDetails) faults.push("no cell of it ran");
        if (said === "") await sleep(1500);
        await sleep(300);        // the last frame of what it opened
    })();
    let late = false;
    await Promise.race([body, sleep(Number(values.timeout) * 1000).then(() => { late = true; })]);
    if (late) faults.push(`did not end in ${values.timeout} s`);
    const name = path.replace(/\.html$/, "").replaceAll("/", "-");
    try {
        // the picture once it is still: a window draws its samples as they are read
        let { data } = await tab.send("Page.captureScreenshot", { format: "png" });
        for (let i = 0, same = 0; i < 9 && same < 2; i++) {
            await sleep(1000);
            const next = (await tab.send("Page.captureScreenshot", { format: "png" })).data;
            same = next === data ? same + 1 : 0;
            data = next;
        }
        writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
        if (said === "") {
            const text = await tab.send("Runtime.evaluate", { expression: "document.body.innerText" });
            said = text.result.value ?? "";
        }
    } catch (error) {
        faults.push(`no picture: ${error.message}`);
    }
    writeFileSync(join(out, `${name}.txt`), `${said}\n${faults.join("\n")}\n`);
    tab.close();
    await chrome.send("Target.closeTarget", { targetId });
    const seconds = ((Date.now() - started) / 1000).toFixed(1).padStart(6);
    console.log(`${faults.length ? "FAILED" : "ok    "} ${seconds} s  ${path}`);
    for (const fault of new Set(faults)) console.log(`    ${String(fault).split("\n").slice(0, 4).join("\n    ")}`);
    const lines = Number(values.lines);
    if (lines > 0) console.log(said.trimEnd().split("\n").slice(-lines).map((l) => `    | ${l}`).join("\n"));
    return faults.length === 0;
}

let failed = 0;
let chrome; // the browser's own connection, which opens and closes the windows
const [width, height] = values.size.split("x").map(Number);
try {
    for (let tries = 0; ; tries++) {
        try {
            const version = await fetch(`http://127.0.0.1:${debugging}/json/version`);
            await fetch(`http://127.0.0.1:${port}/package.json`);
            chrome = await connect((await version.json()).webSocketDebuggerUrl);
            break;
        } catch (error) {
            if (tries === 100) throw error;
            await sleep(100);
        }
    }
    const left = [...pages];
    await Promise.all(Array.from({ length: Math.max(1, Number(values.jobs)) }, async () => {
        while (left.length > 0) if (!(await run(left.shift()))) failed++;
    }));
} finally {
    end();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
console.log(`${pages.length - failed} of ${pages.length} ran to their end: ${relative(process.cwd(), out)}`);
process.exit(failed ? 1 : 0);
