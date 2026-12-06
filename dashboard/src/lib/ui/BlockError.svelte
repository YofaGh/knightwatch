<script>
  let { what, lastOkAt = null, onretry = null } = $props();

  let last = $derived(
    lastOkAt
      ? ` Last updated ${new Date(lastOkAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}.`
      : "",
  );
</script>

<p class="error" role="status">
  <span>Couldn't load {what}.{last}</span>
  {#if onretry}<button type="button" onclick={onretry}>Retry</button>{/if}
</p>

<style>
  .error {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 10px;
    padding: 8px 0;
    color: var(--muted);
  }

  button {
    background: none;
    border: 0;
    color: var(--text);
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 2px;
    min-height: 24px;
  }
</style>
