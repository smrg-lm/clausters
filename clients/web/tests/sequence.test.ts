// An event sequence: events as concrete data, held by the document, each with an
// identity of its own. The handle edits the Rust structure in place, and a page
// reads and writes it through objects -- a `SeqEvent` per event, an
// `Automation` per curve -- that these tests read back.
//
// The Python client's `tests/test_sequence.py` is the same suite; keep them
// reading alike.

import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { loadCore } from "../src/base/core.ts";
import { TempoMap } from "../src/base/time.ts";
import { OscScore } from "../src/base/connection.ts";
import { Event, OscItem } from "../src/seq/event.ts";
import { Automation } from "../src/document.ts";
import { EventSequence } from "../src/seq/sequence.ts";

await loadCore();

const sequence = () =>
    new EventSequence([
        [0.0, new Event({ midinote: 60 })],
        [1.0, new Event({ midinote: 62 })],
        [2.0, new Event({ midinote: 64 })],
    ]);

test("events are held in beat order", () => {
    const seq = new EventSequence([[2.0, new Event({ midinote: 64 })], [0.0, new Event({ midinote: 60 })]]);
    assert.equal(seq.length, 2);
    assert.deepEqual([...seq].map(([beat, event]) => [beat, event.midinote()]), [[0, 60], [2, 64]]);
    assert.deepEqual([...seq.events].map((event) => event.at), [0, 2]);
});

test("removing an event leaves its neighbours theirs", () => {
    const seq = sequence();
    const [first, second, third] = seq.events;
    first.remove();
    second.at = 3.0;
    assert.ok(second.at === 3.0 && second.get("midinote") === 62);
    assert.ok(third.get("midinote") === 64);
    assert.deepEqual([...seq.events], [third, second]);
    assert.equal(first.sequence, null);
    assert.throws(() => { first.at = 1.0; }, /no longer holds/);
});

test("an add answers the event it made", () => {
    const seq = sequence();
    const added = seq.events.add(5.0, { midinote: 70 });
    assert.ok(added === seq.events.item(-1) && added.at === 5.0 && added.get("midinote") === 70);
    const again = seq.events.add(5.0, added); // its keys, copied
    assert.ok(again !== added);
    assert.deepEqual(seq.events.at(5.0), [added, again]);
});

test("a key is written with its family's coherence", () => {
    const seq = new EventSequence([[0.0, new Event({ freq: 440.0, midinote: 69 })]]);
    const [event] = seq.events;
    event.set("midinote", 72);
    assert.ok(Math.abs(event.event.freq() - 523.2511306) < 1e-6);
});

test("the tempo map travels with the events", () => {
    const seq = new EventSequence([[0.0, { midinote: 60, sustain: 2.0 }]], {
        tempoMap: new TempoMap(2.0),
    });
    assert.ok(Math.abs(seq.tempoMap!.secsAt(4.0) - 2.0) < 1e-9);
    seq.tempoMap = null;
    assert.equal(seq.tempoMap, null);
    assert.equal(seq.duration(), 2.0);
});

test("the data round-trips, ids and all", () => {
    const seq = sequence();
    const back = EventSequence.fromData(seq.data());
    assert.deepEqual(back.data(), seq.data());
    assert.equal(EventSequence.fromData([{ at: 1.0, data: { midinote: 60 } }]).events.item(0).at, 1);
});

test("the events are objects, and one event is one object", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60 })],
        [1.0, new Event({ midinote: 62 })],
        [1.0, new Event({ midinote: 64 })],
        [3.0, new Event({ midinote: 67 })],
    ]);
    const first = seq.events.item(0);
    assert.ok(first === seq.events.item(0) && first === [...seq.events][0], "the identity map");
    assert.ok(first.at === 0 && first.get("midinote") === 60 && first.has("midinote"));
    assert.ok(first.event instanceof Event && first.event.get("midinote") === 60);
    assert.deepEqual(seq.events.at(1.0).map((e) => e.get("midinote")), [62, 64]);
    assert.deepEqual(seq.events.range(0.5, 3.0).map((e) => e.get("midinote")), [62, 64], "half-open");
    assert.ok(seq.events.item(-1).get("midinote") === 67 && seq.events.length === 4);
    assert.equal(new Map([[first, "a key"]]).get(seq.events.item(0)), "a key");
});

test("a read sees what the sequence holds now", () => {
    const seq = sequence();
    const second = seq.events.item(1);
    seq.applyIntent({ intent: "move", id: 2, at: 5.0 }); // as a hand on the roll
    assert.ok(second.at === 5.0 && seq.events.item(-1) === second);
    seq.applyIntent({ intent: "remove", id: 2 });
    assert.equal(second.sequence, null);
    assert.throws(() => second.at, /no longer holds/);
});

test("the curves read as automation, with their holder", () => {
    const seq = sequence();
    seq.applyIntent({ intent: "automation", automation: {
        id: 0, target: { cc: 74 }, name: "brightness",
        points: [{ at: 0.0, value: 0.0 }, { at: 2.0, value: 127.0 }],
    } });
    seq.applyIntent({ intent: "eventautomation", id: 1, automation: {
        id: 0, target: { bend: true }, points: [{ at: 0.0, value: 1.0 }],
    } });
    const [brightness] = seq.automation;
    assert.ok(brightness.name === "brightness" && brightness.held);
    assert.deepEqual(brightness.target, { cc: 74 });
    assert.deepEqual(brightness.toPoints().slice(0, 2), [0, 0]);
    const bend = seq.events.item(0).automation.item(0);
    assert.equal(bend, seq.events.item(0).automation.item(0));
    assert.deepEqual(bend.target, { bend: true });
    assert.equal(seq.events.item(1).automation.length, 0);
});

test("a history asked for records the page's changes and brings objects back", () => {
    const seq = sequence();
    const [first, second] = seq.events;
    const history = seq.history;
    // Read through a call, so an assert on one read narrows nothing the next
    // one reads: the holder is what changes between them.
    const holder = (event: { sequence: EventSequence | null }) => event.sequence;
    first.at = 0.5;
    const added = seq.events.add(3.0, { midinote: 70 });
    assert.ok(history.undoLabel === "add an event" && history.canUndo);
    assert.ok(history.undo() && holder(added) === null && seq.length === 3);
    assert.ok(history.redo() && holder(added) === seq && seq.events.item(-1) === added,
        "a redone add brings back the same event, and the same object");
    second.remove();
    assert.ok(history.undo() && holder(second) === seq && second.get("midinote") === 62);
    const curve = seq.automation.add({ cc: 1 }, { points: [[0.0, 0.0]] });
    assert.ok(history.undo() && !curve.held);
    assert.ok(history.redo() && curve.held && curve === seq.automation.item(0));
});

test("a block is one entry, and nests", () => {
    const seq = sequence();
    seq.history.entry("humanize", () => {
        for (const event of seq.events) {
            event.set("velocity", 90);
            seq.history.entry("inner", () => { event.at += 0.25; });
        }
    });
    assert.equal(seq.history.undoLabel, "humanize");
    assert.deepEqual([...seq.events].map((event) => event.at), [0.25, 1.25, 2.25]);
    assert.equal(seq.history.undo(), true);
    assert.deepEqual([...seq.events].map((event) => event.at), [0, 1, 2]);
    assert.ok(seq.events.item(0).get("velocity") === undefined && !seq.history.canUndo);
});

test("a refused edit says why", () => {
    const seq = sequence();
    seq.setMidi("1.0");
    assert.throws(() => seq.events.item(0).automation.add({ bend: true }, { points: [[0.0, 0.0]] }), /MIDI 1\.0/);
});

test("a note holds a written length only where one was written", () => {
    const seq = new EventSequence([
        [0.0, { midinote: 60, sustain: 0.5 }],
        [1.0, { midinote: 62, sustain: 0.5, dur: 1.0 }],
        [2.0, { midinote: 64 }],
    ]);
    assert.deepEqual(
        [...seq.events].map((e) => e.get("dur")),
        [undefined, 1.0, 1.0],
    );
    // read as a free event it is written as long as it sounds
    assert.deepEqual(
        [...seq].map(([, e]) => e.get("dur")),
        [0.5, 1.0, 1.0],
    );
    assert.deepEqual(seq.toRows(["dur"]), [[0.5], [1.0], [1.0]]);
    // and a copy of it states no more than it did
    assert.equal(seq.events.add(3.0, seq.events.item(0)).has("dur"), false);
    // a MIDI file says how long a note sounds, and no written length
    const back = EventSequence.fromSmf(seq.toSmf(96));
    assert.ok([...back.events].every((e) => !e.has("dur")));
});

test("a sequence goes to a MIDI file and back", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, velocity: 100, sustain: 1.0 })],
        [1.5, new Event({ midinote: 64, velocity: 80, sustain: 0.5, channel: 2 })],
    ], { tempoMap: new TempoMap(4.0) });
    const data = seq.toSmf(96);
    assert.equal(new TextDecoder().decode(data.slice(0, 4)), "MThd");
    const back = EventSequence.fromSmf(data);
    assert.deepEqual(
        [...back].map(([beat, e]) =>
            [beat, e.get("midinote"), e.get("velocity"), e.get("sustain"), e.get("channel")]),
        [[0, 60, 100, 1, undefined], [1.5, 64, 80, 0.5, 2]],
    );
    assert.ok(Math.abs(back.tempoMap!.secsAt(4.0) - 1.0) < 1e-9);
    assert.throws(() => EventSequence.fromSmf(new TextEncoder().encode("nope")), /not a MIDI file/);
});

test("a sequence names instants its MIDI file keeps", () => {
    const seq = new EventSequence([[0.0, new Event({ midinote: 60, sustain: 1.0 })]]);
    seq.markers = [[2.0, "verse", "#ff0000"], [0.5, null]];
    assert.deepEqual(seq.markers, [[0.5, null, null], [2.0, "verse", "#ff0000"]]);
    // a MIDI file keeps no colour
    const back = EventSequence.fromSmf(seq.toSmf(96));
    assert.deepEqual(back.markers, [[0.5, null, null], [2.0, "verse", null]]);
    assert.throws(() => { seq.markers = [[-1.0, "before"]]; }, /from 0 on/);
});

test("a sequence is counted by its meters", () => {
    const seq = new EventSequence([[0.0, new Event({ midinote: 60, sustain: 1.0 })]]);
    assert.deepEqual(seq.meters, []);
    seq.meters = [[2, 7, 8], [0, 3, 4]];
    assert.deepEqual(seq.meters, [[0, 3, 4], [2, 7, 8]]);
    // and a file of it has them
    assert.deepEqual(EventSequence.fromSmf(seq.toSmf()).meters, seq.meters);
    // with the key it is written in
    seq.reading = { key: "Eb" };
    for (const back of [EventSequence.fromSmf(seq.toSmf()), EventSequence.fromClip(seq.toClip())]) {
        assert.equal((back.data() as { notation: { key: string } }).notation.key, "Eb");
    }
    assert.deepEqual(EventSequence.fromClip(seq.toClip()).meters, seq.meters);
    assert.throws(() => { seq.meters = [[0, 4, 5]]; }, /note value/);
    seq.meters = [];
    assert.deepEqual(seq.meters, []);
});

test("a timeline renders into the events it plays", async () => {
    const { OscItem, Timeline } = await import("../src/seq/timeline.ts");
    const { pbind, pseq } = await import("../src/seq/index.ts");
    const child = new Timeline([[0.0, new Event({ midinote: 72, dur: 1.0, legato: 1.0 })]], { tempo: 4.0 });
    const tl = new Timeline([
        [0.0, new Event({ degree: 0, dur: 1.0, legato: 0.5 })],
        [1.0, pbind({ midinote: pseq([62, 64]), dur: 0.5 })],
        [2.0, OscItem("/cue", 1)],
        [3.0, child],
    ], { tempo: 2.0 });
    const seq = await tl.renderEvents();
    assert.deepEqual(
        [...seq].map(([beat, e]) => [beat, e.get("type") ?? "note", e.get("midinote"), e.get("addr")]),
        [[0, "note", 60, undefined], [1, "note", 62, undefined], [1.5, "note", 64, undefined],
            [2, "osc", undefined, "/cue"], [3, "note", 72, undefined]],
    );
    // The child's note lasts one of its beats: half a beat of the parent's.
    assert.ok(Math.abs(Number(seq.events.item(-1).get("sustain")) - 0.5) < 1e-9);
    assert.ok(Math.abs(seq.tempoMap!.secsAt(2.0) - 1.0) < 1e-9, "the timeline's map rides along");
    assert.equal((await tl.renderEvents(1.2)).length, 2);
});

test("a pattern renders into the events it plays", async () => {
    const { pbind, pn, pseq } = await import("../src/seq/index.ts");
    const seq = await pbind({ degree: pseq([0, 2, 4]), dur: 0.5 }).renderEvents();
    assert.deepEqual([...seq].map(([beat, e]) => [beat, e.get("degree")]), [[0, 0], [0.5, 2], [1, 4]]);
    assert.equal((await pbind({ degree: pn(0) }).renderEvents(3.5)).length, 4);
});

test("a score reads into a sequence and a sequence engraves", async () => {
    const { OscItem } = await import("../src/seq/timeline.ts");
    const { sheetFromTimeline, toSequence } = await import("../src/notation/mei.ts");
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, dur: 1.0 })],
        [1.0, new Event({ midinote: 64, dur: 1.0 })],
        [1.5, OscItem("/cue")],
    ]);
    const back = toSequence(sheetFromTimeline(seq));
    assert.deepEqual(
        [...back].map(([beat, e]) => [beat, e.get("midinote"), e.get("dur")]),
        [[0, 60, 1], [1, 64, 1]],
        "the osc event has no pitch, so no note on the page",
    );
});

test("a sequence curve and a note's curve are curves the sequence holds", () => {
    const seq = sequence();
    const first = seq.events.item(0);
    const curve = seq.automation.add({ cc: 74 }, { points: [[0.0, 0.0], [2.0, 127.0]], name: "brightness" });
    const bend = first.automation.add({ bend: true }, { points: [[0.0, 0.0], [0.5, 1.0]] });
    assert.deepEqual([...seq.automation], [curve]);
    assert.deepEqual([...first.automation], [bend]);
    assert.deepEqual([curve.name, curve.points.length], ["brightness", 2]);
    curve.points = [[0.0, 10.0], [4.0, 20.0]]; // written back whole
    const written = seq.data() as { automation: { points: unknown[] }[] };
    assert.deepEqual(written.automation[0].points[1], { at: 4.0, value: 20.0 });
    assert.equal(curve, seq.automation.item(0), "it keeps its id, so it is the same object");
    bend.remove();
    curve.remove();
    assert.ok(!curve.held && seq.automation.length === 0 && first.automation.length === 0);
});

test("a free curve becomes the view once added", () => {
    const level = new Automation({ target: { control: "amp" }, points: [[0.0, 0.1], [4.0, 0.5]], name: "level" });
    assert.ok(!level.held && level.id === 0);
    assert.ok(sequence().automation.add(level) === level && level.held);
    level.name = "loudness";
    assert.ok(level.write().name === "loudness" && level.id !== 0);
    assert.throws(() => sequence().automation.add(level), /held already/);
});

test("a MIDI spec admits the curves it can say", () => {
    const seq = sequence();
    const first = seq.events.item(0);
    assert.equal(seq.midi, null, "a sequence for the server");
    seq.setMidi("1.0");
    assert.equal(seq.midi, "1.0");
    first.automation.add({ pressure: true }, { points: [[0.0, 0.5]] });
    assert.throws(() => first.automation.add({ bend: true }, { points: [[0.0, 0.0]] }), /MIDI 1\.0/);
    seq.setMidi("mpe", { members: 7 });
    assert.equal(seq.midi, "mpe");
    assert.deepEqual(seq.data().midi, { mpe: { upper: false, members: 7 } });
    first.automation.add({ bend: true }, { points: [[0.0, 0.0]] });
    assert.throws(() => seq.setMidi("1.0"), /bend/);
    seq.setMidi(null);
    assert.equal(seq.midi, null);
});

test("a sequence states its parts or reads one per staff", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 72, channel: 0 })],
        [0.0, new Event({ midinote: 48, channel: 1 })],
    ]);
    assert.ok(!seq.partsStated);
    assert.deepEqual(seq.parts, [{ channels: [0] }, { channels: [1] }]);
    assert.ok(!("parts" in seq.data()), "derived parts are not written");
    seq.parts = [{ name: "Piano", staves: 2, channels: [0, 1] }];
    assert.ok(seq.partsStated);
    assert.deepEqual(seq.parts, [{ name: "Piano", staves: 2, channels: [0, 1] }]);
    assert.throws(() => {
        seq.parts = [{ channels: [1] }, { channels: [1] }];
    }, /channel 1/);
    seq.parts = [];
    assert.ok(!seq.partsStated);
});

test("a sequence keeps the reading it is read with", () => {
    const seq = sequence();
    assert.equal(seq.reading, null);
    seq.reading = { meter: "3/4", division: 8 };
    assert.deepEqual(seq.reading, { meter: "3/4", division: 8 });
    assert.deepEqual(seq.data().notation, { reading: { meter: "3/4", division: 8 } });
    assert.throws(() => {
        seq.reading = { division: "sixteen" };
    }, /reading/);
    seq.reading = null;
    assert.equal(seq.reading, null);
    assert.ok(!("notation" in seq.data()));
});

test("notes are joined and unjoined as one line", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60 })],
        [1.0, new Event({ midinote: 64 })],
        [2.0, new Event({ midinote: 64 })],
        [3.0, new Event({ midinote: 67 })],
    ]);
    const [first, second, third, fourth] = [...seq.events];
    seq.join([first!, second!, third!]);
    assert.deepEqual([...seq.events].map((e) => e.get("joins") ?? null), [null, first!.id, second!.id, null]);
    assert.ok(!("notation" in seq.data()), "a played line gains no slur");
    seq.unjoin([second!]);
    assert.deepEqual([...seq.events].map((e) => e.get("joins") ?? null), [null, null, null, null]);
    assert.throws(() => seq.join([fourth!]), /two notes/);
    // a line written as notation is slurred where it is joined
    const written = new EventSequence(
        [60, 62, 64].map((m, i) => [i, new Event({ midinote: m, staff: 0, voice: 0, value: [1, 4] })] as [number, Event]),
    );
    written.join([...written.events]);
    const ends = [...written.events].map((e) => e.id);
    assert.deepEqual((written.data().notation as { spanners: unknown[] }).spanners, [
        { kind: "slur", from: ends[0], to: ends[2], join: true },
    ]);
    // and a note taken away leaves no join naming it
    written.events.item(1).remove();
    assert.deepEqual([...written.events].map((e) => e.get("joins") ?? null), [null, null]);
});

test("a performance is derived from what is written", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, staff: 0, voice: 0, value: [1, 4], sustain: 1.0, articulations: ["stacc"] })],
        [1.0, new Event({ midinote: 62, staff: 0, voice: 0, value: [1, 4], sustain: 1.0 })],
    ]);
    seq.realize();
    const [staccato, plain] = [...seq.events].map((e) => e.get("sustain") as number);
    assert.ok(staccato! < plain! && plain === 1.0, "the staccato is held short");
    assert.deepEqual([...seq.events].map((e) => e.get("midinote")), [60, 62], "what is written stays");
    seq.realize({ detach: 0.5 });
    assert.equal(seq.events.item(1).get("sustain"), 0.5);
});

test("a sequence's curves go to a MIDI file and back", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, velocity: 100, sustain: 1.0 })],
        [0.0, new Event({ midinote: 64, velocity: 100, sustain: 1.0 })],
    ]);
    seq.setMidi("mpe");
    seq.automation.add({ cc: 7 }, { points: [[0.0, 100.0]] });
    seq.events.item(0).automation.add({ bend: true }, { points: [[0.0, 6.0]] });
    const messages = seq.midiMessages();
    assert.deepEqual([messages[0][0], [...messages[0][1]]], [0, [0xb0, 101, 0]], "the zone first");
    const back = EventSequence.fromSmf(seq.toSmf());
    assert.equal(back.midi, "mpe");
    assert.deepEqual([...back.automation].map((curve) => curve.target), [{ cc: 7 }], "the master's: the zone's");
    const bent = [...back.events].find((e) => e.automation.length > 0)!;
    assert.deepEqual(bent.automation.item(0).target, { bend: true });
    assert.ok(Math.abs(Number(bent.automation.item(0).points[0].value) - 6.0) < 1e-9);
});

// The file of the next test, without its spaces: the same text in both suites,
// so both clients write the same one.
const OWN_FILE =
    '{"format":5,"metadata":{"application":"notes"},"sequence":{"automation":[{"i' +
    'd":2,"points":[{"at":0,"value":0.5},{"at":2,"value":1}],"target":{"control":' +
    '"cutoff"}}],"events":[{"at":0,"data":{"add_action":1,"amp":0.1,"has_' +
    'gate":false,"instrument":"pluck","legato":0.8,"midinote":60,"octave":5,"pan"' +
    ':-0.25,"root":0,"scale":[0,2,4,5,7,9,11],"stretch":1,"sustain":1,"target":0,' +
    '"type":"note"},"id":1}],"format":"events","next_id":2,"tempo_map":[{"beats":0,"tempo":1.5}]}}';

/** A format 0 file of one note under a lyric, "verse": what a sequence does
 *  not hold. */
function sungSmf(key: number): Uint8Array {
    const body = [0, 0xff, 5, 5, ...new TextEncoder().encode("verse")];
    body.push(0, 0x90, key, 100, 0x83, 0x60, 0x80, key, 0, 0, 0xff, 0x2f, 0);
    const head = [...new TextEncoder().encode("MThd"), 0, 0, 0, 6, 0, 0, 0, 1, 1, 0xe0];
    const size = [0, 0, 0, body.length];
    return Uint8Array.from([...head, ...new TextEncoder().encode("MTrk"), ...size, ...body]);
}

test("a sequence saved over its MIDI file keeps what the file holds", async () => {
    const folder = mkdtempSync(join(tmpdir(), "clausters-sequence-"));
    const path = join(folder, "song.mid");
    writeFileSync(path, sungSmf(60));
    const seq = await EventSequence.open(path);
    seq.events.item(0).set("midinote", 62);
    await seq.save(path);
    assert.ok(Buffer.from(readFileSync(path)).includes("verse"));
    assert.equal((await EventSequence.open(path)).events.item(0).get("midinote"), 62);
    // another file is written whole
    const other = join(folder, "other.mid");
    await seq.save(other);
    assert.ok(!Buffer.from(readFileSync(other)).includes("verse"));
});

test("a sequence for the server has a file of its own", async () => {
    const folder = mkdtempSync(join(tmpdir(), "clausters-sequence-"));
    const seq = new EventSequence([], { tempoMap: new TempoMap(1.5) });
    seq.events.add(0.0, { instrument: "pluck", midinote: 60, sustain: 1.0, pan: -0.25 });
    const points: [number, number][] = [
        [0.0, 0.5],
        [2.0, 1.0],
    ];
    seq.automation.add({ control: "cutoff" }, { points });
    const path = join(folder, "line.clseq");
    assert.equal(await seq.save(path), path);
    assert.equal(readFileSync(path, "utf8").replace(/\s/g, ""), OWN_FILE);
    const back = await EventSequence.open(path);
    assert.equal(back.format, "events");
    assert.deepEqual(back.data(), seq.data());
    // another kind of file is a copy, and says what it leaves out
    assert.deepEqual(seq.leftOut(path), []);
    const midi = join(folder, "line.mid");
    const left = seq.leftOut(midi);
    assert.equal(left.length, 2);
    assert.equal(left[1], "a curve MIDI 1.0 has no word for");
    await seq.save(midi);
    assert.equal((await EventSequence.open(midi)).format, "1.0");
    await seq.save(join(folder, "line.midi2"));
    assert.equal((await EventSequence.open(join(folder, "line.midi2"))).format, "2.0");
    const page = join(folder, "line.mei");
    await seq.save(page);
    assert.ok(readFileSync(page, "utf8").includes("<mei"));
    assert.deepEqual(back.data(), seq.data(), "the sequence is as it was");
    const other = join(folder, "other.json");
    writeFileSync(other, '{"format": 5, "metadata": {"application": "multitrack"}}');
    await assert.rejects(EventSequence.open(other), /multitrack application/);
});

test("a sequence goes to a MIDI 2.0 clip and back", () => {
    const seq = new EventSequence([[0.0, new Event({ midinote: 60, velocity: 100, sustain: 1.0 })]]);
    seq.setMidi("2.0");
    const first = seq.events.item(0);
    first.automation.add({ bend: true }, { points: [[0.0, 12.0]] });
    first.automation.add({ cc: 1 }, { points: [[0.0, 64.0]] });
    const data = seq.toClip();
    assert.equal(new TextDecoder().decode(data.slice(0, 8)), "SMF2CLIP");
    const back = EventSequence.fromClip(data);
    assert.equal(back.midi, "2.0");
    const values = Object.fromEntries([...back.events.item(0).automation].map(
        (c) => [Object.keys(c.target as Record<string, unknown>)[0], Number(c.points[0].value)]));
    assert.ok(Math.abs(values.bend - 12.0) < 1e-6);
    assert.ok(Math.abs(values.cc - 64.0) < 1e-3);
    assert.throws(() => EventSequence.fromClip(new TextEncoder().encode("MThd")), /SMF2CLIP/);
});

test("a sequence curve goes to its notes and a chord gives it back", () => {
    const seq = new EventSequence([60, 64, 67].map((m) => [1.0, new Event({ midinote: m, sustain: 2.0 })]));
    const curve = seq.automation.add({ bend: true, channel: 0 }, { points: [[0.0, 0.0], [4.0, 4.0]] });
    seq.automation.toEvents(curve);
    assert.ok(seq.automation.length === 0 && !curve.held);
    for (const event of seq.events) {
        assert.deepEqual(event.automation.item(0).points.map((p) => [p.at, p.value]), [[0, 1], [2, 3]]);
    }
    const back = seq.automation.fromEvents({ bend: true });
    assert.deepEqual([...seq.automation], [back]);
    assert.deepEqual(back.target, { bend: true, channel: 0 });
    const [first, second] = seq.events;
    first.automation.add({ pressure: true }, { points: [[0.0, 0.0], [2.0, 1.0]] });
    second.automation.add({ pressure: true }, { points: [[0.0, 0.0], [2.0, 0.5]] });
    assert.throws(() => seq.automation.fromEvents({ pressure: true }), /cannot say both/);
});

test("a sequence is read as rows of the keys chosen", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, dur: 1.0 })],
        [1.0, new Event({ degree: 2, dur: 0.5, velocity: 127 })],
        [1.5, { pitches: [{ step: "e", alter: -1, octave: 4 }], dur: 2.0 }],
    ]);
    assert.deepEqual(seq.toRows(["midinote", "dur"]), [
        [60, 1],
        [64, 0.5],
        [63, 2],
    ]);
    // a velocity has an amp; a key it lacks is null
    assert.deepEqual(seq.toRows(["at", "amp", "pan"])[1], [1, 1, null]);
});

test("a line of rows plays back to back and reads back", () => {
    const rows = [
        [null, 0.5],
        [60, 1],
        [[64, 67], 1.5],
        [null, 1],
        [72, 2],
    ];
    const seq = EventSequence.fromRows(rows);
    assert.deepEqual(
        [...seq.events].map((e) => e.at),
        [0.5, 1.5, 1.5, 4],
    );
    assert.deepEqual(seq.toRows(["midinote", "dur"], { line: true }), rows);
    // one row per event otherwise, and rows that name their places keep them
    assert.deepEqual(seq.toRows(["midinote"]), [[60], [64], [67], [72]]);
    const placed = EventSequence.fromRows(
        [
            [2, 60],
            [0, 72],
        ],
        ["at", "midinote"],
    );
    assert.deepEqual(placed.toRows(["at", "midinote"]), [
        [0, 72],
        [2, 60],
    ]);
    assert.throws(() => EventSequence.fromRows([[60]]), /row 0/);
});

test("a sequence is separated into its lines", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 72, dur: 1.0, staff: 0, voice: 0 })],
        [0.0, new Event({ midinote: 60, dur: 2.0, staff: 0, voice: 1, channel: 1 })],
        [0.0, new Event({ midinote: 48, dur: 2.0, staff: 1, voice: 0, channel: 2 })],
    ]);
    seq.setMidi("1.0");
    seq.automation.add({ cc: 11, channel: 2 }, { points: [[0.0, 50.0]] });
    const voices = seq.separate();
    assert.deepEqual(
        voices.map((part) => part.toRows(["midinote"])),
        [[[72]], [[60]], [[48]]],
    );
    assert.deepEqual(
        voices.map((part) => part.automation.length),
        [0, 0, 1],
    );
    // an event keeps the id it had
    assert.deepEqual(
        voices.flatMap((part) => part.toRows(["id"])),
        seq.toRows(["id"]),
    );
    const bass = voices[2];
    assert.deepEqual(bass.toRows(["staff", "channel"]), [[0, 2]], "its staff is the top one");
    assert.equal(bass.midi, "1.0");
    assert.equal(seq.separate("staff").length, 2);
    assert.equal(seq.separate("channel").length, 3);
    assert.equal(seq.length, 3, "the whole is not changed");
    // a line whose note bends on its own is a channel to each note
    bass.setMidi("2.0");
    bass.events.item(0).automation.add(
        { bend: true },
        {
            points: [
                [0.0, 0.0],
                [2.0, 2.0],
            ],
        },
    );
    assert.equal(bass.separate("channel")[0].midi, "mpe");
    assert.throws(() => seq.separate("track" as "voice"), /separated by/);
});

test("a performance is written as its page in place or in a copy", () => {
    const take = new EventSequence([
        [0.03, new Event({ midinote: 60, dur: 0.97, instrument: "bell" })],
        [1.01, new Event({ midinote: 64, dur: 0.5, instrument: "bell" })],
    ]);
    const copy = take.notated({ meter: "3/4", division: 8 }, "ties");
    assert.deepEqual([...take.events].map((e) => e.get("value") ?? null), [null, null], "the copy changes nothing");
    assert.deepEqual([...copy.events].map((e) => e.at), [0, 1]);
    assert.equal((copy.parts[0]!.writing as { polyphony: string }).polyphony, "ties");
    take.toNotation({ meter: "3/4" });
    assert.deepEqual(take.events.item(0).get("value"), [1, 4]);
    assert.equal(take.events.item(0).get("instrument"), "bell");
    assert.equal((take.reading as { meter: string }).meter, "3/4");
    assert.throws(() => take.toNotation(undefined, "chords" as "ties"), /voices/);
});

test("a note is split in two with its keys on both halves", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, sustain: 2.0, staccato: true })],
        [2.0, new Event({ midinote: 62, sustain: 1.0 })],
    ]);
    const [first, after] = [...seq.events];
    seq.join([first!, after!]);
    seq.split([first!], 0.5);
    const [a, b, c] = [...seq.events];
    assert.deepEqual([a!.at, b!.at, c!.at], [0.0, 0.5, 2.0]);
    assert.equal(a!.get("sustain"), 0.5);
    assert.equal(b!.get("sustain"), 1.5);
    assert.ok(a!.get("staccato") && b!.get("staccato"));
    assert.equal(b!.get("joins") ?? null, null);
    assert.equal(c!.get("joins"), b!.id);
    assert.throws(() => seq.split([c!], 5.0), /inside none/);
});

test("the pitch line is a run from each attack", () => {
    const seq = new EventSequence([
        [0.0, new Event({ midinote: 60, sustain: 1.0 })],
        [1.0, new Event({ midinote: 62, sustain: 1.0 })],
        [3.0, new Event({ midinote: 64, sustain: 1.0 })],
    ]);
    const [first, second, third] = [...seq.events];
    seq.join([first!, second!]);
    const runs = seq.pitchLine();
    assert.deepEqual(runs.map((run) => run.notes.map((e) => e.id)), [
        [first!.id, second!.id],
        [third!.id],
    ]);
    assert.deepEqual(runs[0]!.points, [[0, 60], [1, 60], [1, 62], [2, 62]]);
    assert.deepEqual(runs[1]!.points, [[3, 64], [4, 64]]);
});

test("a sequence is an OSC score and a score a sequence", () => {
    const seq = new EventSequence([
        [0.0, OscItem("/bus_set", 3, ["f", 1.0])],
        [0.0, new Event({ midinote: 69, amp: 0.5, sustain: 1.0 })],
        [1.0, new Event({ instrument: "pluck", freq: 220.0, amp: 0.25, sustain: 1.0, cutoff: 800 })],
        [4.0, new Event({ type: "rest", dur: 0.0 })],
    ], { tempoMap: new TempoMap(2.0) });
    const score = seq.toOscScore();
    assert.ok(score instanceof OscScore);
    assert.equal(score.length, 6);
    assert.equal(score.end, 2.0);
    // a beat a second, and the same commands again
    const back = EventSequence.fromOscScore(score);
    const events = [...back.events];
    assert.deepEqual(events.map((e) => [e.at, e.get("type")]), [
        [0.0, "osc"], [0.0, "note"], [0.5, "note"], [2.0, "rest"]]);
    assert.deepEqual(events[0].get("args"), [3, ["f", 1.0]]);
    assert.equal(events[2].get("instrument"), "pluck");
    assert.equal(events[2].get("cutoff"), 800);
    assert.equal(events[2].get("sustain"), 0.5);
    assert.deepEqual(back.toOscScore().bytes(), score.bytes());
    assert.deepEqual(EventSequence.fromOscScore(score.bytes()).data(), back.data());
    assert.throws(() => EventSequence.fromOscScore(Uint8Array.from([0, 0, 0, 8, 1])));
});
