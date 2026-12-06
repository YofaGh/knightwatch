export const PAGE_LABELS = {
  overview: "Overview",
  machine: "Machine",
  workloads: "Workloads",
  screens: "Screens",
  events: "Events",
  settings: "Settings",
};

const REDIRECTS = {
  system: "machine",
  processes: "workloads/processes",
  systemd: "workloads/services",
  docker: "workloads/containers",
  history: "events",
};

export function workloadTypes(info) {
  const types = [];
  if (info.docker) types.push("containers");
  if (info.systemd) types.push("services");
  if (info.pid?.length > 0 || info.top_processes || info.allow_process_commands) {
    types.push("processes");
  }
  return types;
}

export function visiblePages(info) {
  const pages = ["overview"];
  if (info.system_resources) pages.push("machine");
  if (workloadTypes(info).length > 0) pages.push("workloads");
  if (!info.blind) pages.push("screens");
  pages.push("events", "settings");
  return pages;
}

function decode(part) {
  if (!part) return null;
  try {
    return decodeURIComponent(part);
  } catch {
    return null;
  }
}

export function parseRoute(hash, info) {
  let path = (hash ?? "").replace(/^#/, "");
  if (Object.hasOwn(REDIRECTS, path)) path = REDIRECTS[path];
  const [page, view, ...rest] = path.split("/");

  if (!visiblePages(info).includes(page)) {
    return { page: "overview", view: null, item: null };
  }
  if (page !== "workloads") return { page, view: null, item: null };

  const types = workloadTypes(info);
  if (!types.includes(view)) return { page, view: types[0], item: null };
  return { page, view, item: decode(rest.join("/")) };
}

export function routeHash({ page, view, item }) {
  let hash = `#${page}`;
  if (view) hash += `/${view}`;
  if (view && item != null) hash += `/${encodeURIComponent(item)}`;
  return hash;
}
