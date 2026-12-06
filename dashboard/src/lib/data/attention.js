import { routeHash } from "../routes.js";

const workloadHref = (view, item) => routeHash({ page: "workloads", view, item });

function serviceRows(units) {
  return units.map((u) => ({
    id: `service:${u.unit_name}`,
    kind: "service",
    name: u.unit_name,
    reason: "failed",
    since: null,
    action: "start",
    href: workloadHref("services", u.unit_name),
  }));
}

function containerRows(containers) {
  const rows = [];
  for (const c of containers) {
    let reason = null;
    if (c.status === "dead" || c.status === "restarting") reason = c.status;
    else if (c.health === "unhealthy") reason = "unhealthy";
    if (!reason) continue;
    rows.push({
      id: `container:${c.id}`,
      kind: "container",
      name: c.name,
      reason,
      since: null,
      action: reason === "unhealthy" ? "restart" : null,
      href: workloadHref("containers", c.name),
    });
  }
  return rows;
}

function processRows(trees) {
  const rows = [];
  for (const t of trees) {
    if (t.root && t.root.state !== "Gone") continue;
    rows.push({
      id: `process:${t.root_pid}`,
      kind: "process",
      name: t.root?.name ?? `PID ${t.root_pid}`,
      reason: "gone",
      since: null,
      action: null,
      href: workloadHref("processes", String(t.root_pid)),
    });
  }
  return rows;
}

function alarmRows(alarms) {
  const entries = [
    ["cpu", "CPU", alarms.cpu],
    ["memory", "Memory", alarms.memory],
    ...(alarms.disks ?? []).map(([mount, status]) => [`disk:${mount}`, `Disk ${mount}`, status]),
    ["battery", "Battery", alarms.battery_low],
  ];
  return entries
    .filter(([, , status]) => status?.active)
    .map(([key, name, status]) => ({
      id: `alarm:${key}`,
      kind: "alarm",
      name,
      reason: key === "battery" ? "low" : "over limit",
      since: status.since ?? null,
      action: null,
      href: "#machine",
    }));
}

const CHECKS = [
  ["failedUnits", "services", serviceRows],
  ["containers", "containers", containerRows],
  ["trees", "processes", processRows],
  ["alarms", "alarms", alarmRows],
];

export function buildAttention(sources) {
  const rows = [];
  const gaps = [];
  let checks = 0;
  for (const [key, source, toRows] of CHECKS) {
    const s = sources[key];
    if (!s?.enabled) continue;
    checks++;
    if (s.data != null) rows.push(...toRows(s.data));
    if (s.error) gaps.push({ source, reason: "error" });
    else if (s.paused) gaps.push({ source, reason: "paused" });
    else if (s.data == null || s.paused == null) gaps.push({ source, reason: "loading" });
  }
  return {
    rows,
    gaps,
    clear: checks > 0 && rows.length === 0 && gaps.length === 0,
    workloadCount: rows.filter((r) => r.kind !== "alarm").length,
  };
}
