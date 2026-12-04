// A relative path a program types is the program's, whatever folder the server
// it talks to was started in.

import assert from "node:assert/strict";
import { access, mkdtemp, realpath, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { absolutePath, loopback, samePath, sentPath } from "../src/base/files.ts";
import type { Connection } from "../src/base/connection.ts";
import { OscNrtInterface } from "../src/base/connection.ts";
import { loadCore } from "../src/base/core.ts";
import { Buffer } from "../src/defs/buffer.ts";
import { SoundFile } from "../src/soundfile.ts";
import { hasServer, withServer } from "./ws-server.ts";

/** A carrier that says whether the other end has this machine's files. */
const over = (files: boolean): Connection => Object.assign(new OscNrtInterface(), { sharesFiles: () => files });

test("what a process is sent: absolute over this machine's files, as typed elsewhere", () => {
    const here = `${process.cwd()}/takes/a.wav`;
    assert.equal(sentPath("takes/a.wav", over(true)), here);
    assert.equal(sentPath("./x/../takes/a.wav", over(true)), here);
    assert.equal(sentPath("takes/a.wav", over(false)), "takes/a.wav");
    assert.equal(sentPath("takes/a.wav", new OscNrtInterface()), "takes/a.wav");
    assert.equal(absolutePath("/takes/a.wav"), "/takes/a.wav");
    assert.ok(loopback("localhost") && loopback("[::1]") && loopback("127.0.1.1"));
    assert.ok(!loopback("10.0.0.2") && !loopback("studio.local"));
    assert.ok(samePath("a.wav", "./x/../a.wav") && !samePath(null, null));
});

test("a server started elsewhere reads the program's files", { skip: !hasServer }, async () => {
    await loadCore();
    const away = process.cwd();
    const here = await realpath(await mkdtemp(join(tmpdir(), "clausters-paths-")));
    try {
        await withServer({ udp: 57_961, ws: 57_962 }, async (server) => {
            process.chdir(here);
            await SoundFile.write("take.wav", new Float32Array(480).fill(0.25), 1, 48_000);
            const take = await Buffer.read("take.wav", { server });
            assert.deepEqual([take.path, take.frames], [join(here, "take.wav"), 480]);
            assert.equal((await Buffer.readChannels("take.wav", [0], { server })).frames, 480);
            await take.readInto("take.wav");
            const written = await take.write("copy.wav");
            assert.equal(written?.path, join(here, "copy.wav"));
            await access(join(here, "copy.wav"));
        });
    } finally {
        process.chdir(away);
        await rm(here, { recursive: true, force: true });
    }
});
