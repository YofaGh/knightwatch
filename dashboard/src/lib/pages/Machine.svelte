<script>
  import Panel from "../ui/Panel.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import { formatBytes, formatTime } from "../utils/format.js";
  import { store } from "../data/store.svelte.js";
  import { healthTone } from "../data/overview.js";

  let snap = $derived(store.system.data);
  let alarms = $derived(store.alarms.data);
  let activeNets = $derived(
    (snap?.networks ?? []).filter((n) => n.rx_total_bytes > 0 || n.tx_total_bytes > 0),
  );
  let thermals = $derived((snap?.temperatures ?? []).filter((t) => t.temperature_celsius != null));

  const diskAlarm = (mount) => (alarms?.disks ?? []).some(([m, s]) => m === mount && s.active);
  const pct = (v) => Math.min(100, v);
</script>

{#snippet usage(label, percent, bad)}
  <div class="kv"><span>{label}</span><span class="num">{percent.toFixed(1)}%</span></div>
  <div class="track gauge" class:bad><i style:width="{pct(percent)}%"></i></div>
{/snippet}

{#snippet kv(label, value)}
  <div class="kv"><span>{label}</span><span class="num">{value ?? "—"}</span></div>
{/snippet}

<div class="page">
  <h1 class="page-title">Machine</h1>
  <p class="page-line">
    {#if snap}
      {snap.host.os_name ?? "Unknown OS"}, up {formatTime(snap.host.uptime_secs)}
    {:else}&nbsp;{/if}
  </p>

  {#if store.system.paused}
    <p class="notice">System monitoring is paused, so these figures may be out of date. <a href="#settings">Open settings</a></p>
  {/if}
  {#if store.system.error}
    <BlockError what="machine details" lastOkAt={store.system.lastOkAt} onretry={store.system.refresh} />
  {/if}

  {#if snap}
    <div class="sections">
      <div class="section">
        <Panel title="Host">
          {#snippet meta()}<StatusPill tone={healthTone(snap.health)} label={String(snap.health).toLowerCase()} />{/snippet}
          {@render kv("Hostname", snap.host.hostname)}
          {@render kv("OS", snap.host.os_name)}
          {@render kv("Kernel", snap.host.kernel_version)}
          {@render kv("Architecture", snap.host.cpu_arch)}
          {@render kv("Uptime", formatTime(snap.host.uptime_secs))}
          {@render kv("Processes", snap.host.process_count)}
        </Panel>
      </div>

      <div class="section">
        <Panel title="CPU">
          {@render usage(snap.cpu.brand, snap.cpu.usage_percent, alarms?.cpu?.active)}
          {@render kv("Cores", snap.cpu.physical_core_count ?? snap.cpu.cores.length)}
          {@render kv("Frequency", `${snap.cpu.frequency_mhz} MHz`)}
          {#if snap.cpu.load_avg}
            {@render kv("Load, 1 min", snap.cpu.load_avg.one.toFixed(2))}
            {@render kv("Load, 5 min", snap.cpu.load_avg.five.toFixed(2))}
          {/if}
          <div class="cores" role="img" aria-label="Usage per core">
            {#each snap.cpu.cores as core}
              <span title="{core.name}: {core.usage_percent.toFixed(1)}%"><i style:height="{pct(core.usage_percent)}%"></i></span>
            {/each}
          </div>
        </Panel>
      </div>

      <div class="section">
        <Panel title="Memory">
          {@render usage("RAM", snap.memory.used_percent, alarms?.memory?.active)}
          {#if snap.memory.swap_used_percent != null}
            {@render usage("Swap", snap.memory.swap_used_percent, false)}
          {/if}
          {@render kv("Total", formatBytes(snap.memory.total_bytes))}
          {@render kv("Used", formatBytes(snap.memory.used_bytes))}
          {@render kv("Free", formatBytes(snap.memory.free_bytes))}
          {@render kv("Available", formatBytes(snap.memory.available_bytes))}
          {#if snap.memory.swap_total_bytes > 0}
            {@render kv("Swap total", formatBytes(snap.memory.swap_total_bytes))}
            {@render kv("Swap used", formatBytes(snap.memory.swap_used_bytes))}
          {/if}
        </Panel>
      </div>

      <div class="section">
        <Panel title="Disks">
          {#each snap.disks as d}
            <div class="item">
              {@render usage(d.mount_point, d.used_percent, diskAlarm(d.mount_point))}
              <p class="sub" title={d.name}>
                {d.file_system} · {d.kind}{d.is_removable ? " · removable" : ""}
              </p>
              <p class="sub num">
                {formatBytes(d.used_bytes)} used, {formatBytes(d.available_bytes)} free of {formatBytes(d.total_bytes)}
              </p>
            </div>
          {:else}
            <p class="dim">No disks reported.</p>
          {/each}
        </Panel>
      </div>

      <div class="section">
        <Panel title="Network">
          {#each activeNets as n}
            <div class="item">
              <div class="kv"><span>{n.interface}</span><span class="num">↓ {formatBytes(n.rx_bytes_per_sec)}/s ↑ {formatBytes(n.tx_bytes_per_sec)}/s</span></div>
              <p class="sub num">{formatBytes(n.rx_total_bytes)} received, {formatBytes(n.tx_total_bytes)} sent</p>
            </div>
          {:else}
            <p class="dim">No active interfaces.</p>
          {/each}
        </Panel>
      </div>

      {#if snap.gpus?.length > 0}
        <div class="section">
          <Panel title="GPU">
            {#each snap.gpus as g}
              <div class="item">
                {#if g.usage_percent != null}
                  {@render usage(g.name, g.usage_percent, false)}
                {:else}
                  <p>{g.name}</p>
                {/if}
                {#if g.vram_used_bytes != null}
                  {@render kv("VRAM", `${formatBytes(g.vram_used_bytes)} of ${formatBytes(g.vram_total_bytes)}`)}
                {/if}
                {#if g.temperature_celsius != null}
                  {@render kv("Temperature", `${g.temperature_celsius.toFixed(0)} °C`)}
                {/if}
                {#if g.power_draw_watts != null}
                  {@render kv("Power", `${g.power_draw_watts.toFixed(0)} W`)}
                {/if}
                {#if g.fan_speed_percent?.length > 0}
                  {@render kv(g.fan_speed_percent.length > 1 ? "Fans" : "Fan", g.fan_speed_percent.map((f) => `${f.toFixed(0)}%`).join(", "))}
                {/if}
              </div>
            {/each}
          </Panel>
        </div>
      {/if}

      {#if snap.battery}
        <div class="section">
          <Panel title="Battery">
            {@render usage("Charge", snap.battery.charge_percent, alarms?.battery_low?.active)}
            {@render kv("State", snap.battery.state)}
            {#if snap.battery.time_to_empty_secs != null}
              {@render kv("Empty in", formatTime(snap.battery.time_to_empty_secs))}
            {/if}
            {#if snap.battery.time_to_full_secs != null}
              {@render kv("Full in", formatTime(snap.battery.time_to_full_secs))}
            {/if}
            {#if snap.battery.power_draw_watts != null}
              {@render kv("Draw", `${snap.battery.power_draw_watts.toFixed(1)} W`)}
            {/if}
            {#if snap.battery.health_percent != null}
              {@render kv("Health", `${snap.battery.health_percent.toFixed(0)}%`)}
            {/if}
            {#if snap.battery.cycle_count != null}
              {@render kv("Cycles", snap.battery.cycle_count)}
            {/if}
          </Panel>
        </div>
      {/if}

      {#if thermals.length > 0}
        <div class="section">
          <Panel title="Thermals">
            {#each thermals as t}
              {@const hot = t.temperature_critical_celsius != null && t.temperature_celsius >= t.temperature_critical_celsius}
              <div class="kv">
                <span class="thermal truncate" title={t.label}>{t.label}</span>
                <span class="num" class:hot>
                  {t.temperature_celsius.toFixed(0)} °C{#if t.temperature_critical_celsius != null}<span class="dim"> / {t.temperature_critical_celsius.toFixed(0)} °C</span>{/if}
                </span>
              </div>
            {/each}
          </Panel>
        </div>
      {/if}
    </div>
  {:else if !store.system.error}
    <div class="sections">
      {#each [0, 1, 2, 3] as i (i)}
        <div class="section">
          <Panel>
            <Placeholder width="80px" />
            <div class="gap"></div>
            <Placeholder height="60px" />
          </Panel>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .sections {
    columns: 2;
    column-gap: var(--gap);
  }

  .section {
    break-inside: avoid;
    margin-bottom: var(--gap);
  }

  .gauge {
    margin: 2px 0 8px;
  }

  .item {
    padding: 6px 0;
    border-top: 1px solid var(--rule);
  }

  .item:first-of-type {
    border-top: 0;
    padding-top: 0;
  }

  .sub {
    color: var(--muted);
    font-size: 12px;
  }

  .cores {
    display: flex;
    align-items: stretch;
    gap: 3px;
    height: 32px;
    margin-top: 10px;
  }

  .cores span {
    flex: 1;
    display: flex;
    align-items: flex-end;
    background: #1f1f23;
  }

  .cores i {
    display: block;
    width: 100%;
    min-height: 2px;
    background: var(--accent);
  }

  .thermal {
    flex: 0 1 auto !important;
  }

  .hot {
    color: var(--negative);
  }

  .notice {
    color: var(--warning);
    margin-bottom: 12px;
  }

  .notice a {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .gap {
    height: 10px;
  }

  @media (max-width: 900px) {
    .sections {
      columns: 1;
    }
  }
</style>
