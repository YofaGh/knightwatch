import { apiFetch } from "../api.js";

/** Sends a command; resolves to the response text, throws the server's error text. */
async function send(method, url, body) {
  const opts = { method };
  if (body !== undefined) {
    opts.headers = { "Content-Type": "application/json" };
    opts.body = JSON.stringify(body);
  }
  const r = await apiFetch(url, opts);
  const text = await r.text().catch(() => "");
  if (r.ok) return text;
  // The server answers errors with either plain text or a JSON message.
  let message = text;
  try {
    message = JSON.parse(text).message ?? text;
  } catch {}
  throw new Error(message || `HTTP ${r.status}`);
}

const post = (url, body) => send("POST", url, body);

export const containerCommand = (action, idOrName) =>
  post(`/api/docker/${action}-container`, { id_or_name: idOrName });

export const unitCommand = (unitName, action) =>
  post("/api/systemd/control-unit", { unit_name: unitName, action });

export const killProcess = (pid, signal) => post(`/api/process/kill/${pid}`, { signal });
export const killTree = (pid) => post(`/api/process/kill-tree/${pid}`);
export const trackProcess = (pid) => post(`/api/process/track/${pid}`);
export const untrackProcess = (pid) => post(`/api/process/untrack/${pid}`);

export const setPollPaused = (monitor, paused) =>
  post(`/api/${monitor}/poll/${paused ? "pause" : "resume"}`);

export async function setPollInterval(monitor, ms) {
  if (!Number.isFinite(ms) || ms < 100) throw new Error("Must be at least 100 ms");
  await post(`/api/${monitor}/poll/interval`, { interval_ms: ms });
}

export const setThresholds = (thresholds) => post("/api/resources/thresholds", thresholds);
export const setRefreshMask = (mask) => post("/api/resources/refresh-mask", mask);
export const shutdownServer = () => post("/api/shutdown");

export async function getUpdateStatus() {
  const r = await apiFetch("/api/update");
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return r.json();
}
export const installUpdate = () => post("/api/update");
export const setUpdateCheck = (enabled) => send("PUT", "/api/update/check", { enabled });
