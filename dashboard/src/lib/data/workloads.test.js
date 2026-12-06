import { test } from "node:test";
import assert from "node:assert/strict";
import {
  filterByQuery,
  filterUnits,
  findItem,
  limitRows,
  processStateLabel,
  sortContainers,
  sortUnits,
  treeRows,
  unitTypeLabel,
} from "./workloads.js";

const c = (name, status, health = "none") => ({ name, status, health });
const u = (unit_name, unit_type, active_state = "active", description = "") => ({ unit_name, unit_type, active_state, description });
const p = (pid, state = "Running") => ({ pid, name: `p${pid}`, state, cpu_usage: 1, memory_bytes: 2 });
const tree = (pid, children) => ({ root_pid: pid, root: p(pid), children, child_count: children.length });

test("problem containers sort first, then by name", () =>
  assert.deepEqual(
    sortContainers([c("b", "running"), c("z", "dead"), c("a", "running"), c("y", "running", "unhealthy")]).map((x) => x.name),
    ["y", "z", "a", "b"],
  ));

test("limitRows caps at 500 and reports the total", () => {
  const r = limitRows(Array.from({ length: 3000 }, (_, i) => i));
  assert.equal(r.rows.length, 500);
  assert.equal(r.total, 3000);
});

test("filterByQuery is case-insensitive across fields", () =>
  assert.equal(filterByQuery([{ name: "Web", image: "nginx" }], "NGI", ["name", "image"]).length, 1));

test("an empty query returns everything", () =>
  assert.equal(filterByQuery([{ name: "a" }, { name: "b" }], "  ", ["name"]).length, 2));

test("a missing field does not throw", () =>
  assert.equal(filterByQuery([{ name: "a" }], "a", ["name", "missing"]).length, 1));

test("findItem returns null for an item that has gone", () =>
  assert.equal(findItem([{ name: "a" }], "name", "b"), null));

test("defaults to service units", () =>
  assert.deepEqual(
    filterUnits([u("a.service", "service"), u("b.timer", "timer")], { unitType: "service" }).map((x) => x.unit_name),
    ["a.service"],
  ));

test("All shows every unit type", () =>
  assert.equal(filterUnits([u("a.service", "service"), u("b.timer", "timer")], { unitType: "all" }).length, 2));

test("state filter narrows", () =>
  assert.equal(filterUnits([u("a.service", "service", "failed"), u("b.service", "service")], { unitType: "all", state: "failed" }).length, 1));

test("the failed state shows every unit type", () =>
  assert.equal(filterUnits([u("a.scope", { other: "scope" }, "failed")], { unitType: "service", state: "failed" }).length, 1));

test("other unit types filter by their name", () =>
  assert.equal(filterUnits([u("a.scope", { other: "scope" }), u("b.service", "service")], { unitType: "scope" }).length, 1));

test("unit type labels handle plain and other values", () => {
  assert.equal(unitTypeLabel("service"), "service");
  assert.equal(unitTypeLabel({ other: "scope" }), "scope");
  assert.equal(unitTypeLabel(undefined), "unknown");
});

test("search matches name or description", () => {
  const units = [u("a.service", "service", "active", "Web server"), u("b.service", "service")];
  assert.equal(filterUnits(units, { unitType: "all", query: "web" }).length, 1);
  assert.equal(filterUnits(units, { unitType: "all", query: "b.ser" }).length, 1);
});

test("failed sorts first, then by name", () =>
  assert.deepEqual(
    sortUnits([u("b", "service"), u("z", "service", "failed"), u("a", "service")]).map((x) => x.unit_name),
    ["z", "a", "b"],
  ));

test("collapsed shows only roots", () => assert.equal(treeRows([tree(1, [p(2), p(3)])], new Set()).length, 1));

test("expanded adds children at depth 1", () =>
  assert.deepEqual(treeRows([tree(1, [p(2)])], new Set([1])).map((r) => [r.pid, r.depth]), [[1, 0], [2, 1]]));

test("an exited root still has a row", () => {
  const [r] = treeRows([{ root_pid: 7, root: null, children: [], child_count: 0 }], new Set());
  assert.equal(r.pid, 7);
  assert.equal(r.proc, null);
  assert.equal(r.name, "PID 7");
});

test("a process in two trees appears once", () =>
  assert.deepEqual(
    treeRows([tree(1, [p(2)]), tree(2, [p(3)])], new Set([1, 2])).map((r) => r.pid),
    [1, 2, 3],
  ));

test("state labels handle plain and Other values", () => {
  assert.equal(processStateLabel("Running"), "running");
  assert.equal(processStateLabel({ Other: "zombie" }), "zombie");
  assert.equal(processStateLabel(undefined), "unknown");
});
