<script>
  let { tone = "neutral", label } = $props();
</script>

<span class="pill {tone}">{label}</span>

<style>
  .pill {
    display: inline-block;
    flex: none;
    padding: 1px 8px;
    border-radius: 4px;
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
    line-height: 18px;
  }

  .negative {
    background: var(--pill-negative-bg);
    color: var(--pill-negative-ink);
  }

  .warning {
    background: var(--pill-warning-bg);
    color: var(--pill-warning-ink);
  }

  .positive {
    background: var(--pill-positive-bg);
    color: var(--pill-positive-ink);
  }

  .neutral {
    background: var(--pill-neutral-bg);
    color: var(--pill-neutral-ink);
  }
</style>
