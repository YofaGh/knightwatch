<script>
  import { onMount } from "svelte";
  import DataTable from "../ui/DataTable.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import Icon from "../ui/Icon.svelte";
  import ProcessDetail from "./ProcessDetail.svelte";
  import TopProcesses from "./TopProcesses.svelte";
  import { processColumns, SIGNALS } from "./processColumns.js";
  import { canCommand, getJson, store } from "../data/store.svelte.js";
  import { trackProcess } from "../data/commands.js";
  import { filterByQuery, findItem, limitRows, processStateLabel, treeRows } from "../data/workloads.js";

  let { query, item, onselect, onclose } = $props();

  let source = $derived(store.trees);
  let hasTracked = $derived(source.enabled);
  let hasTop = $derived(Boolean(store.info?.top_processes));

  // Opening a link to a process always shows the tracked list, where Overview points.
  let view = $state("tracked");
  let activeView = $derived(hasTracked && (view === "tracked" || !hasTop) ? "tracked" : "top");

  let expanded = $state(new Set());
  let signals = $state(SIGNALS);

  let trackedPids = $derived(new Set((source.data ?? []).map((t) => t.root_pid)));
  let rows = $derived(treeRows(source.data ?? [], expanded));
  // Search and links also need to reach children of collapsed trees.
  let allRows = $derived(treeRows(source.data ?? [], new Set((source.data ?? []).map((t) => t.root_pid))));
  let shown = $derived(limitRows(query ? filterByQuery(allRows, query, ["name", "pid"]) : rows));
  let selected = $derived(item === null ? null : findItem(allRows, "key", item));

  // A link to a process that isn't tracked came from the Top list.
  let checkedLink = false;
  $effect(() => {
    if (checkedLink || item === null || !source.data) return;
    checkedLink = true;
    if (!selected && hasTop) view = "top";
  });

  // Top only lists the busiest processes, so any other PID is tracked by number.
  let canTrack = $derived(canCommand("allow_process_commands"));
  let trackPid = $state(null);
  let tracking = $state(false);
  let trackError = $state(null);

  async function trackByPid(e) {
    e.preventDefault();
    tracking = true;
    trackError = null;
    try {
      await trackProcess(trackPid);
      trackPid = null;
      await source.refresh();
    } catch (err) {
      trackError = err.message;
    } finally {
      tracking = false;
    }
  }

  function setView(next) {
    if (item !== null) onclose();
    view = next;
  }

  function toggle(row, e) {
    e.stopPropagation();
    const next = new Set(expanded);
    if (next.has(row.pid)) next.delete(row.pid);
    else next.add(row.pid);
    expanded = next;
  }

  onMount(async () => {
    try {
      const supported = await getJson("/api/supported-signals");
      const known = SIGNALS.filter((s) => supported.includes(s.value));
      if (known.length > 0) signals = known;
    } catch {
      // Keep the full list: the server rejects anything it doesn't support.
    }
  });
</script>

{#snippet cell(r, col)}
  {#if col.key === "name"}
    <span class="name" style:padding-left="{r.depth * 22}px">
      {#if r.hasChildren}
        <button
          class="toggle"
          type="button"
          aria-expanded={r.expanded}
          aria-label="{r.expanded ? 'Hide' : 'Show'} children of {r.name}"
          onclick={(e) => toggle(r, e)}
        >
          <Icon name={r.expanded ? "chevronDown" : "chevronRight"} size={14} />
        </button>
      {:else}
        <span class="toggle-space"></span>
      {/if}
      <span class="truncate">{r.name}</span>
    </span>
  {:else if col.key === "pid"}
    {r.pid}
  {:else if col.key === "state"}
    {@const label = r.proc ? processStateLabel(r.state) : "exited"}
    <span class:dim={label !== "running"} class:bad={r.isRoot && (label === "gone" || label === "exited")}>{label}</span>
  {:else}
    {col.value(r)}
  {/if}
{/snippet}

{#if hasTracked && hasTop}
  <div class="switcher views" role="group" aria-label="Process list">
    <button type="button" class:on={activeView === "tracked"} aria-pressed={activeView === "tracked"} onclick={() => setView("tracked")}>Tracked</button>
    <button type="button" class:on={activeView === "top"} aria-pressed={activeView === "top"} onclick={() => setView("top")}>Top</button>
  </div>
{/if}

{#if activeView === "top"}
  <TopProcesses {query} {item} {signals} {trackedPids} {onselect} {onclose} />
{:else}
  <div class="tools">
    <button class="btn" type="button" onclick={() => source.refresh()}>
      <Icon name="refresh" size={14} /> Refresh
    </button>
    {#if canTrack}
      <form class="track" onsubmit={trackByPid}>
        <label class="dim" for="track-pid">PID</label>
        <input id="track-pid" class="input pid" type="number" min="1" step="1" required bind:value={trackPid} />
        <button class="btn" type="submit" disabled={tracking}>Track</button>
      </form>
    {/if}
  </div>
  {#if trackError}<p class="bad" role="alert">{trackError}</p>{/if}

  {#if source.paused}
    <p class="notice">Process monitoring is paused, so this list may be out of date. <a href="#settings">Open settings</a></p>
  {/if}
  {#if source.error}
    <BlockError what="tracked processes" lastOkAt={source.lastOkAt} onretry={source.refresh} />
  {/if}

  {#if source.data}
    <DataTable
      label="Tracked processes"
      columns={processColumns}
      rows={shown.rows}
      total={shown.total}
      rowKey={(r) => r.key}
      selectedKey={item}
      {onselect}
      {cell}
      emptyText={query ? "No processes match your search." : "No processes are being tracked."}
    />
  {:else if !source.error}
    {#each [0, 1, 2] as i (i)}
      <div class="skeleton"><Placeholder height="14px" /></div>
    {/each}
  {/if}

  {#if item !== null && source.data}
    <ProcessDetail
      {item}
      row={selected}
      tracked={trackedPids.has(Number(item))}
      {signals}
      {onclose}
      onrefresh={() => source.refresh()}
    />
  {/if}
{/if}

<style>
  .views {
    margin-bottom: 8px;
  }

  .tools {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    margin-bottom: 10px;
  }

  .track {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .pid {
    width: 96px;
  }

  .name {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }

  .toggle,
  .toggle-space {
    flex: none;
    width: 22px;
    height: 22px;
  }

  .toggle {
    display: grid;
    place-items: center;
    background: none;
    border: 0;
    border-radius: 4px;
    color: var(--muted);
    cursor: pointer;
  }

  .toggle:hover {
    color: var(--text);
    background: var(--raised);
  }

  .bad {
    color: var(--negative);
  }

  .notice {
    color: var(--warning);
    margin-bottom: 10px;
  }

  .notice a {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .skeleton {
    padding: 14px 10px;
    border-top: 1px solid var(--rule);
  }

  @media (max-width: 640px) {
    .toggle {
      width: 44px;
      height: 44px;
      margin: -11px 0 -11px -11px;
    }

    .toggle-space {
      width: 0;
    }
  }
</style>
