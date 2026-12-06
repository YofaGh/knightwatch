export const ROW_LIMIT = 500;

export function limitRows(rows, limit = ROW_LIMIT) {
  return { rows: rows.slice(0, limit), total: rows.length };
}

export function filterByQuery(list, query, fields) {
  const q = (query ?? "").trim().toLowerCase();
  if (!q) return list;
  return list.filter((item) => fields.some((f) => String(item[f] ?? "").toLowerCase().includes(q)));
}

export function findItem(list, key, id) {
  return list.find((item) => String(item[key]) === String(id)) ?? null;
}

const byName = (key) => (a, b) => String(a[key]).localeCompare(String(b[key]));

function containerRank(c) {
  if (c.health === "unhealthy") return 0;
  if (c.status === "dead") return 1;
  if (c.status === "restarting") return 2;
  return 3;
}

export function sortContainers(list) {
  const name = byName("name");
  return [...list].sort((a, b) => containerRank(a) - containerRank(b) || name(a, b));
}

export function unitTypeLabel(type) {
  if (typeof type === "string") return type;
  return type?.other ?? "unknown";
}

export function filterUnits(units, { query, state, unitType }) {
  let out = units;
  // Failed units of any type need attention, so that view never hides them by type.
  if (unitType && unitType !== "all" && state !== "failed") {
    out = out.filter((u) => unitTypeLabel(u.unit_type) === unitType);
  }
  if (state && state !== "all") out = out.filter((u) => u.active_state === state);
  return filterByQuery(out, query, ["unit_name", "description"]);
}

export function sortUnits(units) {
  const name = byName("unit_name");
  const rank = (u) => (u.active_state === "failed" ? 0 : 1);
  return [...units].sort((a, b) => rank(a) - rank(b) || name(a, b));
}

export function processStateLabel(state) {
  if (typeof state === "string") return state.toLowerCase();
  if (state?.Other) return state.Other;
  return "unknown";
}

function processRow(proc, { depth, isRoot, hasChildren = false, expanded = false }) {
  return {
    key: String(proc.pid),
    depth,
    pid: proc.pid,
    name: proc.name,
    state: proc.state,
    cpu_usage: proc.cpu_usage,
    memory_bytes: proc.memory_bytes,
    isRoot,
    hasChildren,
    expanded,
    proc,
  };
}

export function treeRows(trees, expanded) {
  const rows = [];
  for (const tree of trees) {
    const isOpen = expanded.has(tree.root_pid);
    if (tree.root) {
      rows.push(
        processRow(tree.root, { depth: 0, isRoot: true, hasChildren: tree.children.length > 0, expanded: isOpen }),
      );
    } else {
      rows.push({
        key: String(tree.root_pid),
        depth: 0,
        pid: tree.root_pid,
        name: `PID ${tree.root_pid}`,
        state: "Gone",
        cpu_usage: null,
        memory_bytes: null,
        isRoot: true,
        hasChildren: tree.children.length > 0,
        expanded: isOpen,
        proc: null,
      });
    }
    if (isOpen) {
      for (const child of tree.children) rows.push(processRow(child, { depth: 1, isRoot: false }));
    }
  }
  // A tracked process can also be another tree's child; rows are keyed by PID.
  const seen = new Set();
  return rows.filter((r) => !seen.has(r.key) && seen.add(r.key));
}
