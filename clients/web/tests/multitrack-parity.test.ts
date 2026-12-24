// The multitrack model against the Python client's, on the shared vector.
//
// `gen-multitrack-vectors.py` writes out the multitrack the Rust suite already
// parses -- one definition, three readers: the Python client that wrote it, the
// crate that defines the format, and this client. Here it is read, asked the
// same questions the Rust test asks, and written back; what comes out must be
// what went in.
//
// Nothing else would notice a divergence. No build reaches either client's call
// sites, so a field spelled `fadeIn` on the way out, a default written when it
// should have been left out, or an unknown field dropped would ship green.
//
// Run with `npm test`. A multitrack is a handle over the shared crate's, so
// the core is loaded first.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { loadCore } from "../src/base/core.ts";
import { DOCUMENT_FORMAT } from "../src/document.ts";
import { Project } from "../src/project.ts";
import { Event } from "../src/seq/event.ts";
import { EventSequence } from "../src/seq/sequence.ts";

import { Area, Automation, Multitrack, Content, Effect, Fade, Send, FrozenSource, Source, Span, Tempo,
         Track, stripPorts } from "../src/document.ts";
import { MultitrackFile, MultitrackView, TakeLaneView,
         TrackView } from "../src/gui/editing/index.ts";
import type { TakeLane } from "../src/document.ts";

await loadCore();

const VECTOR = new URL("./multitrack-vectors.json", import.meta.url);

async function vector(): Promise<Record<string, unknown>> {
    return JSON.parse(await readFile(VECTOR, "utf8"));
}

/** The track the vector names `id` -- the file's ids, which both suites read by. */
function track(multitrack: Multitrack, id: number): Track {
    return [...multitrack.tracks].find((t) => t.ident === id)!;
}

test("the client's arrangement parses and survives a round trip", async () => {
    const written = await vector();
    // Lossless rather than byte-identical: key order in JSON carries no
    // information, and each client writes what it holds in its own order.
    assert.deepEqual(Multitrack.read(written).write(), written);
});

test("the two sides agree about what the multitrack is", async () => {
    const multitrack = Multitrack.read(await vector());
    assert.equal(multitrack.tracks.length, 5, "three, a return and a VCA's");
    assert.equal(multitrack.end, 48);
    assert.equal(multitrack.tempoAt(40)?.tempo, 2);
    assert.equal(multitrack.tempoAt(40)?.ramp, true);
    assert.equal(multitrack.meterAt(40)?.beats, 7);
    assert.equal(multitrack.markers.length, 2);
    assert.equal(multitrack.loopSpan?.length, 32);
    assert.equal(multitrack.punch?.start, 8);
});

test("a comped track keeps every take and plays the one it names", async () => {
    const multitrack = Multitrack.read(await vector());
    const vocals = track(multitrack, 10);
    assert.equal(vocals.takeLanes.length, 3, "the takes nobody chose are kept");
    assert.equal(vocals.active, 1);
    assert.equal(vocals.activeTakeLane?.name, "take 2");
    const sources = [...vocals.takeLanes].flatMap((lane) => [...lane.regions]).map(
        (r) => (r.content.window!.source as Record<string, unknown>).source);
    assert.deepEqual(sources, [100, 101, 102]);
});

test("an overlap keeps its crossfade, its layer and its playrate", async () => {
    const multitrack = Multitrack.read(await vector());
    const lane = track(multitrack, 30).takeLanes.item(0);
    assert.ok(lane.regions.item(0).overlaps(lane.regions.item(1)));
    assert.equal(lane.regions.item(0).fadeOut?.length, 4);
    const second = lane.regions.item(1);
    assert.equal(second.layer, 1, "which one is on top");
    assert.equal(second.muted, true);
    assert.equal(second.fadeIn?.shape, "exp");
    assert.equal(second.content.playrate, 1.5);
    assert.deepEqual(second.content.args, { seed: 7 });
});

test("a region keeps a field a newer writer added", async () => {
    const written = await vector();
    const multitrack = Multitrack.read(written);
    const region = track(multitrack, 40).takeLanes.item(0).regions.item(0);
    assert.equal(region.content.fill, "window");
    assert.deepEqual(multitrack.write(), written);
});

test("a composite is a fill this build does not know", () => {
    // A window is the one fill a region has. What the multitrack once held
    // and does not -- a composite, the general tree placed as a region -- is
    // among the fills this build does not know: read, kept, written back as it
    // came, and no window.
    const written = {
        fill: "composite",
        node: { id: 50, kind: "aggregate", grouping: "concrete" },
    };
    const content = Content.read(written);
    assert.equal(content.fill, "composite");
    assert.equal(content.window, undefined);
    assert.deepEqual(content.write(), written);
    assert.equal("composite" in Content, false);
});

test("an automation curve keeps the shapes neither side reads", async () => {
    const multitrack = Multitrack.read(await vector());
    const curve = track(multitrack, 30).automation.item(0);
    assert.ok(curve.visible && curve.enabled);
    assert.deepEqual(curve.target, { ctl: "level" });
    assert.deepEqual(curve.points[1]!.data, { shape: "exp" });
});

test("a region carries curves of its own and they are not its track's", async () => {
    // The two places a curve belongs: a track's runs the length of the track and
    // is drawn in a row beside it, a region's runs the length of the region and
    // is drawn inside it. One type, so one reader.
    const multitrack = Multitrack.read(await vector());
    const guitars = track(multitrack, 30);
    const region = guitars.takeLanes.item(0).regions.item(0);
    assert.deepEqual(region.automation.item(0).target, { ctl: "gain" });
    assert.equal(region.automation.item(0).points.length, 2);
    assert.notEqual(guitars.automation.item(0), region.automation.item(0));
});

test("a field the other client added and this build has no name for survives",
     async () => {
    const multitrack = Multitrack.read(await vector());
    assert.deepEqual(multitrack.extra.groove, { name: "mpc60" });
    const region = track(multitrack, 40).takeLanes.item(0).regions.item(0);
    assert.deepEqual(region.extra.warp, { mode: "beats" });
});

// ---- the rules this client keeps on its own ----

const window = (source = 1) => Content.onto({
    source: { source, lifetime: "session", generation: 0 }, start: 0, duration: 4,
});

/** A multitrack with one track, and the take lane it starts with. */
function oneLane(name?: string): [Multitrack, Track, TakeLane] {
    const multitrack = new Multitrack();
    const t = multitrack.tracks.add(name);
    return [multitrack, t, t.activeTakeLane!];
}

test("regions that touch do not overlap and regions that share time do", () => {
    const [, , lane] = oneLane();
    const a = lane.regions.add(0, 4, window());
    const b = lane.regions.add(4, 4, window());
    const c = lane.regions.add(3, 4, window());
    assert.equal(a.overlaps(b), false);
    assert.equal(a.overlaps(c), true);
});

test("a lane keeps its regions in position order", () => {
    const [, , lane] = oneLane();
    for (const position of [8, 0, 4]) lane.regions.add(position, 2, window());
    assert.deepEqual([...lane.regions].map((r) => r.position), [0, 4, 8]);
    assert.equal(lane.end, 10);
});

test("a track spans every lane and plays one", () => {
    const [, t, first] = oneLane();
    const second = t.takeLanes.add("take 2");
    first.regions.add(0, 4, window());
    second.regions.add(0, 16, window());
    assert.equal(t.activeTakeLane, first);
    // An alternate take is still part of the multitrack.
    assert.equal(t.end, 16);
    t.activeTakeLane = second;
    assert.equal(t.active, 1);
    assert.equal(t.activeTakeLane, second);
});

test("one structure is one object", () => {
    // What a page reads is the structure, not a copy of it: the same region
    // read twice is the same object, and it reads what the multitrack holds now.
    const [multitrack, t, lane] = oneLane("drums");
    const r = lane.regions.add(1, 2, window());
    assert.equal(multitrack.tracks.item(0), t);
    assert.equal(lane.regions.item(0), r);
    assert.equal(r.takeLane, lane);
    assert.equal(r.track, t);
    assert.equal(multitrack.regions().next().value, r);
    r.position = 3;
    assert.equal(lane.regions.item(0).position, 3);
});

test("no call takes or answers an id", () => {
    // The ids are the crate's: nothing a page builds is given one, and nothing a
    // page asks for is answered with one.
    const [multitrack, t, lane] = oneLane();
    const r = lane.regions.add(0, 2, window());
    for (const held of [t, lane, r]) assert.equal("id" in held, false);
    assert.equal("track" in multitrack, false);
    assert.equal("region" in lane, false);
});

test("each field is written through the multitrack's own verb", () => {
    const [multitrack, t, lane] = oneLane();
    const other = multitrack.tracks.add("other").activeTakeLane!;
    const r = lane.regions.add(0, 4, window(), { name: "take" });
    r.length = 2;
    r.fadeIn = new Fade(0.5);
    r.fadeOut = new Fade(0.25, "curve", -4.0);
    r.muted = true;
    r.name = "kept";
    r.place(other, { position: 6 });
    assert.deepEqual([r.position, r.length, r.muted, r.name], [6, 2, true, "kept"]);
    assert.equal(r.takeLane, other);
    assert.equal(r.track, other.track);
    assert.equal(r.fadeIn?.length, 0.5);
    assert.equal(r.fadeIn?.shape, "wel");
    assert.deepEqual([r.fadeOut?.shape, r.fadeOut?.curve], ["curve", -4.0]);
    assert.deepEqual([r.level, r.pan, r.color], [1, 0, null], "unity, centred, the track's");
    r.level = 0.5;
    r.pan = -0.25;
    r.color = "#336699";
    assert.deepEqual([r.level, r.pan, r.color], [0.5, -0.25, "#336699"]);
    assert.ok(!("level" in r.extra) && !("color" in r.extra));
    t.name = "drums";
    t.level = 0.7;
    t.soloed = true;
    assert.deepEqual([t.name, t.level, t.soloed], ["drums", 0.7, true]);
    assert.equal(t.comment, null);
    t.comment = "mic 2\nlate";
    assert.equal(t.comment, "mic 2\nlate");
    assert.ok(!("comment" in t.extra));
    t.comment = "";
    assert.equal(t.comment, null);
    assert.ok(multitrack.crossfade, "on unless turned off");
    multitrack.crossfade = false;
    assert.equal(multitrack.crossfade, false);
    assert.equal((multitrack.write().defaults as { crossfade?: boolean }).crossfade, false);
    assert.deepEqual(multitrack.defaultFade, new Fade(0.015), "15 ms unless set");
    multitrack.defaultFade = new Fade(0.05, "lin");
    assert.deepEqual(multitrack.defaultFade, new Fade(0.05, "lin"));
    multitrack.defaultFade = undefined;
    assert.equal(multitrack.defaultFade, undefined);
    assert.equal((multitrack.write().defaults as { fade?: unknown }).fade, null);
    assert.equal(multitrack.crossfade, false, "one default set leaves the other");
    assert.equal(multitrack.realTimeStretch, "vocoder", "the vocoder unless set");
    multitrack.realTimeStretch = "wsola";
    assert.equal(multitrack.realTimeStretch, "wsola");
    assert.equal(
        (multitrack.write().defaults as { real_time_stretch?: string }).real_time_stretch,
        "wsola",
    );
    assert.throws(() => {
        multitrack.realTimeStretch = "grains" as "wsola";
    }, /no real-time stretch/);
    assert.equal(multitrack.channels, 2, "stereo unless set");
    multitrack.channels = 6;
    assert.equal(multitrack.channels, 6);
    assert.equal(multitrack.write().channels, 6);
    assert.throws(() => {
        multitrack.channels = 9;
    }, /channels wide/);
    assert.ok(multitrack.version > 1, "every edit moves the multitrack's version");
});

test("a removed structure leaves its object detached", () => {
    const [multitrack, t, lane] = oneLane();
    const r = lane.regions.add(0, 4, window());
    r.remove();
    assert.equal(r.held, false);
    assert.equal(lane.regions.length, 0);
    assert.throws(() => r.position, /no longer holds/);
    t.remove();
    assert.equal(lane.held, false);
    assert.equal(multitrack.tracks.length, 0);
});

test("a track and a region carry curves of their own", () => {
    const [, t, lane] = oneLane();
    const r = lane.regions.add(0, 20, window());
    const level = t.automation.add({ ctl: "level" }, { points: [[0, 0], [4, 1]], visible: true });
    const gain = r.automation.add({ ctl: "gain" }, { points: [[0, 1]], name: "gain" });
    assert.equal(t.automation.item(0), level);
    assert.equal(r.automation.item(0), gain);
    assert.ok(level.visible);
    assert.equal(gain.name, "gain");
    level.points = [[0, 0.5]];
    assert.deepEqual(level.points, [{ at: 0, value: 0.5 }]);
    const free = new Automation({ target: { ctl: "pan" }, points: [[0, 0]] });
    assert.equal(r.automation.add(free), free);
    assert.ok(free.held);
    gain.remove();
    assert.equal(gain.held, false);
    assert.deepEqual([...r.automation], [free]);
});

/** Two tracks, each with a region over `[0, 4)`, a gain ramp from 0 to 1 over eight seconds on the first and flat on the second, and a marker at 6. */
function twoTracks(): [Multitrack, Track, Track] {
    const multitrack = new Multitrack();
    const a = multitrack.tracks.add("a");
    const b = multitrack.tracks.add("b");
    a.activeTakeLane!.regions.add(0, 4, window());
    b.activeTakeLane!.regions.add(0, 4, window());
    a.automation.add("gain", { points: [[0, 0], [8, 1]] });
    b.automation.add("gain", { points: [[0, 1], [8, 1]] });
    multitrack.markers.add(6);
    return [multitrack, a, b];
}

const spans = (t: Track) => [...t.activeTakeLane!.regions].map((r) => [r.position, r.length]);

test("the area's verbs take their policies as arguments", () => {
    // Delete, insert and crop over an area, each one entry: a delete without
    // ripple leaves its gap, one over all tracks closes it on every lane and
    // moves the markers, an insert opens time, a crop keeps what is inside.
    const [multitrack, a, b] = twoTracks();
    const history = multitrack.history as { undo(): boolean };
    multitrack.delete(new Area(1, 2, { tracks: [a] }));
    assert.deepEqual(spans(a), [[0, 1], [2, 2]]);
    assert.deepEqual(spans(b), [[0, 4]]);
    history.undo();
    assert.deepEqual(spans(a), [[0, 4]], "one entry");
    multitrack.delete(new Area(1, 2), { ripple: "all" });
    assert.deepEqual(spans(a), [[0, 1], [1, 2]]);
    assert.deepEqual(spans(b), spans(a));
    assert.equal([...multitrack.markers][0].at, 5);
    history.undo();
    multitrack.insert(new Area(1, 2, { tracks: [b] }));
    assert.deepEqual(spans(b), [[0, 1], [2, 3]]);
    assert.deepEqual(spans(a), [[0, 4]]);
    history.undo();
    multitrack.crop(Area.of([[...a.activeTakeLane!.regions][0]]));
    assert.throws(() => multitrack.delete(new Area(2, 2)));
    assert.throws(() => multitrack.delete(new Area(1, 2), { ripple: "sideways" as "off" }));
});

test("a region's facets and relations are its own", () => {
    // A snap point, a lock, a timebase, a group and a link, each written and
    // read back; a locked position refuses a move; a group and a link are
    // one entry each; a tempo change moves a region fixed on its beat in the
    // same entry.
    const [multitrack, a, b] = twoTracks();
    const history = multitrack.history as { undo(): boolean };
    const first = [...a.activeTakeLane!.regions][0]!;
    const second = [...b.activeTakeLane!.regions][0]!;
    first.snap = 0.5;
    assert.equal(first.snap, 0.5);
    first.lock = { position: true };
    assert.deepEqual(first.lock, { position: true, length: false, everything: false });
    assert.throws(() => { first.position = 2; });
    first.lock = {};
    assert.ok(!Object.values(first.lock).some(Boolean));
    multitrack.group([first, second]);
    assert.ok(first.group !== null && first.group === second.group);
    history.undo();
    assert.equal(first.group, null, "one entry");
    multitrack.link([first, second]);
    assert.ok(first.link !== null && first.link === second.link);
    multitrack.unique([second]);
    assert.equal(second.link, null);
    assert.equal(first.reverse, false);
    assert.equal(first.matrix, null);
    const later = b.activeTakeLane!.regions.add(4, 1, window());
    later.timebase = "beats";
    multitrack.setTempo(new Tempo({ at: 0, tempo: 1 }));
    multitrack.setTempo(new Tempo({ at: 0, tempo: 2 }));
    assert.equal(later.position, 2, "beat 4 is at 2 s now");
    assert.equal(first.position, 0);
    history.undo();
    assert.equal(later.position, 4, "the tempo and the move are one entry");
});

test("an area over two tracks pastes by port and says what it dropped", () => {
    // A copy of an area takes its regions cut at its edges and its curves'
    // spans; a paste writes each curve row onto the curve of its port where it
    // lands, and names the rows that found none.
    const [multitrack, a, b] = twoTracks();
    const c = multitrack.tracks.add("c");
    const lanes = [a, a.automation.find("gain")!, b, b.automation.find("gain")!];
    const copied = multitrack.copy(Area.lanes(1, 3, lanes));
    assert.equal(copied.kind, "regions");
    assert.equal(copied.span, 2);
    const dropped = multitrack.paste(copied, 5, { track: b });
    assert.equal(dropped.length, 1, "b's gain lands on c, which has none");
    assert.ok(dropped[0].includes("gain"));
    assert.ok(spans(b).some(([at, length]) => at === 5 && length === 2));
    assert.deepEqual(spans(c), [[5, 2]]);
    const values = new Set(b.automation.find("gain")!.points.map((p) => Math.round((p as { value: number }).value * 1e6) / 1e6));
    assert.ok(values.has(0.125) && values.has(0.375));
    const inserted = multitrack.copy([[...a.activeTakeLane!.regions][0]], { follows: true });
    assert.equal((inserted.curves as unknown[]).length, 1);
    multitrack.paste(inserted, 0, { track: c, mode: "insert" });
    assert.deepEqual(spans(c)[0], [0, 4]);
    assert.deepEqual(spans(c)[1], [9, 2]);
});

test("a curve is named by its owner and port", () => {
    // Every port of a track's or a region's strip is a curve target: a port's
    // name alone asks for the curve a hand's menu makes, and a curve is found
    // by its holder and its port. A toggle's curve only steps.
    const [, t, lane] = oneLane();
    const r = lane.regions.add(0, 4, window());
    t.pan = -0.5;
    t.width = 0.5;
    t.color = "#cc3300";
    assert.deepEqual([t.pan, t.width, t.color], [-0.5, 0.5, "#cc3300"]);
    assert.ok(!("pan" in t.extra) && !("color" in t.extra));
    const pan = t.automation.add("pan");
    assert.equal(pan.port, "pan");
    assert.ok(pan.visible);
    assert.deepEqual(pan.points, [], "no points yet: it drives nothing until one is put");
    assert.equal(t.automation.find("pan"), pan);
    assert.equal(t.automation.add("pan"), pan, "one curve per port");
    assert.equal(t.automation.find("width"), null);
    const drawn = r.automation.add("pan", { points: [[0, -1], [4, 1]] });
    assert.equal(r.automation.find("pan"), drawn);
    assert.deepEqual(drawn.target, { port: "pan" });
    assert.throws(() => t.automation.add("mute", { points: [[0, 0], [1, 1]] }));
    const mute = t.automation.add("mute");
    assert.equal(mute.port, "mute");
    assert.deepEqual(mute.points, []);
    assert.throws(() => t.automation.add("volume"), /no port/);
});

test("the strip's ports are one table", () => {
    const ports = new Map(stripPorts().map((p) => [p.name as string, p]));
    assert.deepEqual([...ports.keys()], ["gain", "pan", "width", "mute"]);
    assert.deepEqual([ports.get("pan")!.min, ports.get("pan")!.max], [-1, 1]);
    assert.equal(ports.get("mute")!.domain, "toggle");
    assert.equal(ports.get("gain")!.initial, 1);
});

test("the tempo map is where the beats fall over the seconds", () => {
    // The multitrack is in seconds; the map it holds says where its beats and
    // bars fall, so a script can put a region on a bar -- and it moves nothing.
    const multitrack = new Multitrack();
    assert.ok(Math.abs(multitrack.tempoMap().secsAt(3) - 3) < 1e-9, "one beat a second where it states no tempo");
    multitrack.setTempo(new Tempo({ at: 0, tempo: 2 }));
    multitrack.setTempo(new Tempo({ at: 4, tempo: 1 }));
    assert.ok(Math.abs(multitrack.tempoMap().secsAt(6) - 4) < 1e-9);
});

test("two tempos at one beat is a state the map cannot hold", () => {
    const multitrack = new Multitrack();
    multitrack.setTempo(new Tempo({ at: 4, tempo: 2 }));
    multitrack.setTempo(new Tempo({ at: 4, tempo: 1.5 }));
    assert.equal(multitrack.tempo.length, 1);
    assert.equal(multitrack.tempoAt(4)?.tempo, 1.5);
    // ...and a multitrack that never said a tempo says nothing: no 120 invented.
    assert.equal(new Multitrack().tempoAt(0), undefined);
});

test("two markers may share an instant because people do that", () => {
    const multitrack = new Multitrack();
    multitrack.markers.add(16, "B");
    multitrack.markers.add(16, "chorus");
    const a = multitrack.markers.add(0, "A", "#ff0000");
    assert.deepEqual([...multitrack.markers].map((m) => m.name), ["A", "B", "chorus"]);
    a.at = 20;
    assert.equal([...multitrack.markers].at(-1)?.name, "A");
    assert.equal(a.color, "#ff0000", "a move keeps its colour");
    a.color = undefined;
    assert.equal(a.color, undefined);
    assert.equal(a.name, "A");
    a.remove();
    assert.equal(multitrack.markers.length, 2);
    assert.equal(a.held, false);
});

test("nothing said is nothing written", () => {
    assert.deepEqual(new Multitrack().write(), {});
    const [, , lane] = oneLane();
    const written = lane.regions.add(0, 4, window()).write();
    assert.deepEqual(Object.keys(written).sort(), ["content", "id", "length", "position"]);
    assert.equal((written.content as Record<string, unknown>).playrate, undefined);
});

test("the multitrack carries its own version and keeps it out of an empty file", () => {
    // The counter a stale edit is stale against, and it is the multitrack's rather
    // than the document's: an editor of one is not editing the other. It stays
    // out of the file while it is the first version, so an unedited multitrack still
    // writes an empty object and a file that never named one reads back at it.
    assert.equal(new Multitrack().version, 1);
    assert.equal(new Multitrack().write().version, undefined);
    assert.equal(Multitrack.read({}).version, 1);
    assert.equal(Multitrack.read({ version: 4 }).write().version, 4);
});

test("a fill this build does not know is carried whole", () => {
    const written = { fill: "video", clip: "take1.mov", offset: 0 };
    assert.deepEqual(Content.read(written).write(), written);
});

test("a half-open span meets the next one without covering an instant twice", () => {
    const first = new Span(0, 8);
    assert.equal(first.length, 8);
    assert.equal(first.end, new Span(8, 16).start);
    assert.equal(new Fade(4).write().length, 4);
});

// ---- the history: a page's changes, recorded and walked ----

test("a multitrack with a history records each change and walks it", () => {
    const [multitrack, , lane] = oneLane();
    const history = multitrack.history;
    const r = lane.regions.add(0, 2, window());
    r.position = 3;
    assert.equal(history.undoLabel, "move a region");
    assert.ok(history.undo());
    assert.equal(r.position, 0);
    assert.ok(history.undo());
    assert.equal(r.held, false, "the add, taken back");
    assert.ok(history.redo());
    assert.ok(r.held);
    assert.equal(lane.regions.item(0), r, "the same object");
});

test("a block is one entry undone in one step", () => {
    const [multitrack, t, lane] = oneLane();
    const history = multitrack.history;
    const r = lane.regions.add(0, 2, window());
    history.entry("tidy", () => {
        r.position = 5;
        r.length = 1;
        t.name = "kept";
    });
    assert.equal(history.undoLabel, "tidy");
    history.undo();
    assert.deepEqual([r.position, r.length, t.name], [0, 2, undefined]);
    history.redo();
    assert.deepEqual([r.position, r.length, t.name], [5, 1, "kept"]);
});

// ---- the file: the multitrack, and where its samples are ----

const SESSION = new URL("./multitrack-file-vectors.json", import.meta.url);

async function saved(): Promise<Record<string, unknown>> {
    return JSON.parse(await readFile(SESSION, "utf8"));
}

test("the client's file parses and survives a round trip", async () => {
    const written = await saved();
    assert.deepEqual(MultitrackFile.read(written).write(), written);
});

test("a source table written there reads as sources here", async () => {
    const file = MultitrackFile.read(await saved());
    assert.equal(file.sources.size, 6);
    const take = file.source(100);
    assert.deepEqual(take?.location, { at: "file", path: "takes/100.wav" });
    assert.equal(take?.lifetime, "session");
    assert.equal(take?.channels, 2);
    assert.equal(take?.sampleRate, 48000);
    // Carried and never interpreted: what produced these samples.
    assert.deepEqual(file.source(200)?.provenance, { def: "sines" });
});

test("a sequence is saved as a file and the user's is never written", async () => {
    // A sequence of a MIDI format is a file of the file's folder once it is
    // saved; one opened from the user's file and left as it was is named
    // there; an edit of it goes into `sequences/` and the user's file stays
    // byte for byte; one of the `events` format stays inside.
    await loadCore();
    const { mkdtemp, mkdir, readFile: read, writeFile, rm } = await import("node:fs/promises");
    const { tmpdir } = await import("node:os");
    const root = await mkdtemp(`${tmpdir()}/sequence-files-`);
    try {
        const song = `${root}/mine/song.mid`;
        await mkdir(`${root}/mine`);
        const tune = new EventSequence([[0.0, new Event({ midinote: 60, sustain: 1.0 })]]);
        tune.setMidi("1.0");
        await writeFile(song, tune.toSmf());
        const original = await read(song);
        const opened = await EventSequence.open(song);
        assert.deepEqual([...opened.events].map((e) => e.get("midinote")), [60]);
        const built = new EventSequence([[0.0, new Event({ midinote: 67, sustain: 1.0 })]]);
        built.setMidi("1.0");
        const events = new EventSequence([[0.0, new Event({ freq: 440, sustain: 1.0 })]]);
        await mkdir(`${root}/file`);
        const file = new MultitrackFile();
        file.sources.set(1, Source.events(opened));
        file.sources.set(2, Source.events(built));
        file.sources.set(3, Source.events(events));
        const path = await file.save(`${root}/file/s.json`);
        const table = async () =>
            JSON.parse(await read(path, "utf8")).sources as Record<string, { location: Record<string, unknown> }>;
        let written = await table();
        assert.deepEqual(written["1"].location, { at: "file", path: song });
        assert.deepEqual(written["2"].location, { at: "file", path: "sequences/sequence-2.mid" });
        assert.equal(written["3"].location.at, "events");
        const back = await EventSequence.open(`${root}/file/sequences/sequence-2.mid`);
        assert.deepEqual([...back.events].map((e) => e.get("midinote")), [67]);
        // the user's sequence edited: written beside the file, not over it
        opened.events.add(1.0, new Event({ midinote: 64, sustain: 1.0 }));
        await file.save();
        written = await table();
        assert.deepEqual(written["1"].location, { at: "file", path: "sequences/song.mid" });
        assert.deepEqual(await read(song), original);
        assert.equal([...(await EventSequence.open(`${root}/file/sequences/song.mid`)).events].length, 2);
    } finally {
        await rm(root, { recursive: true, force: true });
    }
});

test("a multitrack in a project names and writes its files there", async () => {
    // Its sequences are the project's, the user's own in the project are never
    // written over, and one saved into another folder still names its takes.
    await loadCore();
    const { mkdtemp, mkdir, readFile: read, writeFile, rm, stat } = await import("node:fs/promises");
    const { tmpdir } = await import("node:os");
    const root = await mkdtemp(`${tmpdir()}/multitrack-project-`);
    try {
        const project = await Project.create(`${root}/song`);
        for (const name of ["multitrack", "roll"]) await mkdir(project.path(name));
        const lead = project.path("roll", "lead.mid");
        const tune = new EventSequence([[0.0, new Event({ midinote: 60, sustain: 1.0 })]]);
        tune.setMidi("1.0");
        await writeFile(lead, tune.toSmf());
        const original = await read(lead);
        const opened = await EventSequence.open(lead);
        const file = new MultitrackFile();
        file.sources.set(1, Source.events(opened));
        file.sources.set(2, Source.file("audio/take.wav"));
        const saved = async (path: string) => {
            const written = JSON.parse(await read(path, "utf8")).sources as Record<string, { location: { path: string } }>;
            return ["1", "2"].map((id) => written[id]!.location.path);
        };
        file.path = project.path("old.json");
        assert.deepEqual(await saved(await file.save(project.path("multitrack", "a.json"))),
            ["../roll/lead.mid", "../audio/take.wav"]);
        opened.events.add(1.0, new Event({ midinote: 64, sustain: 1.0 }));
        assert.deepEqual(await saved(await file.save()), ["../sequences/lead.mid", "../audio/take.wav"]);
        assert.deepEqual(await read(lead), original);
        await assert.rejects(stat(project.path("multitrack", "sequences")));
    } finally {
        await rm(root, { recursive: true, force: true });
    }
});

test("a sequence of events is a source held in the file", async () => {
    // The events are written into the file and read back as a sequence, the
    // handle itself held by the table, so a save writes what an editor did.
    await loadCore();
    const notes = new EventSequence([[1.0, new Event({ midinote: 60, sustain: 0.5 })]]);
    const file = new MultitrackFile();
    file.sources.set(900, Source.events(notes));
    notes.events.add(2.0, new Event({ midinote: 64, sustain: 0.5 }));
    const written = file.write();
    const location = ((written.sources as Record<string, Record<string, unknown>>)["900"]
        .location) as { at: string; sequence: { events: unknown[] } };
    assert.ok(location.at === "events" && location.sequence.events.length === 2);
    const back = MultitrackFile.read(written);
    assert.deepEqual(back.source(900)?.sequence?.data(), notes.data());
    assert.deepEqual(back.write(), written);
    assert.deepEqual(file.volatile(), [], "its events are in the file");
    assert.equal(file.sequences().get(900), notes, "the handle itself");
});

test("a save that cannot promise everything says which part", async () => {
    // The three states a table has to be able to hold, each read back as
    // itself: a file that is there, samples nobody wrote down, and a working
    // copy whose destructive edit is still open.
    const file = MultitrackFile.read(await saved());
    assert.deepEqual(file.volatile(), [201]);
    assert.deepEqual(file.openEdits(), [300]);
    assert.equal(file.source(300)?.lifetime, "temporary");

    // A save mid-edit promotes the copy and leaves the edit open.
    assert.ok(file.promote(300));
    assert.equal(file.source(300)?.lifetime, "session");
    assert.deepEqual(file.openEdits(), [300], "still undecided, and that is the point");
    assert.ok(file.confirm(300));
    assert.deepEqual(file.openEdits(), []);
});

test("the multitrack inside the file is the same multitrack", async () => {
    const file = MultitrackFile.read(await saved());
    assert.deepEqual(file.multitrack.write(), await vector());
    assert.deepEqual(file.dangling(), []);
});

test("an absent multitrack reads as an empty one rather than as nothing", () => {
    const file = MultitrackFile.read({ format: DOCUMENT_FORMAT, metadata: { application: "multitrack" } });
    assert.equal(file.multitrack.tracks.length, 0);
    assert.deepEqual(file.write(),
        { format: DOCUMENT_FORMAT, metadata: { application: "multitrack" } });
});

test("a frozen source keeps what the table said", () => {
    const entry = Source.file("take.wav").shaped(2, 480, 48000);
    const frozen = new FrozenSource(700, entry);
    assert.equal(frozen.bufnum, 700);
    assert.equal(frozen.path, "take.wav");
    assert.deepEqual([frozen.channels, frozen.frames, frozen.sampleRate], [2, 480, 48000]);
    assert.equal(new FrozenSource(701).path, undefined);
});

test("a file keeps where a pass ends", () => {
    // The transport's end is the file's, in the three forms a playback
    // takes it: none for a pass that rolls on -- which is not written --
    // "contents", and a number of seconds for an end marker.
    assert.ok(!("end" in new MultitrackFile().write()));
    assert.equal(MultitrackFile.read({ format: DOCUMENT_FORMAT, metadata: { application: "multitrack" } }).end, null);
    for (const end of ["contents", 12.5] as const) {
        const file = new MultitrackFile();
        file.end = end;
        const written = file.write();
        assert.equal(written.end, end);
        assert.equal(MultitrackFile.read(written).end, end);
        assert.ok(!("end" in MultitrackFile.read(written).contents));
    }
});

test("a file field a newer writer added survives", () => {
    const written = { format: DOCUMENT_FORMAT, metadata: { application: "multitrack" },
                      mixer: { buses: [{ id: 1, name: "reverb" }] } };
    assert.deepEqual(MultitrackFile.read(written).write(), written);
});

test("a file names its application and another's is refused", () => {
    // The file says whose it is: a file that names no application is no
    // application's, and one that names another is refused.
    assert.deepEqual(new MultitrackFile().write().metadata, { application: "multitrack" });
    assert.throws(() => MultitrackFile.read({ format: DOCUMENT_FORMAT }));
    assert.throws(
        () => MultitrackFile.read({ format: DOCUMENT_FORMAT, metadata: { application: "roll" } }),
        /roll/);
});

test("a format 2 file opens in seconds", async () => {
    // An older file is read through the crate's migration: its beats go to
    // seconds through the tempo map it saved, and it is written back current.
    await loadCore();
    const old = { format: 2, metadata: { application: "multitrack" }, multitrack: {
        tempo: [{ at: 0.0, bpm: 120.0 }],
        markers: [{ id: 1, at: 8.0 }],
        tracks: [{ id: 1, lanes: [{ id: 2, regions: [{
            id: 3, position: 2.0, length: 4.0,
            content: { fill: "window", window: {
                source: { source: 1, lifetime: "session" },
                start: 0.0, duration: 2.0 } } }] }] }] } };
    const file = MultitrackFile.read(old);
    assert.equal(file.format, DOCUMENT_FORMAT);
    assert.equal(file.multitrack.tempo[0]!.tempo, 2.0);
    const region = file.multitrack.tracks.item(0).takeLanes.item(0).regions.item(0);
    assert.deepEqual([region.position, region.length], [1.0, 2.0]);
    assert.equal(file.multitrack.markers.item(0).at, 4.0);
});

// ---- the presentation: what a window shows of a multitrack ----

/**
 * Vocals (10) on take lanes 11 and 12, a region (20) on the first, and a second
 * track (30) with its take lane (31) -- the ids a view is written by.
 */
function aMultitrack(): Multitrack {
    return Multitrack.read({ tracks: [
        { id: 10, take_lanes: [
            { id: 11, regions: [{ id: 20, position: 0, length: 4, content: window().write() }] },
            { id: 12 }] },
        { id: 30, take_lanes: [{ id: 31 }] }] });
}

test("the file carries two views of one multitrack and they disagree on purpose", async () => {
    // The crossing: screen state written by the Python client, parsed by the
    // crate, read back here. A reader that dropped the field would open the
    // same music and lose the window.
    const file = MultitrackFile.read(await saved());
    assert.equal(file.views.length, 2);

    const arranger = file.views[0];
    assert.equal(arranger.name, "arranger");
    assert.equal(arranger.visible?.length, 48);
    assert.equal(arranger.quant, 4);
    assert.equal(arranger.autofit, true, "the default, and left out of the file");
    assert.deepEqual(arranger.selected, [20, 32]);
    assert.equal(arranger.focused, 20);
    const vocals = track(file.multitrack, 10);
    assert.equal(arranger.track(vocals).height, 96);
    assert.equal(arranger.track(vocals).takeLanesShown, true, "comping open");
    assert.equal(arranger.track(track(file.multitrack, 30)).color, "#4488cc");
    assert.equal(arranger.takeLane(vocals.takeLanes.item(1)).height, 32);
    assert.deepEqual(arranger.extra.fold, "tracks", "a newer window's own state");

    const editor = file.views[1];
    assert.equal(editor.visible?.start, 8);
    assert.equal(editor.quant, 0.25, "the same multitrack, a finer grid");
    assert.equal(editor.autofit, false, "an editor's window is the reader's");
    assert.equal(editor.scroll, 140);
    assert.equal(editor.selection?.length, 4);
    assert.equal(editor.detail, 42);
});

test("a view that says nothing writes an empty object", () => {
    assert.deepEqual(new MultitrackView().write(), {});
});

test("a view says nothing about what plays", () => {
    // The whole argument for parallel rather than a field on the model.
    const multitrack = aMultitrack();
    const written = multitrack.write();
    const view = new MultitrackView();
    view.name = "arranger";
    view.visible = new Span(0, 32);
    view.trackView(multitrack.tracks.item(0)).height = 96;
    const file = new MultitrackFile();
    file.multitrack = multitrack;
    file.views = [view];
    const back = MultitrackFile.read(file.write());
    assert.deepEqual(back.multitrack.write(), written);
    assert.equal(back.views[0]!.track(back.multitrack.tracks.item(0)).height, 96);
});

test("a track nobody touched reads as the default and costs nothing", () => {
    const vocals = aMultitrack().tracks.item(0);
    const view = new MultitrackView();
    assert.deepEqual(view.track(vocals), new TrackView());
    assert.deepEqual(view.takeLane(vocals.takeLanes.item(0)), new TakeLaneView());
    assert.equal(view.tracks.size, 0, "asking is not touching");
    view.trackView(vocals).takeLanesShown = true;
    assert.equal(view.tracks.size, 1);
});

test("state goes when the thing goes", () => {
    const view = new MultitrackView();
    view.tracks.set(10, new TrackView());
    view.tracks.get(10)!.height = 96;
    view.tracks.set(999, new TrackView());
    view.takeLanes.set(11, new TakeLaneView());
    view.selected = [20, 777];
    view.focused = 777;
    view.detail = 20;

    assert.equal(view.prune(aMultitrack()), true);
    assert.deepEqual([...view.tracks.keys()], [10]);
    assert.deepEqual([...view.takeLanes.keys()], [11]);
    assert.deepEqual(view.selected, [20]);
    assert.equal(view.focused, undefined);
    assert.equal(view.detail, 20);
    assert.equal(view.prune(aMultitrack()), false, "and pruning twice finds nothing to do");
});

test("a field a newer window wrote survives a load and a save", () => {
    const written = {
        name: "arranger", fold: "tracks",
        tracks: { "10": { height: 96, waveform: "rectified" } },
    };
    const view = MultitrackView.read(written);
    assert.equal(view.extra.fold, "tracks");
    assert.equal((view.tracks.get(10)!.extra as Record<string, unknown>).waveform,
                 "rectified");
    assert.deepEqual(view.write(), written);
});

test("a file written without views reads back without them", () => {
    const file = new MultitrackFile();
    file.multitrack = aMultitrack();
    assert.equal(file.write().views, undefined);
    assert.deepEqual(MultitrackFile.read(file.write()).views, []);
});

test("a document value is read as the crate reads it", async () => {
    const { Meter } = await import("../src/document.ts");
    // What the crate carries is carried (a crossfade's half, a window it
    // cannot read), what it defaults is defaulted (a fade shape it has no name
    // for is equal power), and what it refuses is refused (a field the format
    // requires).
    const written = { length: 0.5, crossfade: true };
    assert.deepEqual(Fade.read(written).write(), written);
    assert.equal(Fade.read({ length: 0.5, shape: "linear" }).shape, "wel");
    const refused: [{ read(written: Record<string, unknown>): unknown }, Record<string, unknown>][] = [
        [Fade, { shape: "lin" }],
        [Tempo, { tempo: 2 }],
        [Meter, { beats: 3, unit: 4 }],
        [Span, { start: 1 }],
        [Automation, { points: [] }],
        [Automation, { id: 1, points: [{ at: 0 }] }],
        [Source, { location: { at: "volatile" } }],
        [Source, { lifetime: "session" }],
    ];
    for (const [kind, value] of refused) assert.throws(() => kind.read(value));
    // A window the crate cannot read is carried whole, as a fill it does not
    // know, rather than refused.
    const broken = { fill: "window", window: { source: { source: 1 } } };
    const content = Content.read(broken);
    assert.equal(content.window, undefined);
    assert.deepEqual(content.write(), broken);
});

test("a fade writes the shape the crate reads", () => {
    // A shape the crate has no name for is equal power there, so it is
    // written as equal power is: not at all.
    assert.deepEqual(new Fade(1, "linear").write(), { length: 1 });
    assert.deepEqual(new Fade(1, "lin").write(), { length: 1, shape: "lin" });
});

test("a source the general tree names is dangling too", () => {
    // A node of the file's general tree names a source as a region does,
    // so one the table does not hold is reported, as the crate reads it.
    const file = MultitrackFile.read({
        format: DOCUMENT_FORMAT, metadata: { application: "multitrack" },
        document: {
            version: 1,
            root: {
                id: 5, kind: "vector",
                source: { source: 9, lifetime: "external", generation: 0, range: { start: 0, end: 48000 } },
                config: { instrument: "playbuf" },
            },
        },
    });
    assert.deepEqual(file.dangling(), [9]);
});

test("the chains the other client wrote are read here", async () => {
    const multitrack = Multitrack.read(await vector());
    const guitars = track(multitrack, 30);
    assert.deepEqual(guitars.effects.map((e) => e.defName), ["eq", "verb"]);
    assert.equal(guitars.effects[0].values.gain, -3);
    assert.equal(guitars.effects[1].bypass, true);
    assert.equal(guitars.effects[1].id, 2);
    assert.equal(guitars.effects[1].plugin?.id, "org.example.verb", "what makes its def again");
    assert.deepEqual(guitars.effects[1].write().plugin, guitars.effects[1].plugin, "and written back");
    assert.equal(guitars.takeLanes.item(0).regions.item(0).effects[0].name, "wide");
    assert.equal(multitrack.master.effects[0].values.ceiling, -1);
    // a track's instrument: whole where it has values, a name where it has none
    assert.equal((guitars.instrument as Effect).values.cutoff, 800);
    guitars.instrument = new Effect("pluck");
    assert.equal(guitars.instrument, "pluck");
    guitars.instrument = undefined;
    assert.equal(guitars.instrument, undefined);
    // a chain written here is one edit, a new effect given the next id
    guitars.effects = [...guitars.effects, new Effect("delay")];
    assert.equal(guitars.effects[2].id, 3);
    multitrack.master.effects = [];
    assert.deepEqual(multitrack.master.effects, []);
});

test("the routing the other client wrote is read here", async () => {
    const multitrack = Multitrack.read(await vector());
    const [verb] = multitrack.buses;
    assert.deepEqual([verb.name, verb.channels], ["verb", 2]);
    assert.equal(track(multitrack, 36).feed, verb.id);
    assert.equal(track(multitrack, 36).soloSafe, true);
    assert.equal(track(multitrack, 36).meterTap, "pre_fader");
    const [send] = track(multitrack, 30).sends;
    assert.deepEqual([send.to, send.tap, send.level], [verb.id, "pre_fader", 0.5]);
    assert.equal(track(multitrack, 10).output, verb.id);
    assert.equal(track(multitrack, 30).output, "none");
    assert.equal(track(multitrack, 36).output, "master");
    assert.equal(track(multitrack, 40).output, undefined);
    assert.equal(multitrack.master.level, 0.8);
    // a send written here takes the next id, and a bus added one past all
    track(multitrack, 10).sends = [new Send(verb.id)];
    assert.equal(track(multitrack, 10).sends[0].id, 1);
    const bus = multitrack.addBus(1, "mono");
    assert.ok(bus.id > verb.id);
    assert.equal(multitrack.buses.length, 2);
});

test("the link sets the other client wrote are read here", async () => {
    const multitrack = Multitrack.read(await vector());
    const [band, vca] = multitrack.links;
    assert.deepEqual([band.name, band.members, band.mix, band.relative, band.edit, band.height, band.lanes], [
        "band",
        [30, 10],
        ["gain", "mute", "sends"],
        false,
        false,
        true,
        true,
    ]);
    assert.equal(vca.vca, 44);
    assert.equal(vca.height, false);
    assert.equal(vca.lanes, false);
    // a group written here carries a fader moved on one member to the other
    multitrack.addLink([track(multitrack, 10), track(multitrack, 40)], { mix: ["gain"], relative: false });
    track(multitrack, 10).level = 0.5;
    assert.equal(track(multitrack, 40).level, 0.5);
});

test("what a render leaves is read and written back", async () => {
    // A region's processes and a track's freeze are set by a render, never
    // by an edit here: read off what the multitrack holds, and carried
    // through a round trip as they came -- as the Python client's test reads
    // them.
    const written = (await vector()) as Record<string, any>;
    const lane = written.tracks[0].take_lanes[0];
    lane.regions[0].processed = {
        source: { source: 1, lifetime: "session", generation: 0 },
        duration: 2.0,
        at: 0.0,
        processes: [{ id: 1, def: "eq", values: { gain: -3.0 } }],
    };
    written.tracks[0].frozen = {
        source: { source: 9, lifetime: "session", generation: 0 },
        duration: 2.0,
    };
    const multitrack = Multitrack.read(written);
    const first = [...multitrack.tracks][0];
    const region = first.takeLanes.item(0).regions.item(0);
    assert.deepEqual(region.processes.map((p) => p.defName), ["eq"]);
    assert.equal(region.processes[0].values.gain, -3.0);
    assert.equal(first.frozen, true);
    assert.equal([...multitrack.tracks][1].frozen, false);
    assert.deepEqual(multitrack.write(), written);
});
