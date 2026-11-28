// A server booted for a WebSocket suite: the workspace's debug binary, one
// process per test on the suite's own ports, a `Server` attached over its
// WebSocket front, and both taken down however the test ends.
//
// One process per test also satisfies the sandbox's per-invocation network
// isolation. The ports are the suite's (`--port` for UDP and TCP alike,
// `--ws`), distinct per suite so the servers are independent processes
// rather than one machine-wide singleton.
//
// Not a `.test.ts`, so `node --test 'tests/*.test.ts'` does not try to run it
// as a suite.

import assert from "node:assert/strict";
import { access } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";
import { spawnChild } from "./child.ts";

import { OscWsInterface } from "../src/base/connection.ts";
import { Server } from "../src/defs/server/index.ts";

/** The workspace's debug server, which `cargo build` leaves behind. */
export const serverBin = new URL("../../../target/debug/clausters", import.meta.url).pathname;

/** Whether that server is built; a suite skips its tests when it is not. */
export const hasServer = await access(serverBin).then(() => true, () => false);

/** The ports a suite's servers bind: its UDP/TCP base port and its WebSocket one. */
export interface Ports {
    readonly udp: number;
    readonly ws: number;
}

/**
 * Boots a server on `ports`, runs `body` against a `Server` over its
 * WebSocket front, and tears both down.
 */
export async function withServer(
    ports: Ports,
    body: (server: Server) => Promise<void>,
): Promise<void> {
    const child = spawnChild(serverBin, ["--port", String(ports.udp), "--ws", String(ports.ws),
        "--no-tcp", "--no-persist"]);
    let connection: OscWsInterface | null = null;
    let server: Server | null = null;
    try {
        // The server binds the WS listener during boot; retry until it is up.
        for (let i = 0; i < 50 && !connection; i++) {
            connection = await OscWsInterface.open(`ws://127.0.0.1:${ports.ws}`)
                .catch(() => null);
            if (!connection) await sleep(100);
        }
        assert.ok(connection, "the server's WebSocket front never came up");
        server = await new Server({ connection }).attach();
        await body(server);
    } finally {
        server?.close();
        connection?.close();
        child.stop();
        // The port is reused by the next test; give the OS its release.
        await sleep(50);
    }
}
