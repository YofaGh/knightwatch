<script>
  import { setPollInterval, setPollPaused } from "../data/commands.js";
  import { refreshPollStatus } from "../data/store.svelte.js";

  let { monitor, label, source, allowed } = $props();

  let draft = $state(null);
  let pending = $state(false);
  let error = $state(null);

  let value = $derived(draft ?? source.interval ?? "");

  async function run(action) {
    pending = true;
    error = null;
    try {
      await action();
      await refreshPollStatus(monitor);
      draft = null;
    } catch (e) {
      error = e.message;
    } finally {
      pending = false;
    }
  }

  function applyInterval() {
    run(() => setPollInterval(monitor, Number.parseInt(value, 10)));
  }
</script>

<div class="row">
  <div class="name">
    <span>{label}</span>
    <span class="state num" class:paused={source.paused}>
      {source.paused ? "Paused" : source.interval ? `Every ${source.interval} ms` : "—"}
    </span>
  </div>
  {#if allowed}
    <div class="controls">
      <input
        class="input interval num"
        type="number"
        min="100"
        aria-label="{label} polling interval in milliseconds"
        {value}
        oninput={(e) => (draft = e.currentTarget.value)}
      />
      <button class="btn" type="button" disabled={pending} onclick={applyInterval}>Set</button>
      <button class="btn pause" type="button" disabled={pending} onclick={() => run(() => setPollPaused(monitor, !source.paused))}>
        {source.paused ? "Resume" : "Pause"}
      </button>
    </div>
  {/if}
</div>
{#if error}<p class="error" role="alert">{label}: {error}</p>{/if}

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    min-height: var(--row);
    padding: 6px 0;
    border-top: 1px solid var(--rule);
  }

  .name {
    flex: 1 1 200px;
    display: flex;
    justify-content: space-between;
    gap: 12px;
    min-width: 0;
  }

  .state {
    color: var(--muted);
    font-size: 12px;
  }

  .state.paused {
    color: var(--warning);
  }

  .controls {
    display: flex;
    gap: 6px;
  }

  .interval {
    width: 96px;
  }

  .pause {
    width: 76px;
  }

  .error {
    color: var(--negative);
    padding-bottom: 8px;
  }
</style>
