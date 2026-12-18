// The timecode a ruler counts in, through the core every client binds:
// the same values the Python client's tests read.

import assert from "node:assert/strict";
import test from "node:test";

import { loadCore } from "../src/base/core.ts";
import { timecode, timecodeSecs } from "../src/base/time.ts";

await loadCore();

test("a whole rate counts its frames by the clock", () => {
    assert.equal(timecode(3723.2, 25), "01:02:03:05");
    assert.equal(timecode(-1, 25), "-00:00:01:00");
    assert.equal(timecodeSecs("00:00:01:12", 25), 1.48);
});

test("a drop-frame count keeps with the clock", () => {
    assert.equal(timecode(3600, 29.97, true), "01:00:00;00");
    assert.equal(timecode(3600, 29.97), "00:59:56:12");
    assert.equal(timecodeSecs("01:00:00;00", 29.97, true), 107892 / (30000 / 1001));
});

test("a rate that is none, or text that is no timecode, is refused", () => {
    assert.throws(() => timecode(1, 30, true), RangeError);
    assert.throws(() => timecode(1, 29.5), RangeError);
    assert.throws(() => timecodeSecs("00:00:00:25", 25), RangeError);
    assert.throws(() => timecodeSecs("ab", 25), RangeError);
});
