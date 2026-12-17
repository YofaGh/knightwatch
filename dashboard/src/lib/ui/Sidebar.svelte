<script>
  import Icon from "./Icon.svelte";
  import { PAGE_LABELS } from "../routes.js";

  let { route, pages, hostname, status, workloadCount, updateAvailable, collapsed, ontoggle } = $props();

  let mainPages = $derived(pages.filter((p) => p !== "settings"));

  let statusLabel = $derived(
    status.kind === "offline"
      ? "Offline"
      : status.kind === "paused"
        ? `${status.pausedCount} paused`
        : "Live",
  );
</script>

<aside class="side" class:collapsed aria-label="Main">
  <div class="who">
    <svg class="mark" viewBox="0 0 20 20" aria-hidden="true">
      <path d="M10 1.500l7 2.700v5.300c0 4-2.800 6.900-7 9-4.200-2.100-7-5-7-9V4.200z" fill="currentColor" />
      <path d="M10 1.500v8H3V4.200zM10 9.500h7c0 4-2.800 6.900-7 9z" fill="var(--accent)" />
    </svg>
    {#if !collapsed}<span class="name">Knightwatch</span>{/if}
  </div>

  <a class="status {status.kind}" href="#settings" title="Status: {statusLabel}" aria-label="Status: {statusLabel}. Open settings">
    <i></i>
    {#if !collapsed}
      {#if hostname}<span class="host truncate">{hostname}</span>{/if}
      <span class="state">{statusLabel}</span>
    {/if}
  </a>

  <nav>
    {#each mainPages as page (page)}
      <a
        class="item"
        class:on={route.page === page}
        href="#{page}"
        title={collapsed ? PAGE_LABELS[page] : undefined}
        aria-label={collapsed ? PAGE_LABELS[page] : undefined}
        aria-current={route.page === page ? "page" : undefined}
      >
        <Icon name={page} />
        {#if !collapsed}<span class="lbl">{PAGE_LABELS[page]}</span>{/if}
        {#if page === "workloads" && workloadCount > 0}
          <b class="count num" class:dot={collapsed} aria-label="{workloadCount} need attention">
            {collapsed ? "" : workloadCount}
          </b>
        {/if}
      </a>
    {/each}
  </nav>

  <div class="spacer"></div>

  <a
    class="item"
    class:on={route.page === "settings"}
    href="#settings"
    title={collapsed ? "Settings" : undefined}
    aria-label={collapsed ? "Settings" : undefined}
    aria-current={route.page === "settings" ? "page" : undefined}
  >
    <Icon name="settings" />
    {#if !collapsed}<span class="lbl">Settings</span>{/if}
    {#if updateAvailable}
      <b class="update" class:dot={collapsed} aria-label="A knightwatch update is available">{collapsed ? "" : "update"}</b>
    {/if}
  </a>
  <button
    class="item"
    type="button"
    onclick={ontoggle}
    aria-expanded={!collapsed}
    aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
    title={collapsed ? "Expand sidebar" : undefined}
  >
    <Icon name={collapsed ? "expand" : "collapse"} />
    {#if !collapsed}<span class="lbl">Collapse</span>{/if}
  </button>
</aside>

<style>
  .side {
    width: 204px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 14px 10px;
    border-right: 1px solid var(--border);
  }

  .side.collapsed {
    width: 56px;
    align-items: center;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 2px 8px 4px;
    font-weight: 600;
    font-size: 14px;
  }

  .collapsed .who {
    padding: 2px 0 8px;
  }

  .mark {
    width: 20px;
    height: 20px;
    flex: none;
  }

  .status {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 8px 14px;
    color: var(--muted);
    font-size: 12px;
    min-width: 0;
  }

  .status:hover {
    color: var(--text);
  }

  .collapsed .status {
    padding: 4px 0 14px;
  }

  .status i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
    flex: none;
  }

  .status.paused i {
    background: var(--warning);
  }

  .status.offline i {
    background: var(--negative);
  }

  .status.offline .state {
    color: var(--negative);
  }

  .host {
    min-width: 0;
  }

  .state {
    margin-left: auto;
    flex: none;
  }

  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 32px;
    padding: 6px 8px;
    color: var(--muted);
    background: none;
    border: 0;
    border-radius: var(--radius);
    cursor: pointer;
    text-align: left;
    position: relative;
    transition: color 0.12s, background-color 0.12s;
  }

  .item:hover {
    color: var(--text);
    background: var(--raised);
  }

  .item.on {
    color: var(--text);
  }

  .item.on .lbl {
    box-shadow: 0 1px 0 var(--accent);
  }

  .collapsed .item {
    justify-content: center;
    width: 36px;
    height: 36px;
    padding: 0;
  }

  .collapsed .item.on {
    box-shadow: inset 0 -1px 0 var(--accent);
    border-radius: 0;
  }

  .count {
    margin-left: auto;
    font-weight: 400;
    font-size: 12px;
    color: var(--negative);
  }

  .count.dot {
    position: absolute;
    top: 6px;
    right: 6px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--negative);
  }

  .update {
    margin-left: auto;
    font-weight: 400;
    font-size: 12px;
    color: var(--accent);
  }

  .update.dot {
    position: absolute;
    top: 6px;
    right: 6px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
  }

  .spacer {
    flex: 1;
  }
</style>
