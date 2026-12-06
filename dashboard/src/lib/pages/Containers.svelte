<script>
  import DataTable from "../ui/DataTable.svelte";
  import SidePanel from "../ui/SidePanel.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import BlockError from "../ui/BlockError.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import { formatBytes } from "../utils/format.js";
  import { containerCommand } from "../data/commands.js";
  import { canCommand, store } from "../data/store.svelte.js";
  import { filterByQuery, findItem, limitRows, sortContainers } from "../data/workloads.js";

  let { query, item, onselect, onclose } = $props();

  const statusLabel = (s) => (typeof s === "string" ? s : (s?.unknown ?? "unknown"));
  const healthLabel = (h) => (h === "none" || h == null ? "" : h);
  const pctText = (v) => (v == null ? "—" : `${v.toFixed(1)}%`);

  const columns = [
    { key: "name", label: "Name", grow: true, phone: "title", value: (c) => c.name },
    { key: "image", label: "Image", phone: "meta", value: (c) => c.image },
    { key: "status", label: "Status", phone: "meta", value: (c) => statusLabel(c.status) },
    { key: "health", label: "Health", phone: "meta", value: (c) => healthLabel(c.health) },
    { key: "cpu", label: "CPU", numeric: true, phone: "meta", value: (c) => (c.stats ? pctText(c.stats.cpu_percent) : "—") },
    { key: "memory", label: "Memory", numeric: true, phone: "value", value: (c) => (c.stats ? formatBytes(c.stats.memory_bytes) : "—") },
  ];

  let source = $derived(store.containers);
  let all = $derived(source.data ?? []);
  let shown = $derived(limitRows(filterByQuery(sortContainers(all), query, ["name", "image"])));
  let selected = $derived(item === null ? null : findItem(all, "name", item));

  let allowed = $derived(canCommand("allow_docker_commands"));
  let signInNeeded = $derived(Boolean(store.info?.allow_docker_commands && !store.token));

  let pending = $state(false);
  let actionError = $state(null);

  $effect(() => {
    item;
    actionError = null;
  });

  function actionsFor(c) {
    const status = statusLabel(c.status);
    if (status === "running") return ["stop", "restart", "pause", "kill"];
    if (status === "paused") return ["unpause"];
    if (status === "exited" || status === "dead" || status === "created") return ["start"];
    return [];
  }

  const LABEL = { start: "Start", stop: "Stop", restart: "Restart", pause: "Pause", unpause: "Unpause", kill: "Kill" };

  async function run(action, c) {
    if (action === "kill" && !confirm(`Kill container ${c.name}?`)) return;
    pending = true;
    actionError = null;
    try {
      await containerCommand(action, c.id);
      await source.refresh();
    } catch (e) {
      actionError = e.message;
    } finally {
      pending = false;
    }
  }
</script>

{#snippet cell(c, col)}
  {#if col.key === "status"}
    {@const s = statusLabel(c.status)}
    <span class:dim={s !== "running"}>{s}</span>
  {:else if col.key === "health"}
    {#if c.health === "unhealthy"}
      <StatusPill tone="negative" label="unhealthy" />
    {:else if healthLabel(c.health)}
      <span class="dim">{healthLabel(c.health)}</span>
    {:else}
      <span class="dim">—</span>
    {/if}
  {:else if col.key === "image"}
    <span class="dim">{c.image}</span>
  {:else}
    {col.value(c)}
  {/if}
{/snippet}

{#if source.paused}
  <p class="notice">Docker monitoring is paused, so this list may be out of date. <a href="#settings">Open settings</a></p>
{/if}
{#if source.error}
  <BlockError what="containers" lastOkAt={source.lastOkAt} onretry={source.refresh} />
{/if}

{#if source.data}
  <DataTable
    label="Containers"
    {columns}
    rows={shown.rows}
    total={shown.total}
    rowKey={(c) => c.name}
    selectedKey={item}
    {onselect}
    {cell}
    emptyText={query ? "No containers match your search." : "No containers found."}
  />
{:else if !source.error}
  {#each [0, 1, 2, 3] as i (i)}
    <div class="skeleton"><Placeholder height="14px" /></div>
  {/each}
{/if}

{#if item !== null && source.data}
  <SidePanel title={selected?.name ?? item} {onclose}>
    {#snippet subtitle()}
      {#if selected}<span class="dim">{statusLabel(selected.status)}</span>{/if}
    {/snippet}

    {#if !selected}
      <p class="dim">No longer reported.</p>
    {:else}
      <div class="kv"><span>ID</span><span class="num">{selected.short_id}</span></div>
      <div class="kv"><span>Image</span><span>{selected.image}</span></div>
      <div class="kv"><span>Health</span><span>{healthLabel(selected.health) || "—"}</span></div>
      {#if selected.stats}
        {@const st = selected.stats}
        <div class="kv"><span>CPU</span><span class="num">{pctText(st.cpu_percent)}</span></div>
        <div class="kv">
          <span>Memory</span>
          <span class="num">{formatBytes(st.memory_bytes)}{st.memory_percent != null ? ` (${pctText(st.memory_percent * 100)})` : ""}</span>
        </div>
        <div class="kv"><span>Memory limit</span><span class="num">{st.memory_limit_bytes ? formatBytes(st.memory_limit_bytes) : "None"}</span></div>
        <div class="kv"><span>Network in</span><span class="num">{formatBytes(st.net_rx_bytes)}</span></div>
        <div class="kv"><span>Network out</span><span class="num">{formatBytes(st.net_tx_bytes)}</span></div>
        <div class="kv"><span>Disk read</span><span class="num">{formatBytes(st.block_read_bytes)}</span></div>
        <div class="kv"><span>Disk write</span><span class="num">{formatBytes(st.block_write_bytes)}</span></div>
        <div class="kv"><span>PIDs</span><span class="num">{st.pid_count ?? "—"}</span></div>
      {:else}
        <p class="dim gap">No stats available.</p>
      {/if}

      {#if allowed}
        <div class="actions">
          {#each actionsFor(selected) as action (action)}
            <button
              class="btn"
              class:btn-danger={action === "kill"}
              type="button"
              disabled={pending}
              onclick={() => run(action, selected)}
            >
              {LABEL[action]}
            </button>
          {/each}
        </div>
        {#if actionError}<p class="action-error" role="alert">{actionError}</p>{/if}
      {:else if signInNeeded}
        <p class="dim gap"><a class="link" href="#settings">Sign in</a> to use Docker commands.</p>
      {/if}
    {/if}
  </SidePanel>
{/if}

<style>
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
</style>
