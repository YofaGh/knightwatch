import { test } from "node:test";
import assert from "node:assert/strict";
import { parseRoute, routeHash, visiblePages, workloadTypes } from "./routes.js";

const all = { blind: false, system_resources: true, systemd: true, docker: true, pid: [1], top_processes: false, allow_process_commands: false };
const none = { blind: true, system_resources: false, systemd: false, docker: false, pid: [], top_processes: false, allow_process_commands: false };

test("visiblePages shows all pages when everything is on", () =>
  assert.deepEqual(visiblePages(all), ["overview", "machine", "workloads", "screens", "events", "settings"]));

test("visiblePages hides disabled monitors", () =>
  assert.deepEqual(visiblePages(none), ["overview", "events", "settings"]));

test("processes count as enabled by top_processes or commands alone", () => {
  assert.deepEqual(workloadTypes({ ...none, top_processes: true }), ["processes"]);
  assert.deepEqual(workloadTypes({ ...none, allow_process_commands: true }), ["processes"]);
});

test("old hashes redirect", () => {
  assert.equal(parseRoute("#system", all).page, "machine");
  assert.deepEqual(parseRoute("#docker", all), { page: "workloads", view: "containers", item: null });
  assert.deepEqual(parseRoute("#systemd", all), { page: "workloads", view: "services", item: null });
  assert.deepEqual(parseRoute("#processes", all), { page: "workloads", view: "processes", item: null });
  assert.equal(parseRoute("#history", all).page, "events");
  assert.equal(parseRoute("#screens", all).page, "screens");
});

test("unknown, empty and hidden hashes go to overview", () => {
  for (const h of ["", "#", "#nope", "#screens"]) assert.equal(parseRoute(h, none).page, "overview");
});

test("hashes named after built-in object properties go to overview", () => {
  for (const h of ["#constructor", "#toString", "#__proto__", "#hasOwnProperty"]) {
    assert.equal(parseRoute(h, all).page, "overview");
  }
});

test("workloads without a view opens the first enabled type", () => {
  assert.equal(parseRoute("#workloads", { ...all, docker: false }).view, "services");
  assert.equal(parseRoute("#workloads/containers", { ...all, docker: false }).view, "services");
});

test("item names survive a round trip", () => {
  for (const item of ["getty@tty1.service", "a/b c", "100%"]) {
    const hash = routeHash({ page: "workloads", view: "services", item });
    assert.equal(parseRoute(hash, all).item, item);
  }
});

test("a malformed percent does not throw", () =>
  assert.equal(parseRoute("#workloads/services/%E0%A4%A", all).item, null));
