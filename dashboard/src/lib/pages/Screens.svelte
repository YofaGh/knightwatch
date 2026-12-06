<script>
  import BlockError from "../ui/BlockError.svelte";
  import Icon from "../ui/Icon.svelte";
  import Placeholder from "../ui/Placeholder.svelte";
  import { fmtTimestamp } from "../utils/format.js";
  import { getJson, store, usePagePoller } from "../data/store.svelte.js";

  const source = usePagePoller(() => getJson("/api/screenshot").then((d) => d.screens), "screen");

  let screens = $derived(source.data);
  let selectedIndex = $state(null);
  let selected = $derived(selectedIndex === null ? null : (screens?.[selectedIndex] ?? null));
  let opener = null;
  let closeButton = $state(null);

  const nameOf = (s, i) => s.monitor_name || `Display ${i + 1}`;

  function open(i, e) {
    opener = e.currentTarget;
    selectedIndex = i;
  }

  function close() {
    selectedIndex = null;
    opener?.focus();
  }

  $effect(() => {
    closeButton?.focus();
  });

  function onKeydown(e) {
    if (e.key === "Escape" && selected) close();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="page">
  <h1 class="page-title">Screens</h1>
  <p class="page-line">
    {#if screens}{screens.length} {screens.length === 1 ? "screen" : "screens"}{:else}&nbsp;{/if}
  </p>

  {#if store.polls.screen.paused}
    <p class="notice">Screen capture is paused, so these may be out of date. <a href="#settings">Open settings</a></p>
  {/if}
  {#if source.error}
    <BlockError what="screens" lastOkAt={source.lastOkAt} onretry={source.refresh} />
  {/if}

  {#if screens && screens.length === 0}
    <p class="dim">No screens reported.</p>
  {:else if screens}
    <div class="grid">
      {#each screens as screen, i (i)}
        <button class="tile" type="button" onclick={(e) => open(i, e)} aria-label="Open {nameOf(screen, i)} full size">
          <img src="data:{screen.mime};base64,{screen.data}" alt="" />
          <span class="caption">
            <span class="truncate">{nameOf(screen, i)}</span>
            <span class="meta num">{screen.width}×{screen.height} · {fmtTimestamp(screen.timestamp)}</span>
          </span>
        </button>
      {/each}
    </div>
  {:else if !source.error}
    <div class="grid">
      <div class="tile loading"><Placeholder height="220px" /></div>
    </div>
  {/if}
</div>

{#if selected}
  <div class="viewer" role="dialog" aria-modal="true" aria-label={nameOf(selected, selectedIndex)}>
    <button class="backdrop" type="button" tabindex="-1" aria-hidden="true" onclick={close}></button>
    <div class="viewer-body">
      <header>
        <span class="truncate">{nameOf(selected, selectedIndex)}</span>
        <span class="meta num">{selected.width}×{selected.height} · {fmtTimestamp(selected.timestamp)}</span>
        <button class="close" type="button" bind:this={closeButton} onclick={close} aria-label="Close">
          <Icon name="close" />
        </button>
      </header>
      <img src="data:{selected.mime};base64,{selected.data}" alt={nameOf(selected, selectedIndex)} />
    </div>
  </div>
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--gap);
  }

  .tile {
    display: block;
    padding: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    text-align: left;
    cursor: pointer;
    transition: border-color 0.12s;
  }

  .tile:hover:not(.loading) {
    border-color: #55555a;
  }

  .tile.loading {
    cursor: default;
  }

  .tile img {
    display: block;
    width: 100%;
    height: auto;
  }

  .caption {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px;
  }

  .meta {
    color: var(--muted);
    flex: none;
  }

  .notice {
    color: var(--warning);
    margin-bottom: 12px;
  }

  .notice a {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .viewer {
    position: fixed;
    inset: 0;
    z-index: 30;
    display: flex;
    padding: 24px;
  }

  .backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.8);
    border: 0;
  }

  .viewer-body {
    position: relative;
    margin: auto;
    max-width: 100%;
    max-height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow: hidden;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.4);
  }

  .viewer-body header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 8px 6px 14px;
  }

  .viewer-body .meta {
    margin-left: auto;
  }

  .viewer-body img {
    display: block;
    max-width: 100%;
    max-height: calc(100dvh - 110px);
    object-fit: contain;
  }

  .close {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    background: none;
    border: 0;
    border-radius: var(--radius);
    color: var(--muted);
    cursor: pointer;
  }

  .close:hover {
    color: var(--text);
    background: var(--raised);
  }

  @media (max-width: 640px) {
    .grid {
      grid-template-columns: 1fr;
    }

    .caption {
      flex-wrap: wrap;
      gap: 2px 12px;
    }

    .viewer {
      padding: 0;
    }

    .viewer-body {
      width: 100%;
      border: 0;
      border-radius: 0;
    }

    .close {
      width: 44px;
      height: 44px;
    }
  }
</style>
