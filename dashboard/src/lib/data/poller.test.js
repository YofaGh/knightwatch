import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { createPoller } from "./poller.js";

function deferredLoad() {
  const calls = [];
  const load = () =>
    new Promise((resolve, reject) => {
      calls.push({ resolve, reject });
    });
  return { load, calls };
}

const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve();
};

function withTimers(fn) {
  return async () => {
    mock.timers.enable({ apis: ["setTimeout", "Date"] });
    try {
      await fn();
    } finally {
      mock.timers.reset();
    }
  };
}

test("a failure keeps the last data and records the error", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  calls[0].resolve({ a: 1 });
  await flush();
  const okAt = p.state.lastOkAt;
  assert.ok(okAt !== null);
  mock.timers.tick(1000);
  calls[1].reject(new Error("boom"));
  await flush();
  assert.deepEqual(p.state.data, { a: 1 });
  assert.equal(p.state.error, "boom");
  assert.equal(p.state.lastOkAt, okAt);
  p.stop();
}));

test("a later success clears the error", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  calls[0].reject(new Error("boom"));
  await flush();
  assert.equal(p.state.error, "boom");
  mock.timers.tick(1000);
  calls[1].resolve({ a: 2 });
  await flush();
  assert.equal(p.state.error, null);
  assert.deepEqual(p.state.data, { a: 2 });
  assert.ok(p.state.lastOkAt !== null);
  p.stop();
}));

test("the next poll waits for the current request", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  mock.timers.tick(3000);
  await flush();
  assert.equal(calls.length, 1);
  p.stop();
}));

test("an older response cannot overwrite a newer one", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  p.refresh();
  calls[1].resolve("new");
  await flush();
  calls[0].resolve("old");
  await flush();
  assert.equal(p.state.data, "new");
  p.stop();
}));

test("a response after stop() is ignored", withTimers(async () => {
  const { load, calls } = deferredLoad();
  let changes = 0;
  const p = createPoller({ load, intervalMs: 1000, onChange: () => changes++ });
  p.start();
  const before = changes;
  p.stop();
  calls[0].resolve("late");
  await flush();
  assert.equal(p.state.data, null);
  assert.equal(changes, before);
}));

test("paused makes no requests, but refresh() still does", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  calls[0].resolve("a");
  await flush();
  p.setPaused(true);
  mock.timers.tick(5000);
  await flush();
  assert.equal(calls.length, 1);
  p.refresh();
  assert.equal(calls.length, 2);
  p.stop();
}));

test("resuming starts polling again", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  calls[0].resolve("a");
  await flush();
  p.setPaused(true);
  p.setPaused(false);
  assert.equal(calls.length, 2);
  p.stop();
}));

test("setIntervalMs takes effect on the next wait", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  p.setIntervalMs(5000);
  calls[0].resolve("a");
  await flush();
  mock.timers.tick(1000);
  assert.equal(calls.length, 1);
  mock.timers.tick(4000);
  assert.equal(calls.length, 2);
  p.stop();
}));

test("Unauthorized is not recorded as an error", withTimers(async () => {
  const { load, calls } = deferredLoad();
  const p = createPoller({ load, intervalMs: 1000 });
  p.start();
  calls[0].reject(new Error("Unauthorized"));
  await flush();
  assert.equal(p.state.error, null);
  p.stop();
}));
