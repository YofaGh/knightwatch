import { untrack } from "svelte";
import { apiFetch, auth } from "../api.js";
import { workloadTypes } from "../routes.js";
import { buildAttention } from "./attention.js";
import { getUpdateStatus } from "./commands.js";
import { createPoller } from "./poller.js";
import { serverStatus } from "./status.js";

const STATUS_CHECK_MS = 5000;
const INFO_MS = 30000;
const ALARMS_MS = 10000;
const DEFAULT_MS = 2000;

const FALLBACK_INFO = {
  auth_enabled: false,
  shutdown_enabled: false,
  blind: false,
  pid: [],
  top_processes: false,
  limit_processes: 5,
  telegram_bot: false,
  slack_bot: false,
  system_resources: false,
  systemd: false,
  docker: false,
  allow_process_commands: false,
  allow_screen_commands: false,
  allow_system_resources_commands: false,
  allow_systemd_commands: false,
  allow_docker_commands: false,
};

export async function getJson(url) {
  const r = await apiFetch(url);
  if (!r.ok) throw new Error(`Request failed (${r.status})`);
  return r.json();
}

const blankSource = () => ({
  enabled: false,
  data: null,
  error: null,
  lastOkAt: null,
  loading: false,
  paused: false,
  interval: null,
  refresh: () => Promise.resolve(),
});

// `paused` stays null until the server has said, so nothing reads as "running" too early.
const blankPoll = () => ({ enabled: false, interval: null, paused: null, error: null });

class Store {
  token = $state(null);
  info = $state(null);
  loadedInfo = $state(false);
  infoError = $state(null);
  /** `GET /api/update`, or null until it loads or when it can't. */
  update = $state(null);

  system = $state(blankSource());
  alarms = $state(blankSource());
  failedUnits = $state(blankSource());
  containers = $state(blankSource());
  trees = $state(blankSource());

  polls = $state({
    screen: blankPoll(),
    process: blankPoll(),
    resources: blankPoll(),
    systemd: blankPoll(),
    docker: blankPoll(),
  });

  attention = $derived(
    buildAttention({
      alarms: this.alarms,
      failedUnits: this.failedUnits,
      containers: this.containers,
      trees: this.trees,
    }),
  );

  status = $derived(serverStatus(this.polls, this.infoError));
}

export const store = new Store();

auth.subscribe((s) => {
  store.token = s.token;
});

export function canCommand(flag) {
  return Boolean(store.info?.[flag] && store.token);
}

// One source per enabled monitor. `pollKey` ties it to that monitor's poll status.
const SOURCES = [
  { key: "system", url: "/api/system", pollKey: "resources", on: (i) => i.system_resources },
  { key: "alarms", url: "/api/alarms", pollKey: "resources", fixedMs: ALARMS_MS, on: (i) => i.system_resources },
  { key: "failedUnits", url: "/api/failed_units", pollKey: "systemd", on: (i) => i.systemd },
  { key: "containers", url: "/api/docker-containers", pollKey: "docker", on: (i) => i.docker },
  { key: "trees", url: "/api/process/trees", pollKey: "process", on: (i) => i.pid?.length > 0 || i.allow_process_commands },
];

const POLLS = {
  screen: (i) => !i.blind,
  process: (i) => workloadTypes(i).includes("processes"),
  resources: (i) => i.system_resources,
  systemd: (i) => i.systemd,
  docker: (i) => i.docker,
};

const sourcePollers = new Map();
const statusPollers = new Map();
let infoPoller = null;

function applyPollToSources(pollKey) {
  const poll = store.polls[pollKey];
  for (const def of SOURCES) {
    if (def.pollKey !== pollKey) continue;
    const poller = sourcePollers.get(def.key);
    if (!poller) continue;
    if (!def.fixedMs && poll.interval) poller.setIntervalMs(poll.interval);
    poller.setPaused(poll.paused);
    store[def.key].paused = poll.paused;
    store[def.key].interval = poll.interval;
  }
}

function syncSources(info) {
  for (const def of SOURCES) {
    const enabled = Boolean(def.on(info));
    const existing = sourcePollers.get(def.key);
    if (enabled && !existing) {
      const poller = createPoller({
        load: () => getJson(def.url),
        intervalMs: def.fixedMs ?? DEFAULT_MS,
        onChange: ({ data, error, lastOkAt, loading }) => {
          Object.assign(store[def.key], { data, error, lastOkAt, loading });
        },
      });
      sourcePollers.set(def.key, poller);
      Object.assign(store[def.key], {
        enabled: true,
        paused: store.polls[def.pollKey].paused,
        refresh: poller.refresh,
      });
      poller.start();
    } else if (!enabled && existing) {
      existing.stop();
      sourcePollers.delete(def.key);
      store[def.key] = blankSource();
    }
  }

  for (const [key, isOn] of Object.entries(POLLS)) {
    const enabled = Boolean(isOn(info));
    const existing = statusPollers.get(key);
    store.polls[key].enabled = enabled;
    if (enabled && !existing) {
      const poller = createPoller({
        load: () => getJson(`/api/${key}/poll/status`),
        intervalMs: STATUS_CHECK_MS,
        onChange: ({ data, error }) => {
          store.polls[key].error = error;
          if (!data) return;
          store.polls[key].paused = data.paused;
          store.polls[key].interval = data.interval;
          applyPollToSources(key);
        },
      });
      statusPollers.set(key, poller);
      poller.start();
    } else if (!enabled && existing) {
      existing.stop();
      statusPollers.delete(key);
      store.polls[key] = blankPoll();
    }
  }
}

export function refreshPollStatus(key) {
  return statusPollers.get(key)?.refresh();
}

export function startStore() {
  if (infoPoller) return;
  infoPoller = createPoller({
    load: () => getJson("/api/info"),
    intervalMs: INFO_MS,
    onChange: ({ data, error }) => {
      store.infoError = error;
      if (data) {
        if (JSON.stringify(data) !== JSON.stringify(store.info)) store.info = data;
        store.loadedInfo = true;
        syncSources(data);
        infoPoller.setIntervalMs(INFO_MS);
      } else if (error) {
        // Nothing is known yet: render the shell as offline and retry quickly.
        store.info = store.info ?? FALLBACK_INFO;
        store.loadedInfo = true;
        infoPoller.setIntervalMs(STATUS_CHECK_MS);
      }
    },
  });
  infoPoller.start();
  refreshUpdate();
}

/** Reloads what the server knows about releases; a failure just leaves it unknown. */
export async function refreshUpdate() {
  try {
    store.update = await getUpdateStatus();
  } catch {
    store.update = null;
  }
}

export function stopStore() {
  infoPoller?.stop();
  infoPoller = null;
  store.loadedInfo = false;
  for (const poller of [...sourcePollers.values(), ...statusPollers.values()]) poller.stop();
  sourcePollers.clear();
  statusPollers.clear();
  for (const def of SOURCES) store[def.key] = blankSource();
  for (const key of Object.keys(POLLS)) store.polls[key] = blankPoll();
}

export function refreshInfo() {
  return infoPoller?.refresh();
}

// Polls one endpoint only while the calling component is mounted.
// `rate` is a store.polls key, or a number of milliseconds.
export function usePagePoller(load, rate) {
  const source = $state({
    data: null,
    error: null,
    lastOkAt: null,
    loading: false,
    refresh: () => Promise.resolve(),
  });
  let poller = null;

  $effect(() => {
    poller = createPoller({
      load,
      intervalMs: typeof rate === "number" ? rate : DEFAULT_MS,
      onChange: ({ data, error, lastOkAt, loading }) => {
        Object.assign(source, { data, error, lastOkAt, loading });
      },
    });
    source.refresh = poller.refresh;
    // The first request runs right here, and must not make its inputs dependencies of this effect.
    untrack(() => poller.start());
    return () => {
      poller.stop();
      poller = null;
    };
  });

  $effect(() => {
    if (typeof rate !== "string" || !poller) return;
    const poll = store.polls[rate];
    if (poll.interval) poller.setIntervalMs(poll.interval);
    if (poll.paused !== null) poller.setPaused(poll.paused);
  });

  return source;
}
