import { test } from "node:test";
import assert from "node:assert/strict";
import { healthTone, overviewFigures, summaryLine } from "./overview.js";

const d = (mount_point, used_percent) => ({ mount_point, used_percent, used_bytes: 1, total_bytes: 2 });
const n = (rx_bytes_per_sec) => ({ rx_bytes_per_sec, tx_bytes_per_sec: 1 });
const sys = (over) => ({
  cpu: { usage_percent: 34 },
  memory: { used_percent: 70, used_bytes: 7, total_bytes: 10 },
  disks: [],
  networks: [],
  ...over,
});

test("disk is the fullest one", () =>
  assert.equal(overviewFigures(sys({ disks: [d("/", 40), d("/data", 92)] })).disk.mount, "/data"));

test("no disks gives a null disk", () => assert.equal(overviewFigures(sys({ disks: [] })).disk, null));

test("network sums every interface", () =>
  assert.equal(overviewFigures(sys({ networks: [n(1000), n(500)] })).network.rx, 1500));

test("no system data gives null", () => assert.equal(overviewFigures(null), null));

test("summary counts rows, and uses the host", () =>
  assert.equal(summaryLine({ rows: [1, 2, 3], gaps: [], clear: false }, "atlas-01"), "3 things need attention on atlas-01"));

test("summary singular and no host", () =>
  assert.equal(summaryLine({ rows: [1], gaps: [], clear: false }, null), "1 thing needs attention"));

test("summary never says all clear with a gap", () =>
  assert.equal(summaryLine({ rows: [], gaps: [{}], clear: false }, "h"), "Some checks are unavailable on h"));

test("summary when clear", () =>
  assert.equal(summaryLine({ rows: [], gaps: [], clear: true }, "h"), "Nothing needs attention on h"));

test("summary when no checks are running", () =>
  assert.equal(summaryLine({ rows: [], gaps: [], clear: false }, "h"), "No checks are running on h"));

test("health tone follows the server's capitalized values", () => {
  assert.equal(healthTone("Critical"), "negative");
  assert.equal(healthTone("Warning"), "warning");
  assert.equal(healthTone("Healthy"), "positive");
  assert.equal(healthTone("warning"), "warning");
  assert.equal(healthTone(undefined), "neutral");
});
