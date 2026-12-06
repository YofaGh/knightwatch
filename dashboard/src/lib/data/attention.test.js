import { test } from "node:test";
import assert from "node:assert/strict";
import { buildAttention } from "./attention.js";

const ok = (data) => ({ enabled: true, data, error: null, paused: false });
const off = { enabled: false, data: null, error: null, paused: false };
const clearAlarms = { cpu: { active: false, since: null }, memory: { active: false, since: null }, disks: [], battery_low: { active: false, since: null } };
const quiet = { alarms: ok(clearAlarms), failedUnits: ok([]), containers: ok([]), trees: ok([]) };
const container = (name, status, health = "none") => ({ id: name + "id", short_id: name, name, image: "i", status, health, stats: null });

test("nothing wrong is clear", () => {
  const r = buildAttention(quiet);
  assert.deepEqual(r.rows, []);
  assert.deepEqual(r.gaps, []);
  assert.equal(r.clear, true);
});

test("failed unit offers start", () => {
  const [row] = buildAttention({ ...quiet, failedUnits: ok([{ unit_name: "nginx.service" }]) }).rows;
  assert.equal(row.kind, "service");
  assert.equal(row.reason, "failed");
  assert.equal(row.action, "start");
  assert.equal(row.href, "#workloads/services/nginx.service");
});

test("dead, restarting and unhealthy containers are listed; exited and healthy are not", () => {
  const rows = buildAttention({
    ...quiet,
    containers: ok([
      container("a", "dead"),
      container("b", "restarting"),
      container("c", "running", "unhealthy"),
      container("d", "exited"),
      container("e", "running", "healthy"),
      container("f", { unknown: "x" }),
    ]),
  }).rows;
  assert.deepEqual(rows.map((r) => [r.name, r.reason, r.action]), [
    ["a", "dead", null],
    ["b", "restarting", null],
    ["c", "unhealthy", "restart"],
  ]);
});

test("a tracked root that is missing or Gone is listed", () => {
  const rows = buildAttention({
    ...quiet,
    trees: ok([
      { root_pid: 7, root: null, children: [] },
      { root_pid: 8, root: { pid: 8, name: "w", state: "Gone" }, children: [] },
      { root_pid: 9, root: { pid: 9, name: "x", state: "Running" }, children: [] },
      { root_pid: 10, root: { pid: 10, name: "y", state: { Other: "zombie" } }, children: [] },
    ]),
  }).rows;
  assert.deepEqual(rows.map((r) => r.name), ["PID 7", "w"]);
  assert.equal(rows[0].href, "#workloads/processes/7");
});

test("active alarms are listed, including each disk, and a null since is fine", () => {
  const rows = buildAttention({
    ...quiet,
    alarms: ok({
      cpu: { active: true, since: { secs_since_epoch: 1, nanos_since_epoch: 0 } },
      memory: { active: false, since: null },
      disks: [["/", { active: true, since: null }], ["/data", { active: false, since: null }]],
      battery_low: { active: true, since: null },
    }),
  }).rows;
  assert.deepEqual(rows.map((r) => r.name), ["CPU", "Disk /", "Battery"]);
  assert.equal(rows[1].since, null);
  assert.equal(rows[0].href, "#machine");
});

test("rows are ordered service, container, process, alarm", () => {
  const rows = buildAttention({
    alarms: ok({ ...clearAlarms, cpu: { active: true, since: null } }),
    failedUnits: ok([{ unit_name: "u.service" }]),
    containers: ok([container("c", "dead")]),
    trees: ok([{ root_pid: 1, root: null, children: [] }]),
  }).rows;
  assert.deepEqual(rows.map((r) => r.kind), ["service", "container", "process", "alarm"]);
});

test("workloadCount leaves out alarms", () => {
  const r = buildAttention({
    ...quiet,
    alarms: ok({ ...clearAlarms, cpu: { active: true, since: null } }),
    failedUnits: ok([{ unit_name: "u.service" }]),
    containers: ok([container("c", "dead")]),
  });
  assert.equal(r.rows.length, 3);
  assert.equal(r.workloadCount, 2);
});

for (const [name, patch, reason] of [
  ["error", { containers: { enabled: true, data: null, error: "x", paused: false } }, "error"],
  ["paused", { containers: { enabled: true, data: [], error: null, paused: true } }, "paused"],
  ["loading", { containers: { enabled: true, data: null, error: null, paused: false } }, "loading"],
]) {
  test(`a ${name} check is a gap and is not clear`, () => {
    const r = buildAttention({ ...quiet, ...patch });
    assert.deepEqual(r.gaps, [{ source: "containers", reason }]);
    assert.equal(r.clear, false);
  });
}

test("an error with old data keeps the rows and adds a gap", () => {
  const r = buildAttention({ ...quiet, containers: { enabled: true, data: [container("a", "dead")], error: "x", paused: false } });
  assert.equal(r.rows.length, 1);
  assert.equal(r.gaps.length, 1);
});

test("disabled monitors are neither rows nor gaps", () => {
  const r = buildAttention({ alarms: off, failedUnits: ok([]), containers: off, trees: off });
  assert.deepEqual(r.gaps, []);
  assert.equal(r.clear, true);
});

test("nothing enabled is not all clear", () => {
  const r = buildAttention({ alarms: off, failedUnits: off, containers: off, trees: off });
  assert.deepEqual(r.gaps, []);
  assert.equal(r.clear, false);
});

test("a paused state that isn't known yet is a gap", () => {
  const r = buildAttention({ ...quiet, containers: { enabled: true, data: [], error: null, paused: null } });
  assert.deepEqual(r.gaps, [{ source: "containers", reason: "loading" }]);
  assert.equal(r.clear, false);
});
