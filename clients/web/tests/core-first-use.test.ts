// Under node the core loads on the first call that needs it: a script, like a
// test, can call a core-backed function with no `await loadCore()` first.
// Its own file, so nothing has loaded the core before it runs.

import assert from "node:assert/strict";
import test from "node:test";

import { coreLoaded, requireCore } from "../src/base/core.ts";

test("under node the core loads on the first call that needs it", () => {
    assert.equal(coreLoaded(), false);
    requireCore("a first call");
    assert.equal(coreLoaded(), true);
});
