import { test } from "node:test";
import assert from "node:assert/strict";
import { serverStatus, summarizeStatus } from "./status.js";

test("every monitor failing is offline even before the slower info check fails", () => {
  const polls = { docker: { enabled: true, error: "x" }, systemd: { enabled: true, error: "x" }, screen: { enabled: false } };
  assert.equal(serverStatus(polls, null).kind, "offline");
});

test("with no monitors enabled, the info check decides", () => {
  const polls = { docker: { enabled: false } };
  assert.equal(serverStatus(polls, null).kind, "live");
  assert.equal(serverStatus(polls, "down").kind, "offline");
});

test("all enabled sources failing is offline", () =>
  assert.deepEqual(summarizeStatus([{ enabled: true, error: "x" }, { enabled: false }]), { kind: "offline", pausedCount: 0 }));

test("one failure among several stays live", () =>
  assert.equal(summarizeStatus([{ enabled: true, error: "x" }, { enabled: true }]).kind, "live"));

test("paused monitors are counted", () =>
  assert.deepEqual(summarizeStatus([{ enabled: true, paused: true }, { enabled: true, paused: true }, { enabled: true }]), { kind: "paused", pausedCount: 2 }));

test("no enabled sources is live", () => assert.equal(summarizeStatus([]).kind, "live"));

test("offline takes priority over paused", () =>
  assert.equal(summarizeStatus([{ enabled: true, error: "x", paused: true }]).kind, "offline"));
