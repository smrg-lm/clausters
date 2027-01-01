#!/usr/bin/env node
// Type-checks the module scripts of the pages (`examples/**/*.html`) against the
// package's own declarations: the call with an argument the function does not
// take, the name that is no longer exported. JavaScript runs both in silence.
//
//   node tools/check-examples.mjs            # every page
//   node tools/check-examples.mjs basics/    # the ones with this in their path
//
// It needs dist/ (`npm run build`).
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";

const root = join(import.meta.dirname, "..");
const wanted = process.argv.slice(2);
const pages = readdirSync(join(root, "examples"), { recursive: true })
    .filter((path) => path.endsWith(".html") && !path.startsWith("out/"))
    .filter((path) => wanted.length === 0 || wanted.some((p) => path.includes(p)));

// What `document.getElementById` answers is any element to the checker, and a
// page reads the button or the slider it wrote: not what this looks for.
// Nor is the detail of an event an element of its own sends, or the module of a
// bundle a page imports, which is written when its authoring script runs.
const DOM = /^TS2339: .* does not exist on type '(HTML)?(Element|EventTarget|Event)'/;
const AUTHORED = /^TS(2882|2307): .*'(\.\.\/)+out\//;

// The scripts go to a tree with the shape of examples/, beside it, so that an
// import by a relative path means what it means in the page, and each keeps the
// lines it has there.
const tree = mkdtempSync(join(root, ".examples-check-"));
let faults = 0;
try {
    for (const path of pages) {
        const html = readFileSync(join(root, "examples", path), "utf8");
        let n = 0;
        for (const match of html.matchAll(/<script type="module">([\s\S]*?)<\/script>/g)) {
            const before = html.slice(0, match.index).split("\n").length - 1;
            const name = join(tree, `${path}.${n++}.js`);
            mkdirSync(dirname(name), { recursive: true });
            writeFileSync(name, "\n".repeat(before) + match[1]);
        }
    }
    writeFileSync(join(tree, "tsconfig.json"), JSON.stringify({
        compilerOptions: {
            allowJs: true, checkJs: true, noEmit: true, skipLibCheck: true, strict: false,
            target: "esnext", module: "esnext", moduleResolution: "bundler",
            lib: ["esnext", "dom", "dom.iterable"], types: [], rootDirs: [".", "../examples"],
        },
        include: ["**/*.js"],
    }));
    const { stdout } = spawnSync(join(root, "node_modules/.bin/tsc"),
        ["--pretty", "false", "-p", tree], { encoding: "utf8", cwd: tree });
    for (const line of stdout.split("\n")) {
        const at = line.match(/^(.*\.html)\.\d+\.js\((\d+),\d+\): error (.*)$/);
        if (!at || DOM.test(at[3]) || AUTHORED.test(at[3])) continue;
        faults++;
        console.log(`examples/${at[1]}:${at[2]}: ${at[3]}`);
    }
} finally {
    rmSync(tree, { recursive: true, force: true });
}
console.log(`${pages.length} pages, ${faults} faults (${relative(process.cwd(), root) || "."})`);
process.exit(faults ? 1 : 0);
