<script>
  let { title = null, meta = null, children } = $props();
</script>

<section class="panel">
  {#if title || meta}
    <header>
      {#if title}<h2>{title}</h2>{/if}
      {#if meta}<div class="meta">{@render meta()}</div>{/if}
    </header>
  {/if}
  {@render children()}
</section>

<style>
  .panel {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 14px 18px;
    min-width: 0;
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
    margin-bottom: 8px;
  }

  h2 {
    font-size: 14px;
    font-weight: 600;
  }

  .meta {
    color: var(--muted);
    font-size: 12px;
  }
</style>
