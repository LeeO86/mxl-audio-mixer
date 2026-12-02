// Unit check of the linked input patch across MXL inputs (1.7.0 B1): web/src/console.js, without a browser
// or a mixer. node web/tests/patch17.mjs
import assert from "node:assert/strict";
import { isLinked, linkedPatch } from "../src/console.js";

let n = 0;
const check = (what, fn) => (fn(), n++, console.log(`[patch17.mjs] PASS: ${what}`));
const at = (input, channel) => ({ input, channel });
const inputs = [
  { input: 6, channels: 2 },
  { input: 7, channels: 2 },
  { input: 8, channels: 1 },
  { input: 9, channels: 0 },
  { input: 10, channels: 4 },
];

check("the channels go on into the next inputs", () => {
  assert.deepEqual(linkedPatch(5, at(6, 1), inputs), [at(6, 1), at(6, 2), at(7, 1), at(7, 2), at(8, 1)]);
  // From 6·2 on; an input without channels is skipped.
  assert.deepEqual(linkedPatch(4, at(7, 2), inputs), [at(7, 2), at(8, 1), at(10, 1), at(10, 2)]);
});
check("past the last input, or without the input list, on the same input", () => {
  assert.deepEqual(linkedPatch(6, at(10, 1), inputs), [at(10, 1), at(10, 2), at(10, 3), at(10, 4), at(10, 5), at(10, 6)]);
  assert.deepEqual(linkedPatch(3, at(6, 2)), [at(6, 2), at(6, 3), at(6, 4)]);
});
check("signals and virtual outputs follow on the same source", () => {
  const p = { signal: "main", tap: "pre-fader", channel: 1 };
  assert.deepEqual(linkedPatch(2, p, inputs), [p, { ...p, channel: 2 }]);
  assert.deepEqual(linkedPatch(2, null, inputs), [null, null]);
});
check("a patch across inputs counts as linked", () => {
  assert.equal(isLinked([at(6, 2), at(7, 1)], inputs), true);
  assert.equal(isLinked([at(6, 1), at(6, 2)], inputs), true);
  assert.equal(isLinked([at(6, 2), at(6, 3)], inputs), false, "6 has two channels: 7·1 comes next");
  assert.equal(isLinked([at(6, 2), at(6, 3)]), true, "no input list: as before");
  assert.equal(isLinked([null, null], inputs), true);
  assert.equal(isLinked([at(7, 1), null], inputs), false);
  // The server's key order (channel first) and a tap object.
  assert.equal(isLinked([{ channel: 2, input: 6 }, { channel: 1, input: 7 }], inputs), true);
  const tap = (channel) => ({ channel, tap: { after: "eq" }, signal: "main" });
  assert.equal(isLinked([tap(1), { signal: "main", tap: { after: "eq" }, channel: 2 }], inputs), true);
});
console.log(`[patch17.mjs] ${n} checks passed`);
