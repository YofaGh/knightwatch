<script>
  import { apiFetch } from "../api.js";
  import { fmtDateTime, isoToLocalInput, localInputToIso } from "../utils/format.js";
  import { buildParams, createRequestGuard, eventKey, inRange, newestFirst, prependNew } from "../data/events.js";
  import Icon from "../ui/Icon.svelte";

  const SOURCES = [
    { value: "ProcessTracker", label: "Process Tracker" },
    { value: "SystemResources", label: "System Resources" },
    { value: "Systemd", label: "Systemd" },
    { value: "DockerTracker", label: "Docker" },
  ];
  const SOURCE_LABEL = Object.fromEntries(SOURCES.map((s) => [s.value, s.label]));

  // Events worth calling out visually: failures, kills, thresholds crossed.
  const NOTABLE_EVENTS = new Set([
    "process.process_killed",
    "process.root_exited",
    "docker.container_oom_killed",
    "docker.container_action_result",
    "docker.container_status_changed",
    "docker.container_health_changed",
    "systemd.unit_failed",
    "resources.cpu_threshold_exceeded",
    "resources.memory_threshold_exceeded",
    "resources.disk_threshold_exceeded",
    "resources.battery_low",
  ]);

  const QUICK_RANGES = [
    { label: "1h", ms: 60 * 60 * 1000 },
    { label: "24h", ms: 24 * 60 * 60 * 1000 },
    { label: "7d", ms: 7 * 24 * 60 * 60 * 1000 },
    { label: "30d", ms: 30 * 24 * 60 * 60 * 1000 },
  ];

  const HARD_CAP = 5000; // circuit breaker, just in case
  const REFRESH_MS = 10000;
  const guard = createRequestGuard();

  let mode = $state("server"); // "server" | "upload"
  let filtersOpen = $state(false);

  let filterSource = $state("");
  let sinceLocal = $state("");
  let untilLocal = $state("");
  let search = $state("");
  let pageSize = $state(100);

  let sinceIso = $derived(localInputToIso(sinceLocal));
  let untilIso = $derived(localInputToIso(untilLocal));

  let events = $state([]);
  let loading = $state(false);
  let hasMore = $state(true);
  let loadErr = $state(null);
  let downloadErr = $state(null);
  let loadedKeys = new Set();

  let uploadedEvents = $state([]);
  let uploadFileName = $state("");
  let uploadErr = $state(null);

  let expandedRows = $state(new Set());

  function serverParams(extra) {
    return buildParams({ source: filterSource, since: sinceIso, ...extra });
  }

  function setQuickRange(ms) {
    sinceLocal = isoToLocalInput(new Date(Date.now() - ms).toISOString());
    untilLocal = "";
    applyFilters();
  }

  function clearRange() {
    sinceLocal = "";
    untilLocal = "";
    applyFilters();
  }

  function applyFilters() {
    if (mode === "server") loadFirstPage();
  }

  function matches(ev) {
    if (filterSource && ev.source !== filterSource) return false;
    if (!inRange(ev.timestamp, sinceIso, untilIso)) return false;
    if (search) {
      const hay = `${ev.event.toLowerCase()} ${JSON.stringify(ev.data ?? {}).toLowerCase()}`;
      if (!hay.includes(search.toLowerCase())) return false;
    }
    return true;
  }

  async function fetchEvents(params) {
    const res = await apiFetch(`/api/history?${params}`);
    if (!res.ok) throw new Error(`Couldn't load events (${res.status})`);
    return res.json();
  }

  async function loadFirstPage() {
    const id = guard.next();
    loading = true;
    loadErr = null;
    hasMore = true;
    expandedRows = new Set();
    try {
      const data = await fetchEvents(serverParams({ until: untilIso, limit: pageSize }));
      if (!guard.isCurrent(id)) return;
      events = newestFirst(data);
      loadedKeys = new Set(events.map(eventKey));
      hasMore = data.length >= pageSize;
    } catch (e) {
      if (!guard.isCurrent(id)) return;
      loadErr = e?.message ?? String(e);
      events = [];
      loadedKeys = new Set();
      hasMore = false;
    } finally {
      if (guard.isCurrent(id)) loading = false;
    }
  }

  // Adds new events to the top of the list, leaving loaded pages and open rows alone.
  async function refreshNewest() {
    if (mode !== "server" || untilIso || loading) return;
    if (events.length === 0) return loadFirstPage();
    const id = guard.next();
    try {
      const data = await fetchEvents(serverParams({ limit: pageSize }));
      if (!guard.isCurrent(id)) return;
      events = prependNew(events, newestFirst(data), loadedKeys);
      loadErr = null;
    } catch (e) {
      if (guard.isCurrent(id)) loadErr = e?.message ?? String(e);
    }
  }

  $effect(() => {
    const timer = setInterval(refreshNewest, REFRESH_MS);
    return () => clearInterval(timer);
  });

  async function loadMore() {
    if (loading || !hasMore || events.length === 0) return;
    if (events.length >= HARD_CAP) {
      hasMore = false;
      return;
    }
    const id = guard.next();
    loading = true;
    try {
      const cursor = events[events.length - 1].timestamp;
      // Fetch extra beyond pageSize as headroom for timestamp ties sitting
      // right at the cursor boundary.
      const data = await fetchEvents(serverParams({ until: cursor, limit: pageSize + 50 }));
      if (!guard.isCurrent(id)) return;
      const fresh = newestFirst(data).filter((ev) => !loadedKeys.has(eventKey(ev)));
      if (fresh.length === 0) {
        // Nothing new past this cursor: either truly done, or every event at
        // the boundary is a tie we've already loaded. Either way, stop.
        hasMore = false;
      } else {
        const take = fresh.slice(0, pageSize);
        take.forEach((ev) => loadedKeys.add(eventKey(ev)));
        events = [...events, ...take];
        hasMore = fresh.length >= pageSize;
      }
    } catch (e) {
      if (!guard.isCurrent(id)) return;
      loadErr = e?.message ?? String(e);
      hasMore = false;
    } finally {
      if (guard.isCurrent(id)) loading = false;
    }
  }

  let sentinelEl = $state(null);
  $effect(() => {
    if (mode !== "server" || !sentinelEl) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) loadMore();
      },
      { rootMargin: "200px" },
    );
    observer.observe(sentinelEl);
    return () => observer.disconnect();
  });

  let didInitialLoad = false;
  $effect(() => {
    if (mode === "server" && !didInitialLoad) {
      didInitialLoad = true;
      loadFirstPage();
    }
  });

  async function handleFileChange(e) {
    const file = e.currentTarget.files?.[0];
    e.currentTarget.value = ""; // allow re-selecting the same file later
    if (!file) return;
    uploadErr = null;
    try {
      const text = await file.text();
      let parsed;
      try {
        parsed = JSON.parse(text);
        if (!Array.isArray(parsed)) throw new Error("not an array");
      } catch {
        // Fall back to the raw JSONL log format (one event per line),
        // e.g. a knightwatch-events-YYYY-MM-DD.log pulled off the server.
        parsed = text
          .split("\n")
          .map((l) => l.trim())
          .filter(Boolean)
          .map((l) => JSON.parse(l));
      }
      const valid = parsed.filter(
        (ev) => ev && typeof ev.event === "string" && typeof ev.timestamp === "string",
      );
      valid.sort((a, b) => b.timestamp.localeCompare(a.timestamp));
      uploadedEvents = valid;
      uploadFileName = file.name;
    } catch (err) {
      uploadErr = `Couldn't parse file: ${err?.message ?? err}`;
      uploadedEvents = [];
    }
  }

  function clearUpload() {
    uploadedEvents = [];
    uploadFileName = "";
    uploadErr = null;
  }

  let displayed = $derived(
    mode === "server" ? events.filter((ev) => !search || matches(ev)) : uploadedEvents.filter(matches),
  );

  // Rows are tracked by event, because new events shift every row's position.
  function toggleRow(key) {
    const next = new Set(expandedRows);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    expandedRows = next;
  }

  function setMode(next) {
    mode = next;
    expandedRows = new Set();
  }

  function triggerDownload(content, filename, mimeType) {
    const blob = new Blob([content], { type: mimeType });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(url);
  }

  function rangeSuffix() {
    return `${sinceLocal || "start"}_to_${untilLocal || "now"}`.replace(/:/g, "-");
  }

  function toCsv(list) {
    const esc = (v) => {
      const s = String(v ?? "");
      return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
    };
    const rows = list.map((ev) =>
      [ev.event, ev.timestamp, ev.source, JSON.stringify(ev.data)].map(esc).join(","),
    );
    return ["event,timestamp,source,data", ...rows].join("\n");
  }

  function save(list, format, name) {
    if (format === "csv") triggerDownload(toCsv(list), name, "text/csv");
    else triggerDownload(JSON.stringify(list, null, 2), name, "application/json");
  }

  async function downloadServer(format) {
    loading = true;
    downloadErr = null;
    try {
      // Ignores the on-screen page size: exports everything matching the filters.
      const data = await fetchEvents(serverParams({ until: untilIso }));
      save(data.filter(matches), format, `knightwatch-history-${rangeSuffix()}.${format}`);
    } catch (e) {
      downloadErr = e?.message ?? "Download failed";
    } finally {
      loading = false;
    }
  }

  function downloadUpload(format) {
    save(displayed, format, `knightwatch-history-filtered-${rangeSuffix()}.${format}`);
  }
</script>

<div class="page">
  <h1 class="page-title">Events</h1>

  <div class="switcher modes" role="group" aria-label="Event source">
    <button type="button" class:on={mode === "server"} aria-pressed={mode === "server"} onclick={() => setMode("server")}>This server</button>
    <button type="button" class:on={mode === "upload"} aria-pressed={mode === "upload"} onclick={() => setMode("upload")}>Uploaded file</button>
  </div>

  <div class="search-row">
    <input
      class="input search"
      type="search"
      placeholder="Search event name or payload"
      aria-label="Search events"
      bind:value={search}
    />
    <button class="btn filters-toggle" type="button" aria-expanded={filtersOpen} onclick={() => (filtersOpen = !filtersOpen)}>
      Filters
    </button>
  </div>

  <div class="controls" class:open={filtersOpen}>
    <label class="field">
      <span>Source</span>
      <select class="input" bind:value={filterSource} onchange={applyFilters}>
        <option value="">All sources</option>
        {#each SOURCES as s (s.value)}
          <option value={s.value}>{s.label}</option>
        {/each}
      </select>
    </label>

    <div class="field">
      <span>Range</span>
      <div class="ranges">
        {#each QUICK_RANGES as r (r.label)}
          <button class="btn" type="button" onclick={() => setQuickRange(r.ms)}>{r.label}</button>
        {/each}
        <button class="btn" type="button" onclick={clearRange}>All time</button>
      </div>
    </div>

    <label class="field">
      <span>From</span>
      <input class="input" type="datetime-local" bind:value={sinceLocal} onchange={applyFilters} />
    </label>
    <label class="field">
      <span>To</span>
      <input class="input" type="datetime-local" bind:value={untilLocal} onchange={applyFilters} />
    </label>

    {#if mode === "server"}
      <label class="field">
        <span>Page size</span>
        <input class="input size" type="number" min="10" max="1000" step="10" bind:value={pageSize} onchange={applyFilters} />
      </label>
    {/if}
  </div>

  <div class="actions">
    {#if mode === "server"}
      <button class="btn" type="button" onclick={() => downloadServer("json")} disabled={loading}>Download JSON</button>
      <button class="btn" type="button" onclick={() => downloadServer("csv")} disabled={loading}>Download CSV</button>
      <span class="dim">Exports all matching events, whatever the page size.</span>
    {:else}
      <label class="btn file-btn">
        {uploadFileName ? "Replace file" : "Upload file"}
        <input type="file" accept=".json,.log,.txt" onchange={handleFileChange} />
      </label>
      {#if uploadFileName}
        <span class="dim truncate">{uploadFileName}</span>
        <button class="btn" type="button" onclick={() => downloadUpload("json")}>Download filtered JSON</button>
        <button class="btn" type="button" onclick={() => downloadUpload("csv")}>Download filtered CSV</button>
        <button class="btn" type="button" onclick={clearUpload}>Clear</button>
      {/if}
    {/if}
  </div>

  {#if mode === "upload" && uploadErr}
    <p class="error" role="alert">{uploadErr}</p>
  {/if}
  {#if mode === "server" && (loadErr || downloadErr)}
    <p class="error" role="alert">
      {loadErr ?? downloadErr}
      {#if loadErr}<button class="retry" type="button" onclick={loadFirstPage}>Retry</button>{/if}
    </p>
  {/if}

  <div class="list">
    {#if displayed.length === 0 && !loading && !(mode === "server" && loadErr)}
      <p class="empty">
        {#if mode === "upload" && !uploadFileName}
          Upload a history export (.json) or a raw log file (.log) to browse it here.
        {:else}
          No events match the current filters.
        {/if}
      </p>
    {/if}

    {#each displayed as ev, i (mode + "-" + i)}
      {@const key = eventKey(ev)}
      <div class="event">
        <button class="summary" type="button" aria-expanded={expandedRows.has(key)} onclick={() => toggleRow(key)}>
          <time class="num dim">{fmtDateTime(ev.timestamp)}</time>
          <span class="name truncate" class:notable={NOTABLE_EVENTS.has(ev.event)}>{ev.event}</span>
          <span class="source dim">{SOURCE_LABEL[ev.source] ?? ev.source}</span>
          <Icon name={expandedRows.has(key) ? "chevronDown" : "chevronRight"} size={14} />
        </button>
        {#if expandedRows.has(key)}
          <pre class="payload">{JSON.stringify(ev.data, null, 2)}</pre>
        {/if}
      </div>
    {/each}

    {#if mode === "server"}
      <div class="sentinel" bind:this={sentinelEl}></div>
      {#if loading}
        <p class="empty">Loading events</p>
      {:else if !hasMore && events.length > 0}
        <p class="empty">End of history</p>
      {/if}
    {/if}
  </div>
</div>

<style>
  .modes {
    margin: 12px 0 8px;
  }

  .search-row {
    display: flex;
    gap: 8px;
    margin-bottom: 12px;
  }

  .search {
    flex: 1;
    max-width: 420px;
  }

  .filters-toggle {
    display: none;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 12px 16px;
    margin-bottom: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .field > span {
    color: var(--muted);
    font-size: 12px;
  }

  .ranges {
    display: flex;
    gap: 6px;
  }

  .size {
    width: 84px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-bottom: 14px;
  }

  .file-btn input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }

  .file-btn:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .error {
    color: var(--negative);
    margin-bottom: 12px;
  }

  .retry {
    background: none;
    border: 0;
    color: var(--text);
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
    margin-left: 6px;
  }

  .event {
    border-top: 1px solid var(--rule);
  }

  .summary {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 100%;
    min-height: var(--row);
    padding: 6px 10px;
    background: none;
    border: 0;
    text-align: left;
    cursor: pointer;
  }

  .summary:hover {
    background: #1b1a1f;
  }

  time {
    flex: none;
  }

  .name {
    flex: 1;
    min-width: 0;
  }

  .notable {
    color: var(--warning);
  }

  .source {
    flex: none;
  }

  .payload {
    margin: 0 10px 10px;
    padding: 10px 12px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    font-family: var(--figure);
    font-size: 12px;
    overflow-x: auto;
  }

  .empty {
    color: var(--muted);
    padding: 12px 10px;
  }

  .sentinel {
    height: 1px;
  }

  @media (max-width: 640px) {
    .search {
      max-width: none;
    }

    .filters-toggle {
      display: inline-flex;
    }

    .controls {
      display: none;
    }

    .controls.open {
      display: flex;
    }

    .field,
    .field .input {
      width: 100%;
    }

    .ranges {
      flex-wrap: wrap;
    }

    .summary {
      flex-wrap: wrap;
      gap: 2px 10px;
      padding: 8px 0;
    }

    .name {
      flex: 1 1 100%;
      order: -1;
    }

    .source {
      margin-left: auto;
    }
  }
</style>
