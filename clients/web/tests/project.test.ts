// The project a program is in, under node: how it is found and made, as the
// Python client's `tests/test_project.py` checks it over the same disk.

import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { Project } from "../src/project.ts";

const FILE = "clausters-project.json";

async function inFolder(body: (dir: string) => Promise<void>): Promise<void> {
    const dir = await realpath(await mkdtemp(join(tmpdir(), "clausters-project-")));
    const named = process.env["CLAUSTERS_PROJECT"];
    delete process.env["CLAUSTERS_PROJECT"];
    try {
        await body(dir);
    } finally {
        if (named === undefined) delete process.env["CLAUSTERS_PROJECT"];
        else process.env["CLAUSTERS_PROJECT"] = named;
        await rm(dir, { recursive: true, force: true });
    }
}

test("making one writes its file and nothing else", () => inFolder(async (dir) => {
    const song = join(dir, "song");
    await mkdir(song);
    await writeFile(join(song, "piece.mjs"), "");
    const project = await Project.create(song);
    assert.equal(project.root, song);
    assert.deepEqual((await readdir(song)).sort(), [FILE, "piece.mjs"]);
    assert.deepEqual(JSON.parse(await readFile(join(song, FILE), "utf8")), { format: 1 });
    // one that is there is answered as it is, its own keys kept
    await writeFile(join(song, FILE), '{"format": 1, "mine": 2}');
    assert.equal((await Project.create(song)).root, song);
    assert.equal(JSON.parse(await readFile(join(song, FILE), "utf8")).mine, 2);
    assert.equal(project.path("takes", "a.wav"), `${song}/takes/a.wav`);
    assert.equal(project.path("/elsewhere", "a.wav"), "/elsewhere/a.wav");
}));

test("the nearest is found, and the variable goes first", () => inFolder(async (dir) => {
    assert.equal(await Project.find(dir), null);
    await writeFile(join(dir, "clausters.toml"), "[server]\n");
    assert.equal(await Project.find(dir), null, "configuration makes no project");
    const outer = await Project.create(join(dir, "outer"));
    const inner = await Project.create(join(dir, "outer", "inner"));
    const deep = inner.path("a", "b");
    await mkdir(deep, { recursive: true });
    assert.equal((await Project.find(deep))?.root, inner.root);
    assert.equal((await Project.find(outer.root))?.root, outer.root);
    process.env["CLAUSTERS_PROJECT"] = outer.root;
    assert.equal((await Project.find(deep))?.root, outer.root);
    process.env["CLAUSTERS_PROJECT"] = dir;
    await assert.rejects(Project.find(deep), /CLAUSTERS_PROJECT/);
}));
