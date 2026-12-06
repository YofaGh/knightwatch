// Monitor poll statuses refresh every few seconds, so they notice an outage first.
export function serverStatus(polls, infoError) {
  const monitors = Object.values(polls).filter((p) => p.enabled);
  return summarizeStatus(monitors.length > 0 ? monitors : [{ enabled: true, error: infoError }]);
}

export function summarizeStatus(sources) {
  const enabled = sources.filter((s) => s.enabled);
  const pausedCount = enabled.filter((s) => s.paused).length;
  if (enabled.length > 0 && enabled.every((s) => s.error)) {
    return { kind: "offline", pausedCount };
  }
  return { kind: pausedCount > 0 ? "paused" : "live", pausedCount };
}
