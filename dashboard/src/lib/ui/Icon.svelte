<script>
  let { name, size = 16 } = $props();

  const PATHS = {
    overview: '<rect x="2" y="2" width="5" height="5"/><rect x="9" y="2" width="5" height="5"/><rect x="2" y="9" width="5" height="5"/><rect x="9" y="9" width="5" height="5"/>',
    machine: '<rect x="4" y="4" width="8" height="8"/><path d="M6 1.500v2.500M10 1.500v2.500M6 12v2.500M10 12v2.500M1.500 6h2.500M1.500 10h2.500M12 6h2.500M12 10h2.500"/>',
    workloads: '<path d="M2 4h12M2 8h12M2 12h12"/>',
    screens: '<rect x="2" y="3" width="12" height="8"/><path d="M6 14h4"/>',
    events: '<circle cx="8" cy="8" r="6"/><path d="M8 5v3l2 2"/>',
    settings: '<path d="M3 5h6M12 5h1M3 11h1M7 11h6"/><circle cx="10.500" cy="5" r="1.500"/><circle cx="5.500" cy="11" r="1.500"/>',
    collapse: '<path d="M10 3L5 8l5 5"/>',
    expand: '<path d="M6 3l5 5-5 5"/>',
    close: '<path d="M4 4l8 8M12 4l-8 8"/>',
    chevronRight: '<path d="M6 4l4 4-4 4"/>',
    chevronDown: '<path d="M4 6l4 4 4-4"/>',
    refresh: '<path d="M13 8a5 5 0 1 1-1.500-3.500M13 2v3h-3"/>',
  };
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {@html PATHS[name] ?? ""}
</svg>

<style>
  .icon {
    flex: none;
  }
</style>
