<script>
  import DataTable from "../ui/DataTable.svelte";
  import SidePanel from "../ui/SidePanel.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import { formatBytes, fmtDateTime } from "../utils/format.js";
  import { unitCommand } from "../data/commands.js";
  import { canCommand, getJson, store, usePagePoller } from "../data/store.svelte.js";
  import { filterUnits, findItem, limitRows, sortUnits, unitTypeLabel } from "../data/workloads.js";

  let { query, item, onselect, onclose } = $props();

  const source = usePagePoller(() => getJson("/api/systemd"), "systemd");

  let snap = $derived(source.data);
  let all = $derived(snap?.units ?? []);
  let stateFilter = $state("all");
  let typeFilter = $state("service");

  let types = $derived([...new Set(all.map((u) => unitTypeLabel(u.unit_type)))].sort());
  let shown = $derived(
    limitRows(sortUnits(filterUnits(all, { query, state: stateFilter, unitType: typeFilter }))),
  );
  let selected = $derived(item === null ? null : findItem(all, "unit_name", item));

  let allowed = $derived(canCommand("allow_systemd_commands"));
  let signInNeeded = $derived(Boolean(store.info?.allow_systemd_commands && !store.token));
  let paused = $derived(store.polls.systemd.paused);

  const columns = [
    { key: "name", label: "Unit", grow: true, phone: "title", value: (u) => u.unit_name },
    { key: "description", label: "Description", phone: "meta", value: (u) => u.description },
    { key: "state", label: "State", phone: "value", value: (u) => u.active_state },
    { key: "memory", label: "Memory", numeric: true, phone: "meta", value: (u) => (u.memory_bytes == null ? "—" : formatBytes(u.memory_bytes)) },
    { key: "restarts", label: "Restarts", numeric: true, phone: "meta", value: (u) => (u.restart_count == null ? "—" : `${u.restart_count} restarts`) },
  ];

  const ACTIONS = ["start", "stop", "restart", "reload"];
  const LABEL = { start: "Start", stop: "Stop", restart: "Restart", reload: "Reload" };

  let pending = $state(false);
  let actionError = $state(null);

  $effect(() => {
    item;
    actionError = null;
  });

  async function run(action, unit) {
    pending = true;
    actionError = null;
    try {
      await unitCommand(unit.unit_name, action);
      // systemd needs a moment before the new state shows up.
      setTimeout(() => {
        source.refresh();
        store.failedUnits.refresh();
      }, 800);
    } catch (e) {
      actionError = e.message;
    } finally {
      pending = false;
    }
  }
</script>

{#snippet cell(u, col)}
  {#if col.key === "state"}
    {#if u.active_state === "failed"}
      <StatusPill tone="negative" label="failed" />
    {:else}
      <span class:dim={u.active_state !== "active"}>{u.active_state}</span>
    {/if}
  {:else if col.key === "description"}
    <span class="dim">{u.description}</span>
  {:else if col.key === "restarts"}
    {u.restart_count ?? "—"}
  {:else}
    {col.value(u)}
  {/if}
{/snippet}

<div class="filters">
  <label>
    <span class="sr-label">State</span>
    <select class="input" bind:value={stateFilter}>
      <option value="all">All states</option>
      <option value="active">Active{snap ? ` (${snap.active_count})` : ""}</option>
      <option value="inactive">Inactive{snap ? ` (${snap.inactive_count})` : ""}</option>
      <option value="failed">Failed{snap ? ` (${snap.failed_count})` : ""}</option>
      <option value="activating">Activating</option>
      <option value="reloading">Reloading</option>
      <option value="deactivating">Deactivating</option>
      <option value="maintenance">Maintenance</option>
      <option value="refreshing">Refreshing</option>
    </select>
  </label>
  <label>
    <span class="sr-label">Unit type</span>
    <select class="input" bind:value={typeFilter}>
      <option value="all">All unit types</option>
      {#each types.includes("service") ? types : ["service", ...types] as type (type)}
        <option value={type}>{type}</option>
      {/each}
    </select>
  </label>
</div>

{#if paused}
  <p class="notice">Systemd monitoring is paused, so this list may be out of date. <a href="#settings">Open settings</a></p>
{/if}
{#if source.error}
  <BlockError what="services" lastOkAt={source.lastOkAt} onretry={source.refresh} />
{/if}

{#if snap}
  <DataTable
    label="Services"
    {columns}
    rows={shown.rows}
    total={shown.total}
    rowKey={(u) => u.unit_name}
    selectedKey={item}
    {onselect}
    {cell}
    emptyText={query || stateFilter !== "all" ? "No units match the current filter." : "No units found."}
  />
{:else if !source.error}
  {#each [0, 1, 2, 3] as i (i)}
    <div class="skeleton"><Placeholder height="14px" /></div>
  {/each}
{/if}

{#if item !== null && snap}
  <SidePanel title={selected?.unit_name ?? item} {onclose}>
    {#snippet subtitle()}
      {#if selected}<span class="dim">{selected.description || "—"}</span>{/if}
    {/snippet}

    {#if !selected}
      <p class="dim">No longer reported.</p>
    {:else}
      <div class="kv"><span>State</span><span>{selected.active_state}</span></div>
      <div class="kv"><span>Sub-state</span><span>{selected.sub_state}</span></div>
      <div class="kv"><span>Load state</span><span>{selected.load_state}</span></div>
      <div class="kv"><span>Type</span><span>{unitTypeLabel(selected.unit_type)}</span></div>
      <div class="kv"><span>Main PID</span><span class="num">{selected.main_pid ?? "—"}</span></div>
      <div class="kv"><span>Memory</span><span class="num">{selected.memory_bytes == null ? "—" : formatBytes(selected.memory_bytes)}</span></div>
      <div class="kv"><span>Restarts</span><span class="num">{selected.restart_count ?? "—"}</span></div>
      <div class="kv"><span>Since</span><span>{selected.since ? fmtDateTime(selected.since) : "—"}</span></div>
      <div class="kv"><span>Unit file</span><span>{selected.fragment_path ?? "—"}</span></div>

      {#if allowed}
        <div class="actions">
          {#each ACTIONS as action (action)}
            <button class="btn" type="button" disabled={pending} onclick={() => run(action, selected)}>
              {LABEL[action]}
            </button>
          {/each}
        </div>
        {#if actionError}<p class="action-error" role="alert">{actionError}</p>{/if}
      {:else if signInNeeded}
        <p class="dim gap"><a class="link" href="#settings">Sign in</a> to use systemd commands.</p>
      {/if}
    {/if}
  </SidePanel>
{/if}

<style>
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }

  .sr-label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .notice {
    color: var(--warning);
    margin-bottom: 10px;
  }

  .notice a,
  .link {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .link {
    color: var(--text);
  }

  .skeleton {
    padding: 14px 10px;
    border-top: 1px solid var(--rule);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }

  .action-error {
    color: var(--negative);
    margin-top: 10px;
  }

  .gap {
    margin-top: 12px;
  }

  @media (max-width: 640px) {
    label {
      flex: 1;
      min-width: 0;
    }

    select {
      width: 100%;
    }
  }
</style>
