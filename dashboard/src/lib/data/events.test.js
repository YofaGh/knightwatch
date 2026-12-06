import { test } from "node:test";
import assert from "node:assert/strict";
import { buildParams, createRequestGuard, eventKey, inRange, newestFirst, prependNew } from "./events.js";

test("empty values are left out", () =>
  assert.equal(buildParams({ source: "", since: null, limit: 50 }).toString(), "limit=50"));

test("events with the same timestamp get different keys", () =>
  assert.notEqual(
    eventKey({ timestamp: "t", source: "s", event: "a", data: {} }),
    eventKey({ timestamp: "t", source: "s", event: "b", data: {} }),
  ));

test("only the latest request stays current", () => {
  const guard = createRequestGuard();
  const first = guard.next();
  assert.equal(guard.isCurrent(first), true);
  const second = guard.next();
  assert.equal(guard.isCurrent(first), false);
  assert.equal(guard.isCurrent(second), true);
});

test("prependNew adds only unseen events to the front", () => {
  const ev = (event) => ({ timestamp: "t", source: "s", event, data: {} });
  const seen = new Set([eventKey(ev("old"))]);
  const merged = prependNew([ev("old")], [ev("new"), ev("old")], seen);
  assert.deepEqual(merged.map((e) => e.event), ["new", "old"]);
  assert.equal(seen.has(eventKey(ev("new"))), true);
});

test("newestFirst puts the latest first, and the last logged first among ties", () => {
  const ev = (timestamp, event) => ({ timestamp, event });
  const input = [ev("2026-01-01T00:00:01Z", "a"), ev("2026-01-01T00:00:02Z", "b"), ev("2026-01-01T00:00:02Z", "c")];
  assert.deepEqual(newestFirst(input).map((e) => e.event), ["c", "b", "a"]);
  assert.equal(input[0].event, "a");
});

// drift D4: the server writes "+00:00" and the bounds are toISOString() "…Z"
test("an event exactly at a bound is kept", () => {
  const at = "2026-11-29T10:00:00.000Z";
  assert.equal(inRange("2026-11-29T10:00:00+00:00", at, at), true);
});

test("local offsets are compared as instants", () => {
  // 13:00+03:30 is 09:30Z, before the bound
  assert.equal(inRange("2026-11-29T13:00:00+03:30", "2026-11-29T10:00:00.000Z", null), false);
  assert.equal(inRange("2026-11-29T13:00:00+03:30", null, "2026-11-29T10:00:00.000Z"), true);
});

test("no bounds keep everything, and unparsable timestamps compare as text", () => {
  assert.equal(inRange("anything", null, null), true);
  assert.equal(inRange("zzz", "2026-11-29T10:00:00.000Z", null), true);
  assert.equal(inRange("000", "2026-11-29T10:00:00.000Z", null), false);
});
