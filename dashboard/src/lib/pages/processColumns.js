import { formatBytes } from "../utils/format.js";
import { processStateLabel } from "../data/workloads.js";

export const processColumns = [
  { key: "name", label: "Name", grow: true, phone: "title", value: (r) => r.name },
  { key: "pid", label: "PID", numeric: true, phone: "meta", value: (r) => `PID ${r.pid}` },
  { key: "state", label: "State", phone: "meta", value: (r) => processStateLabel(r.state) },
  { key: "cpu", label: "CPU", numeric: true, phone: "meta", value: (r) => (r.cpu_usage == null ? "—" : `${r.cpu_usage.toFixed(1)}%`) },
  { key: "memory", label: "Memory", numeric: true, phone: "value", value: (r) => (r.memory_bytes == null ? "—" : formatBytes(r.memory_bytes)) },
];

export const SIGNALS = [
  { value: "kill", label: "KILL" },
  { value: "term", label: "TERM" },
  { value: "int", label: "INT" },
  { value: "stop", label: "STOP" },
  { value: "cont", label: "CONT" },
];
