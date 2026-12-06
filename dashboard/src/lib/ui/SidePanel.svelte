<script>
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";

  let { title, subtitle = null, onclose, children } = $props();

  let panel = $state(null);

  onMount(() => {
    const opener = document.activeElement;
    panel?.focus();
    return () => {
      if (opener?.isConnected) opener.focus();
    };
  });

  function onWindowKeydown(e) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<aside class="side-panel" bind:this={panel} tabindex="-1" aria-label="{title} details">
  <header>
    <div class="titles">
      <h2>{title}</h2>
      {#if subtitle}<div class="subtitle">{@render subtitle()}</div>{/if}
    </div>
    <button class="close" type="button" onclick={onclose} aria-label="Close details">
      <Icon name="close" />
    </button>
  </header>
  {@render children()}
</aside>

<style>
  .side-panel {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: 340px;
    overflow-y: auto;
    background: var(--surface);
    border-left: 1px solid var(--border);
    padding: 18px 20px 28px;
    animation: slide 0.15s ease-out;
  }

  .side-panel:focus {
    outline: none;
  }

  @keyframes slide {
    from {
      transform: translateX(12px);
      opacity: 0;
    }
  }

  header {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin-bottom: 14px;
  }

  .titles {
    flex: 1;
    min-width: 0;
  }

  h2 {
    font-size: 15px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .subtitle {
    margin-top: 4px;
  }

  .close {
    flex: none;
    width: 32px;
    height: 32px;
    margin: -6px -8px 0 0;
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
    .side-panel {
      position: fixed;
      inset: 0;
      width: auto;
      z-index: 20;
      border-left: 0;
      padding: 12px 16px 28px;
    }

    .close {
      width: 44px;
      height: 44px;
    }
  }
</style>
