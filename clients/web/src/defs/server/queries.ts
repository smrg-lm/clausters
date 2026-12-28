// What a running server holds (mirrors `clausters/defs/server/queries.py`).
//
// The introspection round trips: the def table, the allocated buffers, the
// UGen catalogue, the server's own configuration and the node tree. Each one
// asks and awaits -- they report the state of the server that is actually
// running, which is not necessarily the one this client set up (the def store
// persists across restarts, and other clients share the tree).
//
// A mixin, composed into `Server` beside `ServerStreams`, so no attribute path
// moves: `server.queryTree(...)` is the same call it was. Its methods are
// typed on `this: Server`, which is how they reach the request machinery that
// stays on the handle itself.

import { CommandError } from "../../errors.ts";
import type { MsgArg, OscMessage } from "../../base/osc.ts";
import {
    Tree,
    parseBufferList,
    parseDefInfo,
    parseQueryTree,
    parseUgenInfo,
} from "../info.ts";
import type { BufferInfo, DefInfo, UgenInfo } from "../info.ts";
import { Group, ROOT_NODE_ID, nodeId } from "../node.ts";
import type { NodeLike } from "../node.ts";
import {
    DEFAULT_EVENT_BUSES,
    DEFAULT_MAX_BUFFERS,
    DEFAULT_MAX_GRAPH_CHILDREN,
    DEFAULT_MAX_NODES,
    DEFAULT_MAX_UGEN_INPUTS,
} from "./options.ts";
import type { ServerInfo } from "./options.ts";
import type { Server } from "./index.ts";
import { PluginCatalog } from "../plugindef.ts";

/** The introspection queries. Composed into `Server`; never used alone. */
export class ServerQueries {
    /**
     * **The native plugins installed on the server's machine**, as a
     * {@link PluginCatalog} to search (`find`, `filter`) and build defs from
     * (`new PluginDef(name, catalog.find("..."))`). With no directories, the
     * server's CLAP and VST3 search roots; else the directories and binaries
     * given, on the server's filesystem. The server keeps what it found: a
     * binary unchanged since it was last inspected (same path, modification
     * time and size) is not inspected again, so asking again is cheap;
     * `rescan` inspects every one. See {@link scanPlugins} for the rows
     * underneath.
     */
    async plugins(this: Server, dirs: string[] = [],
        { rescan = false, timeout }: { rescan?: boolean; timeout?: number } = {}): Promise<PluginCatalog> {
        return PluginCatalog.fromRows(await this.scanPlugins(dirs, { rescan, timeout }));
    }
    /**
     * Scan CLAP and VST3 plugins on a native server, returning JSON
     * metadata/error rows. With no directories, the server's CLAP and VST3
     * search roots. Every binary is inspected in a disposable helper with a
     * bounded timeout; metadata identifies the binary, native plugin id,
     * ports and plain-value parameters, and error rows keep per-binary
     * diagnostics. Persistence caches it in the server data directory, and a
     * binary unchanged since it was cached is reported from there without
     * inspecting it; `rescan` inspects every binary. {@link plugins} reads
     * these rows as a catalog. Choose a timeout for the whole catalogue and
     * TCP for large replies. An in-page engine or a server without native
     * plugin support replies with a capability error.
     */
    async scanPlugins(this: Server, dirs: string[] = [],
        { rescan = false, timeout }: { rescan?: boolean; timeout?: number } = {}): Promise<Record<string, unknown>[]> {
        const messages = await this.requestBatch("/plugin_scan", rescan ? [1, ...dirs] : dirs, {
            reply: "/plugin_scan.reply", timeout,
        });
        try {
            const rows = messages.map((message) => message.args);
            const manifest = rows.filter((row) => row.length === 5 && row[0] === -1);
            if (manifest.length !== 1 || manifest[0][2] !== 0 || manifest[0][3] !== 0
                || !(manifest[0][4] instanceof Uint8Array) || manifest[0][4].length !== 0) {
                throw new Error("missing or invalid manifest");
            }
            const count = manifest[0][1];
            if (typeof count !== "number" || !Number.isInteger(count) || count < 0 || count > 16512) throw new Error("invalid entry count");
            const pieces = new Map<number, Map<number, Uint8Array>>();
            const totals = new Map<number, number>();
            for (const row of rows) {
                if (row.length !== 5) throw new Error("invalid fragment");
                const [index, entries, chunk, chunks, payload] = row;
                if (index === -1) continue;
                if (typeof index !== "number" || typeof entries !== "number"
                    || typeof chunk !== "number" || typeof chunks !== "number"
                    || ![index, entries, chunk, chunks].every(Number.isInteger)) throw new Error("invalid fragment indices");
                if (index < 0 || index >= count || entries !== count || chunk < 0 || chunk >= chunks || chunks > 4096) {
                    throw new Error("invalid fragment bounds");
                }
                if (totals.has(index) && totals.get(index) !== chunks) throw new Error("inconsistent fragment count");
                totals.set(index, chunks);
                const fragments = pieces.get(index) ?? new Map<number, Uint8Array>();
                if (fragments.has(chunk) || !(payload instanceof Uint8Array)) throw new Error("duplicate or invalid fragment");
                fragments.set(chunk, payload); pieces.set(index, fragments);
            }
            if (pieces.size !== count || [...pieces].some(([index, fragments]) => fragments.size !== totals.get(index))) {
                throw new Error("incomplete catalogue");
            }
            const output: Record<string, unknown>[] = [];
            for (let index = 0; index < count; ++index) {
                const fragments = pieces.get(index)!;
                const bytes = new Uint8Array([...fragments.values()].reduce((n, value) => n + value.length, 0));
                let offset = 0;
                for (let chunk = 0; chunk < totals.get(index)!; ++chunk) {
                    const value = fragments.get(chunk)!; bytes.set(value, offset); offset += value.length;
                }
                const row = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
                if (!row || typeof row !== "object" || Array.isArray(row) || !["plugin", "error"].includes(row.kind)) {
                    throw new Error("invalid catalogue row");
                }
                output.push(row);
            }
            return output;
        } catch (error) {
            throw new CommandError(`invalid /plugin_scan.reply: ${error}`);
        }
    }
    /**
     * The defs the server holds, each with its control surface (`/def_query`,
     * answered by one `/def_query.reply` per def). With `names`, details exactly
     * those -- an unknown one comes back with an empty `family` rather than
     * failing; with none, every loaded def of every family.
     *
     * The def store persists across restarts, so a server may well hold defs
     * this client never sent: this is how you find out.
     */
    async queryDefs(this: Server, names: string[] = [], timeout?: number): Promise<DefInfo[]> {
        const replies = await this.requestBatch("/def_query", names, {
            reply: "/def_query.reply",
            timeout,
        });
        return replies.map((msg) => parseDefInfo(msg.args));
    }

    /**
     * Every **allocated** buffer with its shape (an argument-less
     * `/buffer_query`). Like `queryDefs`, this reports what the server holds
     * rather than what this client allocated.
     */
    async queryBuffers(this: Server, timeout?: number): Promise<BufferInfo[]> {
        const msg = await this.request("/buffer_query", [], {
            expect: ["/buffer_query.reply"],
            timeout,
        });
        return parseBufferList(msg.args);
    }

    /**
     * The server's UGen catalog (`/ugen_query`, answered by one `/ugen_query.reply` per
     * kind): every kind with its named inputs, defaults and rate rules, or
     * just `kinds` if given.
     *
     * This is the catalog **this** server was built with, which is why it is
     * worth asking instead of assuming: a build without the `synth` feature
     * has no UGens at all and returns an empty list (its defs would all be
     * FaustDefs, whose box vocabulary is Faust's own and lives client-side).
     */
    async queryUgens(this: Server, kinds: string[] = [], timeout?: number): Promise<UgenInfo[]> {
        const replies = await this.requestBatch("/ugen_query", kinds, {
            reply: "/ugen_query.reply",
            timeout,
        });
        return replies.map((msg) => parseUgenInfo(msg.args));
    }

    /**
     * The server's static configuration: bus counts, output/input channels,
     * block size, sample rate and the boot-time pool sizes. The appended
     * capacity fields degrade to the compiled defaults against a server too
     * old to report them.
     */
    async queryInfo(this: Server, timeout?: number): Promise<ServerInfo> {
        const msg = await this.request("/server_query", [], {
            expect: ["/server_query.reply"],
            timeout,
        });
        return serverInfoOf(msg.args);
    }

    /**
     * The node tree from `group` down (`/group_queryTree`) as a `Tree`: every
     * entry is the same `NodeInfo` that `Node.info` returns, so reading a
     * subtree needs no follow-up query. `String(tree)` draws it indented.
     */
    async queryTree(this: Server, group: NodeLike = ROOT_NODE_ID, timeout?: number): Promise<Tree> {
        const msg = await this.request(
            "/group_queryTree",
            [["i", nodeId(group)], ["i", 2]] as MsgArg[],
            { expect: ["/group_queryTree.reply"], timeout },
        );
        return parseQueryTree(msg.args);
    }

    /**
     * The group a path names (`/group_query`), or `undefined` when nothing
     * answers to it.
     *
     * A path is the group names from the root down, `/mixer/drums`; a group
     * with no name contributes its id instead (`/1000/drums`), so every group
     * is reachable whether it was labelled or not. Resolve once and keep the
     * handle: the id is the identity, the path is how you found it, and a group
     * that is renamed or freed leaves the handle pointing at the id it resolved
     * to.
     */
    async groupAt(this: Server, path: string, timeout?: number): Promise<Group | undefined> {
        const msg = await this.request("/group_query", [path], {
            expect: ["/group_query.reply", "/fail"],
            timeout,
        });
        if (msg.addr === "/fail") {
            throw new CommandError(`/group_query failed: ${msg.args.join(" ")}`);
        }
        const id = Number(msg.args[1]);
        return id >= 0 ? Group.fromId(id, this) : undefined;
    }

    /**
     * The server's rendered node graph as text (`/group_dumpGraph`) -- a
     * debugging aid; for machine use prefer `queryTree`.
     */
    async dumpGraph(this: Server, group: NodeLike = ROOT_NODE_ID, timeout?: number): Promise<string> {
        const msg = await this.request(
            "/group_dumpGraph",
            [["i", nodeId(group)]] as MsgArg[],
            { expect: ["/group_dumpGraph.reply", "/fail"], timeout },
        );
        if (msg.addr === "/fail") {
            throw new CommandError(`/group_dumpGraph failed: ${msg.args.join(" ")}`);
        }
        return String(msg.args[1]);
    }
}

/**
 * What a `/server_query.reply` says, asked for or pushed.
 *
 * @internal
 */
export function serverInfoOf(a: OscMessage["args"]): ServerInfo {
    const at = (i: number, fallback: number) => (i < a.length ? Number(a[i]) : fallback);
    return {
        audioBuses: Number(a[0]),
        controlBuses: Number(a[1]),
        channels: Number(a[2]),
        blockSize: Number(a[3]),
        nominalSampleRate: Number(a[4]),
        actualSampleRate: Number(a[5]),
        inputChannels: at(6, 0),
        maxNodes: at(7, DEFAULT_MAX_NODES),
        maxBuffers: at(8, DEFAULT_MAX_BUFFERS),
        maxGraphChildren: at(9, DEFAULT_MAX_GRAPH_CHILDREN),
        maxUgenInputs: at(10, DEFAULT_MAX_UGEN_INPUTS),
        taps: at(11, 0),
        tapFrames: at(12, 0),
        maxFrame: at(13, 65536),
        maxStreamBuses: at(14, 128),
        transports: at(15, 1),
        eventBuses: at(16, DEFAULT_EVENT_BUSES),
    };
}
