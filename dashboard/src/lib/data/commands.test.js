import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";

globalThis.sessionStorage = { getItem: () => null, setItem() {}, removeItem() {} };

let calls;
let reply;
globalThis.fetch = async (url, opts) => {
  calls.push({ url, opts });
  return reply;
};

const json = (status, body) => new Response(JSON.stringify(body), { status });

const { containerCommand, unitCommand, killProcess, killTree, setPollInterval, setPollPaused } = await import("./commands.js");

beforeEach(() => {
  calls = [];
  reply = json(200, {});
});

test("containerCommand posts to the right endpoint", async () => {
  await containerCommand("restart", "web");
  assert.equal(calls[0].url, "/api/docker/restart-container");
  assert.equal(calls[0].opts.method, "POST");
  assert.deepEqual(JSON.parse(calls[0].opts.body), { id_or_name: "web" });
});

test("unitCommand posts unit_name and action", async () => {
  await unitCommand("nginx.service", "reload");
  assert.equal(calls[0].url, "/api/systemd/control-unit");
  assert.deepEqual(JSON.parse(calls[0].opts.body), { unit_name: "nginx.service", action: "reload" });
});

test("killProcess sends the signal", async () => {
  await killProcess(5, "SIGTERM");
  assert.equal(calls[0].url, "/api/process/kill/5");
  assert.deepEqual(JSON.parse(calls[0].opts.body), { signal: "SIGTERM" });
});

test("killTree posts with no body", async () => {
  await killTree(5);
  assert.equal(calls[0].url, "/api/process/kill-tree/5");
  assert.equal(calls[0].opts.body, undefined);
});

test("setPollInterval uses interval_ms", async () => {
  await setPollInterval("docker", 2000);
  assert.equal(calls[0].url, "/api/docker/poll/interval");
  assert.deepEqual(JSON.parse(calls[0].opts.body), { interval_ms: 2000 });
});

test("setPollInterval rejects under 100 ms without calling fetch", async () => {
  await assert.rejects(setPollInterval("docker", 99), /100/);
  assert.equal(calls.length, 0);
});

test("setPollPaused picks pause or resume", async () => {
  await setPollPaused("screen", true);
  await setPollPaused("screen", false);
  assert.equal(calls[0].url, "/api/screen/poll/pause");
  assert.equal(calls[1].url, "/api/screen/poll/resume");
});

test("an error uses the server's message", async () => {
  reply = json(400, { message: "nope" });
  await assert.rejects(containerCommand("stop", "web"), { message: "nope" });
});

test("a plain-text error shows the server's text", async () => {
  reply = new Response("No docker container was found", { status: 404 });
  await assert.rejects(containerCommand("stop", "web"), { message: "No docker container was found" });
});

test("an empty error falls back to the status", async () => {
  reply = new Response("", { status: 500 });
  await assert.rejects(containerCommand("stop", "web"), { message: "HTTP 500" });
});

const { getUpdateStatus, installUpdate, setUpdateCheck } = await import("./commands.js");

test("getUpdateStatus reads GET /api/update", async () => {
  reply = json(200, { current: "2.0.0", latest: "2.1.0", installed: null, check_enabled: true });
  const status = await getUpdateStatus();
  assert.equal(calls[0].url, "/api/update");
  assert.equal(calls[0].opts.method ?? "GET", "GET");
  assert.equal(status.latest, "2.1.0");
});

test("installUpdate posts and returns the server's message", async () => {
  reply = new Response("Updated knightwatch 2.0.0 → 2.1.0.", { status: 200 });
  assert.equal(await installUpdate(), "Updated knightwatch 2.0.0 → 2.1.0.");
  assert.equal(calls[0].url, "/api/update");
  assert.equal(calls[0].opts.method, "POST");
});

test("installUpdate throws the server's error text", async () => {
  reply = new Response("An update is already running", { status: 409 });
  await assert.rejects(installUpdate(), /already running/);
});

test("setUpdateCheck puts the flag", async () => {
  await setUpdateCheck(false);
  assert.equal(calls[0].url, "/api/update/check");
  assert.equal(calls[0].opts.method, "PUT");
  assert.deepEqual(JSON.parse(calls[0].opts.body), { enabled: false });
});
