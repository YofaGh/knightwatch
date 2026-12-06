<script>
  import DataTable from "../ui/DataTable.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import ProcessDetail from "./ProcessDetail.svelte";
  import { processColumns } from "./processColumns.js";
  import { getJson, store, usePagePoller } from "../data/store.svelte.js";
  import { filterByQuery, findItem, limitRows, processStateLabel } from "../data/workloads.js";

  let { query, item, signals, trackedPids, onselect, onclose } = $props();

  let sort = $state("cpu");
  let limit = $state(5);
  let maxLimit = $derived(store.info?.limit_processes ?? 50);

  const source = usePagePoller(
    () => getJson(`/api/top-processes?sort=${sort}&limit=${Math.min(limit, maxLimit)}`),
    "process",
  );

  let rows = $derived(
    (source.data ?? []).map((proc) => ({
      key: String(proc.pid),
      depth: 0,
      pid: proc.pid,
      name: proc.name,
      state: proc.state,
      cpu_usage: proc.cpu_usage,
      memory_bytes: proc.memory_bytes,
      isRoot: true,
      proc,
    })),
  );
  let shown = $derived(limitRows(filterByQuery(rows, query, ["name", "pid"])));
  let selected = $derived(item === null ? null : findItem(rows, "key", item));

  // A process can drop out of the top list while still running, so keep its panel.
  let lastSeen = $state(null);
  $effect(() => {
    if (selected) lastSeen = selected;
  });
  let panelRow = $derived(selected ?? (lastSeen?.key === item ? lastSeen : null));
</script>

{#snippet cell(r, col)}
  {#if col.key === "pid"}
    {r.pid}
  {:else if col.key === "state"}
    <span class="dim">{processStateLabel(r.state)}</span>
  {:else}
    {col.value(r)}
  {/if}
{/snippet}

<div class="filters">
  <label>
    <span class="dim">Sort by</span>
    <select class="input" bind:value={sort} onchange={() => source.refresh()}>
      <option value="cpu">CPU</option>
      <option value="memory">Memory</option>
      <option value="disk">Disk</option>
    </select>
  </label>
  <label>
    <span class="dim">Show</span>
    <input
      class="input limit"
      type="number"
      min="1"
      max={maxLimit}
      bind:value={limit}
      onchange={() => source.refresh()}
    />
  </label>
</div>

{#if store.polls.process.paused}
  <p class="notice">Process monitoring is paused, so this list may be out of date. <a href="#settings">Open settings</a></p>
{/if}
{#if source.error}
  <BlockError what="top processes" lastOkAt={source.lastOkAt} onretry={source.refresh} />
{/if}

{#if source.data}
  <DataTable
    label="Top processes"
    columns={processColumns}
    rows={shown.rows}
    total={shown.total}
    rowKey={(r) => r.key}
    selectedKey={item}
    {onselect}
    {cell}
    emptyText={query ? "No processes match your search." : "No processes reported."}
  />
{:else if !source.error}
  {#each [0, 1, 2] as i (i)}
    <div class="skeleton"><Placeholder height="14px" /></div>
  {/each}
{/if}

{#if item !== null && source.data}
  <ProcessDetail
    {item}
    row={panelRow}
    note={panelRow && !selected ? "No longer in the top list. These figures may be out of date." : null}
    tracked={trackedPids.has(Number(item))}
    {signals}
    {onclose}
    onrefresh={async () => {
      await source.refresh();
      await store.trees.refresh();
    }}
  />
{/if}

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 16px;
    margin-bottom: 12px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .limit {
    width: 72px;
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
</style>
