// Lets a slow response notice that a newer request has replaced it.
export function createRequestGuard() {
  let latest = 0;
  return {
    next: () => ++latest,
    isCurrent: (id) => id === latest,
  };
}

// The server returns history oldest-first. Reversing first puts the last one
// logged ahead of others with the same timestamp. Compares raw strings, as the
// server does: localeCompare orders the punctuation in timestamps differently.
export function newestFirst(events) {
  return [...events].reverse().sort((a, b) => (a.timestamp < b.timestamp ? 1 : a.timestamp > b.timestamp ? -1 : 0));
}

// Adds events not seen yet to the front, and records them in `seen`.
export function prependNew(events, incoming, seen) {
  const fresh = incoming.filter((ev) => !seen.has(eventKey(ev)));
  fresh.forEach((ev) => seen.add(eventKey(ev)));
  return fresh.length > 0 ? [...fresh, ...events] : events;
}

export function buildParams(values) {
  const params = new URLSearchParams();
  for (const [k, v] of Object.entries(values)) {
    if (v !== null && v !== undefined && v !== "") params.set(k, v);
  }
  return params;
}

// Multiple events (e.g. a restart's `initial_snapshot` + `battery_state_changed`)
// can share the exact same timestamp, so cursor pagination can't just drop the
// first row of the next page: it has to dedupe by full signature, or a tie at
// a page boundary re-fetches the same group forever.
export function eventKey(ev) {
  return `${ev.timestamp}|${ev.source}|${ev.event}|${JSON.stringify(ev.data)}`;
}

// One bound against a timestamp: as instants, or as text when either doesn't parse.
function compare(timestamp, bound) {
  const a = Date.parse(timestamp);
  const b = Date.parse(bound);
  if (Number.isNaN(a) || Number.isNaN(b)) return timestamp < bound ? -1 : timestamp > bound ? 1 : 0;
  return a - b;
}

/** Whether `timestamp` is within the inclusive `since`/`until` bounds; a null bound is open. */
export function inRange(timestamp, since, until) {
  if (since && compare(timestamp, since) < 0) return false;
  if (until && compare(timestamp, until) > 0) return false;
  return true;
}
