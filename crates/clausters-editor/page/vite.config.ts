// The editor as a page (./build.sh): index.html and src/, the editor's
// application built for the page in editor/, and the session's two workers.
//
// The page loads the clausters web package from `./clausters/` beside it
// (VITE_CLAUSTERS says otherwise), which is served rather than bundled: its
// engine and its GUI host load their wasm and their worklet from where its
// modules are. Beside the page go the editor's own book (`docs/`: the
// chapters its `docs/SUMMARY.md` lists, with the list of its pages),
// TypeScript's library declarations (`typescript/`),
// which the code intelligence reads, the startup code a session runs where
// its user has none (`startup.mjs`), and the licenses (`licenses/`,
// `COPYING`).

import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url));

/** The crate, which holds the editor's book and its licenses. */
const EDITOR = "../";

/** The editor's book, TypeScript's library, the startup code and the licenses, copied beside the page. */
function besideThePage(): Plugin {
  let write = true;
  let out = here("./dist");
  return {
    name: "beside-the-page",
    apply: "build",
    configResolved(config) {
      write = config.build.write;
      // `--outDir` names another folder (the optimized build's).
      out = resolve(config.root, config.build.outDir);
    },
    closeBundle() {
      if (!write) return;
      // The licenses travel with the copies, as with the application's.
      cpSync(here(`${EDITOR}licenses`), `${out}/licenses`, { recursive: true });
      cpSync(here("../../../COPYING"), `${out}/COPYING`);
      // The page's book is its own JavaScript chapters (`docs/` here) and
      // the chapters the desktop shares with it (the crate's `docs/`), as
      // its own table of contents (`docs/SUMMARY.md` here) lists them: the
      // desktop's Python pages stay out of it, and the page's out of the
      // desktop's.
      const summary = readFileSync(here("./docs/SUMMARY.md"), "utf8");
      const pages = [...summary.matchAll(/\]\(([^)]+\.md)\)/g)].map((m) => m[1]);
      mkdirSync(`${out}/docs`, { recursive: true });
      writeFileSync(`${out}/docs/SUMMARY.md`, summary);
      for (const page of pages) {
        const own = here(`./docs/${page}`);
        cpSync(existsSync(own) ? own : here(`${EDITOR}docs/${page}`), `${out}/docs/${page}`);
      }
      writeFileSync(`${out}/docs/pages.json`, `${JSON.stringify(pages)}\n`);
      cpSync(here("./startup.mjs"), `${out}/startup.mjs`);
      mkdirSync(`${out}/typescript`, { recursive: true });
      const lib = here("./node_modules/typescript/lib");
      for (const name of readdirSync(lib)) {
        if (/^lib\..*\.d\.ts$/.test(name)) cpSync(`${lib}/${name}`, `${out}/typescript/${name}`);
      }
    },
  };
}

export default defineConfig({
  plugins: [besideThePage()],
  base: "./",
  worker: { format: "es" },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2022",
    // TypeScript is the code intelligence's worker, loaded once, apart from the page.
    chunkSizeWarningLimit: 12000,
  },
});
