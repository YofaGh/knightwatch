<script>
  import Icon from "./Icon.svelte";
  import { PAGE_LABELS } from "../routes.js";

  let { route, pages, workloadCount } = $props();

  let mainPages = $derived(pages.filter((p) => p !== "settings"));
</script>

<nav class="bottom" aria-label="Main">
  {#each mainPages as page (page)}
    <a class:on={route.page === page} href="#{page}" aria-current={route.page === page ? "page" : undefined}>
      <span class="icon-wrap">
        <Icon name={page} size={18} />
        {#if page === "workloads" && workloadCount > 0}
          <b class="dot" aria-label="{workloadCount} need attention"></b>
        {/if}
      </span>
      <span class="lbl">{PAGE_LABELS[page]}</span>
    </a>
  {/each}
</nav>

<style>
  .bottom {
    display: flex;
    flex: none;
    border-top: 1px solid var(--border);
    background: var(--ground);
    padding-bottom: env(safe-area-inset-bottom);
  }

  a {
    flex: 1;
    min-width: 0;
    min-height: 54px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    color: var(--muted);
    font-size: 11px;
  }

  a.on {
    color: var(--text);
  }

  a.on .lbl {
    box-shadow: 0 1px 0 var(--accent);
  }

  .icon-wrap {
    position: relative;
    display: flex;
  }

  .dot {
    position: absolute;
    top: -2px;
    right: -4px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--negative);
  }
</style>
