<script>
  import SidePanel from "../ui/SidePanel.svelte";
  import { formatBytes } from "../utils/format.js";
  import { killProcess, killTree, trackProcess, untrackProcess } from "../data/commands.js";
  import { canCommand, store } from "../data/store.svelte.js";
  import { processStateLabel } from "../data/workloads.js";

  let { item, row, note = null, tracked, signals, onclose, onrefresh } = $props();

  let proc = $derived(row?.proc ?? null);
  let allowed = $derived(canCommand("allow_process_commands"));
  let signInNeeded = $derived(Boolean(store.info?.allow_process_commands && !store.token));
  let alive = $derived(Boolean(proc) && proc.state !== "Gone");

  let signal = $state("");
  let pending = $state(false);
  let actionError = $state(null);

  $effect(() => {
    item;
    actionError = null;
    signal = "";
  });

  async function run(action) {
    pending = true;
    actionError = null;
    try {
      await action();
      await onrefresh();
    } catch (e) {
      actionError = e.message;
    } finally {
      pending = false;
    }
  }

  function kill(sig) {
    if (!confirm(`Send ${sig.label} to PID ${row.pid} (${row.name})?`)) return;
    run(() => killProcess(row.pid, sig.value));
  }

  function killWholeTree() {
    if (!confirm(`Kill entire process tree rooted at PID ${row.pid} (${row.name})?`)) return;
    run(() => killTree(row.pid));
  }

  function sendChosen() {
    const sig = signals.find((s) => s.value === signal);
    if (sig) kill(sig);
  }

  let defaultKill = $derived(signals.find((s) => s.value === "kill") ?? signals[0]);
</script>

<SidePanel title={row?.name ?? `PID ${item}`} {onclose}>
  {#snippet subtitle()}
    {#if row}<span class="dim">PID {row.pid}, {proc ? processStateLabel(proc.state) : "exited"}</span>{/if}
  {/snippet}

  {#if !row}
    <p class="dim">No longer reported.</p>
  {:else}
    {#if note}<p class="note">{note}</p>{/if}
    {#if proc}
      <div class="kv"><span>CPU</span><span class="num">{proc.cpu_usage.toFixed(1)}%</span></div>
      <div class="kv"><span>Memory</span><span class="num">{formatBytes(proc.memory_bytes)}</span></div>
      <div class="kv"><span>Disk</span><span class="num">{formatBytes(proc.disk_usage)}</span></div>
      {#if proc.cwd != null}
        <div class="kv"><span>Working directory</span><span>{proc.cwd}</span></div>
      {/if}
      {#if proc.io_stats != null}
        <div class="kv"><span>Read</span><span class="num">{formatBytes(proc.io_stats.read_bytes)}</span></div>
        <div class="kv"><span>Written</span><span class="num">{formatBytes(proc.io_stats.write_bytes)}</span></div>
      {/if}
      {#if proc.cmdline?.length > 0}
        <h3>Command line</h3>
        <code class="cmdline">{proc.cmdline.join(" ")}</code>
      {/if}
      {#if proc.open_files?.length > 0}
        <h3>Open files <span class="dim num">{proc.open_files.length}</span></h3>
        <ul class="files">
          {#each proc.open_files as f (f.fd)}
            <li>
              <span class="num dim">{f.fd}</span>
              <span class="dim">{f.fd_type}</span>
              <span class="target">{f.target}</span>
            </li>
          {/each}
        </ul>
      {/if}
    {:else}
      <p class="dim">This tracked process has exited.</p>
    {/if}

    {#if allowed}
      <div class="actions">
        {#if alive && defaultKill}
          <button class="btn btn-danger" type="button" disabled={pending} onclick={() => kill(defaultKill)}>Kill</button>
          {#if row.isRoot}
            <button class="btn btn-danger" type="button" disabled={pending} onclick={killWholeTree}>Kill tree</button>
          {/if}
        {/if}
        {#if tracked}
          <button class="btn" type="button" disabled={pending} onclick={() => run(() => untrackProcess(row.pid))}>Untrack</button>
        {:else}
          <button class="btn" type="button" disabled={pending} onclick={() => run(() => trackProcess(row.pid))}>Track</button>
        {/if}
      </div>
      {#if alive && signals.length > 1}
        <div class="signal">
          <label class="signal-label" for="process-signal">Signal</label>
          <select id="process-signal" class="input" bind:value={signal}>
            <option value="">Choose a signal</option>
            {#each signals as sig (sig.value)}
              <option value={sig.value}>{sig.label}</option>
            {/each}
          </select>
          <button class="btn" type="button" disabled={pending || !signal} onclick={sendChosen}>Send</button>
        </div>
      {/if}
      {#if actionError}<p class="action-error" role="alert">{actionError}</p>{/if}
    {:else if signInNeeded}
      <p class="dim gap"><a class="link" href="#settings">Sign in</a> to use process commands.</p>
    {/if}
  {/if}
</SidePanel>

<style>
  .note {
    color: var(--warning);
    margin-bottom: 10px;
  }

  h3 {
    font-size: 13px;
    font-weight: 600;
    margin: 14px 0 6px;
  }

  .cmdline {
    display: block;
    font-family: var(--figure);
    font-size: 12px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }

  .files {
    list-style: none;
  }

  .files li {
    display: grid;
    grid-template-columns: 28px 52px minmax(0, 1fr);
    gap: 6px;
    padding: 3px 0;
    font-size: 12px;
  }

  .target {
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }

  .signal {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }

  .signal-label {
    color: var(--muted);
  }

  .signal select {
    flex: 1;
  }

  .action-error {
    color: var(--negative);
    margin-top: 10px;
  }

  .gap {
    margin-top: 12px;
  }

  .link {
    color: var(--text);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
</style>
