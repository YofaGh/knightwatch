<script>
  import Panel from "../ui/Panel.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import { formatBytes, formatTime } from "../utils/format.js";
  import { containerCommand, unitCommand } from "../data/commands.js";
  import { canCommand, getJson, store, usePagePoller } from "../data/store.svelte.js";
  import { eventLabel, overviewFigures, secondsSince, summaryLine } from "../data/overview.js";
  import { newestFirst } from "../data/events.js";

  const SOURCE_KEY = { services: "failedUnits", containers: "containers", processes: "trees", alarms: "alarms" };
  const SOURCE_NAME = { services: "services", containers: "containers", processes: "tracked processes", alarms: "alarms" };
  const KIND_LABEL = { service: "Service", container: "Container", process: "Process", alarm: "Alarm" };

  const events = usePagePoller(() => getJson("/api/history?limit=5").then(newestFirst), 10000);

  let attention = $derived(store.attention);
  let hostname = $derived(store.system.data?.host?.hostname ?? null);
  let figures = $derived(overviewFigures(store.system.data));
  let alarms = $derived(store.alarms.data);
  let diskAlarm = $derived(
    figures?.disk && (alarms?.disks ?? []).some(([mount, s]) => mount === figures.disk.mount && s.active),
  );

  let pending = $state({});
  let errors = $state({});

  function canAct(row) {
    if (row.kind === "service") return canCommand("allow_systemd_commands");
    if (row.kind === "container") return canCommand("allow_docker_commands");
    return false;
  }

  async function act(row) {
    pending[row.id] = true;
    errors[row.id] = null;
    try {
      if (row.kind === "service") {
        await unitCommand(row.name, row.action);
        // systemd needs a moment before the new state shows up.
        setTimeout(() => store.failedUnits.refresh(), 800);
      } else {
        await containerCommand(row.action, row.name);
        store.containers.refresh();
      }
    } catch (e) {
      errors[row.id] = e.message;
    } finally {
      pending[row.id] = false;
    }
  }

  const clock = (ts) =>
    new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

  function gapText(gap) {
    const name = SOURCE_NAME[gap.source];
    if (gap.reason === "error") return `Couldn't check ${name}`;
    if (gap.reason === "paused") return `${name[0].toUpperCase()}${name.slice(1)} aren't being checked while monitoring is paused`;
    return `Checking ${name}`;
  }
</script>

<div class="page">
  <h1 class="page-title">Overview</h1>
  <p class="page-line">
    {#if store.loadedInfo}{summaryLine(attention, hostname)}{:else}&nbsp;{/if}
  </p>

  {#if store.system.enabled}
    <div class="strip">
      {#if figures}
        <div class="cell">
          <span class="label">CPU</span>
          <span class="figure num" class:bad={alarms?.cpu?.active}>{figures.cpu.percent.toFixed(0)}%</span>
          <div class="track" class:bad={alarms?.cpu?.active}><i style:width="{Math.min(100, figures.cpu.percent)}%"></i></div>
        </div>
        <div class="cell">
          <span class="label">Memory</span>
          <span class="figure num" class:bad={alarms?.memory?.active}>{figures.memory.percent.toFixed(0)}%</span>
          <span class="unit">{formatBytes(figures.memory.used)} of {formatBytes(figures.memory.total)}</span>
          <div class="track" class:bad={alarms?.memory?.active}><i style:width="{Math.min(100, figures.memory.percent)}%"></i></div>
        </div>
        <div class="cell">
          {#if figures.disk}
            <span class="label truncate">Disk {figures.disk.mount}</span>
            <span class="figure num" class:bad={diskAlarm}>{figures.disk.percent.toFixed(0)}%</span>
            <span class="unit">{formatBytes(figures.disk.used)} of {formatBytes(figures.disk.total)}</span>
            <div class="track" class:bad={diskAlarm}><i style:width="{Math.min(100, figures.disk.percent)}%"></i></div>
          {:else}
            <span class="label">Disk</span>
            <span class="figure dim">—</span>
          {/if}
        </div>
        <div class="cell">
          <span class="label">Network</span>
          <span class="figure num">{formatBytes(figures.network.rx)}/s</span>
          <span class="unit">down, {formatBytes(figures.network.tx)}/s up</span>
        </div>
      {:else if store.system.error}
        <div class="cell wide">
          <BlockError what="system figures" lastOkAt={store.system.lastOkAt} onretry={store.system.refresh} />
        </div>
      {:else}
        {#each [0, 1, 2, 3] as i (i)}
          <div class="cell">
            <Placeholder width="48px" height="12px" />
            <Placeholder width="64px" height="26px" />
          </div>
        {/each}
      {/if}
    </div>
    {#if figures && store.system.error}
      <BlockError what="system figures" lastOkAt={store.system.lastOkAt} onretry={store.system.refresh} />
    {/if}
    {#if store.system.paused}
      <p class="paused">System monitoring is paused, so these figures may be out of date.</p>
    {/if}
  {/if}

  <div class="columns">
    <Panel title="Needs attention">
      {#each attention.rows as row (row.id)}
        <div class="row">
          <div class="ident">
            <span class="truncate" title={row.name}>{row.name}</span>
            <span class="kind">{KIND_LABEL[row.kind]}</span>
          </div>
          <span class="why">
            {row.reason}{#if secondsSince(row.since) !== null}, for {formatTime(secondsSince(row.since))}{/if}
          </span>
          {#if row.action && canAct(row)}
            <button class="btn act" type="button" disabled={pending[row.id]} onclick={() => act(row)}>
              {row.action === "start" ? "Start" : "Restart"}
            </button>
          {:else}
            <a class="btn act" href={row.href}>View</a>
          {/if}
        </div>
        {#if errors[row.id]}<p class="row-error">{errors[row.id]}</p>{/if}
      {/each}

      {#each attention.gaps as gap (gap.source)}
        <div class="row gap">
          <span class="grow">{gapText(gap)}</span>
          {#if gap.reason === "error"}
            <button class="btn act" type="button" onclick={() => store[SOURCE_KEY[gap.source]].refresh()}>Retry</button>
          {:else if gap.reason === "paused"}
            <a class="btn act" href="#settings">Settings</a>
          {/if}
        </div>
      {/each}

      {#if attention.clear}
        <p class="empty">Nothing needs attention.</p>
      {:else if store.loadedInfo && attention.rows.length === 0 && attention.gaps.length === 0}
        <p class="empty">No checks are running.</p>
      {/if}
    </Panel>

    <Panel title="Recent events">
      {#snippet meta()}<a class="link" href="#events">View all</a>{/snippet}
      {#if events.error && !events.data}
        <BlockError what="events" lastOkAt={events.lastOkAt} onretry={events.refresh} />
      {:else if !events.data}
        {#each [0, 1, 2] as i (i)}
          <div class="row"><Placeholder height="14px" /></div>
        {/each}
      {:else if events.data.length === 0}
        <p class="empty">No events recorded yet.</p>
      {:else}
        {#each events.data as ev, i (i)}
          <div class="row event">
            <time class="num dim">{clock(ev.timestamp)}</time>
            <span class="truncate" title={eventLabel(ev)}>{eventLabel(ev)}</span>
          </div>
        {/each}
      {/if}
    </Panel>
  </div>
</div>

<style>
  .strip {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    margin-bottom: var(--gap);
  }

  .cell {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 8px;
    padding: 14px 18px;
    border-left: 1px solid var(--border);
    min-width: 0;
  }

  .cell:first-child {
    border-left: 0;
  }

  .cell.wide {
    grid-column: 1 / -1;
  }

  .label {
    flex: 0 0 100%;
    color: var(--muted);
    font-size: 12px;
  }

  .figure {
    font-size: 22px;
    line-height: 1.25;
  }

  .figure.bad {
    color: var(--negative);
  }

  .unit {
    color: var(--muted);
    font-size: 12px;
  }

  .cell .track {
    flex: 0 0 100%;
    margin-top: 7px;
  }

  .paused {
    color: var(--warning);
    margin: calc(var(--gap) * -0.5) 0 var(--gap);
  }

  .columns {
    display: grid;
    grid-template-columns: 3fr 2fr;
    gap: var(--gap);
    align-items: start;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 46px;
    padding: 6px 0;
    border-top: 1px solid var(--rule);
  }

  .row:first-of-type {
    border-top: 0;
  }

  .ident {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .kind {
    color: var(--muted);
    font-size: 12px;
  }

  .why {
    color: var(--negative);
    flex: 0 1 auto;
    text-align: right;
  }

  .act {
    flex: none;
    width: 84px;
    padding-inline: 8px;
  }

  .grow {
    flex: 1;
    color: var(--muted);
  }

  .row-error {
    color: var(--negative);
    padding-bottom: 8px;
  }

  .event {
    min-height: 36px;
  }

  .event time {
    flex: none;
    font-size: 12px;
  }

  .empty {
    color: var(--muted);
    padding: 8px 0;
  }

  .link {
    color: var(--text);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  @media (max-width: 900px) {
    .columns {
      grid-template-columns: 1fr;
    }
  }

  @media (max-width: 640px) {
    .strip {
      grid-template-columns: 1fr 1fr;
    }

    .cell:nth-child(odd) {
      border-left: 0;
    }

    .cell:nth-child(n + 3) {
      border-top: 1px solid var(--border);
    }

    .row {
      flex-wrap: wrap;
    }

    .ident {
      flex: 1 1 60%;
    }

    .why {
      order: 3;
      flex: 1 1 100%;
      text-align: left;
    }

    .event {
      flex-wrap: nowrap;
    }
  }
</style>
