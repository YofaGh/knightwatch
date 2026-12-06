<script>
  let { width = "100%", height = "14px" } = $props();
</script>

<span class="placeholder" style:width style:height aria-hidden="true"></span>

<style>
  .placeholder {
    display: block;
    max-width: 100%;
    background: var(--raised);
    border-radius: 3px;
  }
</style>
