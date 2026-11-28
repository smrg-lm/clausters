// The menu builders: an entry of each kind as the wire reads it (mirrors
// clients/python/tests/test_gui_menu.py).

import assert from "node:assert/strict";
import test from "node:test";

import { entry } from "../src/gui/guidef.ts";

test("an open recent names the kinds it lists", () => {
    assert.deepEqual(entry("Open Recent", undefined, { recent: ["wav", "flac"] }), {
        label: "Open Recent",
        recent: ["wav", "flac"],
    });
    assert.deepEqual(entry("Open Recent", undefined, { recent: [] }), {
        label: "Open Recent",
        recent: [],
    });
});
