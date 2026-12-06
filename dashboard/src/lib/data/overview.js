export function overviewFigures(system) {
  if (!system) return null;
  const fullest = system.disks.reduce(
    (top, d) => (!top || d.used_percent > top.used_percent ? d : top),
    null,
  );
  return {
    cpu: { percent: system.cpu.usage_percent },
    memory: {
      percent: system.memory.used_percent,
      used: system.memory.used_bytes,
      total: system.memory.total_bytes,
    },
    disk: fullest && {
      mount: fullest.mount_point,
      percent: fullest.used_percent,
      used: fullest.used_bytes,
      total: fullest.total_bytes,
    },
    network: {
      rx: system.networks.reduce((sum, n) => sum + n.rx_bytes_per_sec, 0),
      tx: system.networks.reduce((sum, n) => sum + n.tx_bytes_per_sec, 0),
    },
  };
}

export function summaryLine(attention, hostname) {
  const where = hostname ? ` on ${hostname}` : "";
  const count = attention.rows.length;
  if (count === 1) return `1 thing needs attention${where}`;
  if (count > 1) return `${count} things need attention${where}`;
  if (attention.clear) return `Nothing needs attention${where}`;
  if (attention.gaps.length === 0) return `No checks are running${where}`;
  return `Some checks are unavailable${where}`;
}

const HEALTH_TONE = { healthy: "positive", warning: "warning", critical: "negative" };

export function healthTone(health) {
  return HEALTH_TONE[String(health).toLowerCase()] ?? "neutral";
}

export function secondsSince(since) {
  if (!since) return null;
  const ms = since.secs_since_epoch * 1000 + Math.floor((since.nanos_since_epoch ?? 0) / 1e6);
  return Math.max(0, Math.floor((Date.now() - ms) / 1000));
}

export function eventLabel(event) {
  const name = event.event.split(".").pop().replaceAll("_", " ");
  const subject = event.data?.name ?? event.data?.unit_name ?? event.data?.mount_point ?? null;
  return subject ? `${subject}: ${name}` : name;
}
