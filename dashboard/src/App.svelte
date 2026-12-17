<script>
  import { onMount } from "svelte";
  import "./global.css";
  import Overview from "./lib/pages/Overview.svelte";
  import Machine from "./lib/pages/Machine.svelte";
  import Workloads from "./lib/pages/Workloads.svelte";
  import Screens from "./lib/pages/Screens.svelte";
  import Events from "./lib/pages/Events.svelte";
  import Settings from "./lib/pages/Settings.svelte";
  import Login from "./lib/pages/Login.svelte";
  import Sidebar from "./lib/ui/Sidebar.svelte";
  import BottomNav from "./lib/ui/BottomNav.svelte";
  import Icon from "./lib/ui/Icon.svelte";
  import { auth } from "./lib/api.js";
  import { PAGE_LABELS, parseRoute, routeHash, visiblePages } from "./lib/routes.js";
  import { startStore, stopStore, store } from "./lib/data/store.svelte.js";

  const SIDEBAR_KEY = "kw.sidebar";

  function readCollapsed() {
    try {
      const saved = localStorage.getItem(SIDEBAR_KEY);
      if (saved !== null) return saved === "collapsed";
    } catch {}
    return window.innerWidth <= 1100;
  }

  let collapsed = $state(readCollapsed());
  let hash = $state(location.hash);
  let showLoginPage = $state(false);

  function toggleSidebar() {
    collapsed = !collapsed;
    try {
      localStorage.setItem(SIDEBAR_KEY, collapsed ? "collapsed" : "expanded");
    } catch {}
  }

  let info = $derived(store.info);
  let needsLogin = $derived(Boolean(info?.auth_enabled && !$auth.token));
  let pages = $derived(info ? visiblePages(info) : []);
  // Goes through a string so `route` only changes when the route itself does,
  // not every time the info poll or a hash change rebuilds the same values.
  let routeKey = $derived(info ? JSON.stringify(parseRoute(hash, info)) : null);
  let route = $derived(routeKey ? JSON.parse(routeKey) : { page: null, view: null, item: null });
  let hostname = $derived(store.system.data?.host?.hostname ?? null);

  // Rewrites old and invalid links, unless the server is unreachable and pages are unknown.
  $effect(() => {
    if (!info || store.infoError || !route.page) return;
    const canonical = routeHash(route);
    if (canonical !== location.hash) history.replaceState(null, "", canonical);
  });

  $effect(() => {
    if (needsLogin) stopStore();
  });

  function afterLogin() {
    showLoginPage = false;
    stopStore();
    startStore();
  }

  onMount(() => {
    const onHash = () => (hash = location.hash);
    addEventListener("hashchange", onHash);
    startStore();
    return () => {
      removeEventListener("hashchange", onHash);
      stopStore();
    };
  });
</script>

{#if needsLogin}
  <Login onLogin={afterLogin} />
{:else if showLoginPage}
  <Login onLogin={afterLogin} onBack={() => (showLoginPage = false)} />
{:else if info}
  <div class="shell">
    <div class="side-wrap">
      <Sidebar
        {route}
        {pages}
        {hostname}
        status={store.status}
        workloadCount={store.attention.workloadCount}
        updateAvailable={Boolean(store.update?.latest && !store.update?.installed)}
        {collapsed}
        ontoggle={toggleSidebar}
      />
    </div>

    <div class="column">
      <header class="phone-bar">
        <span class="phone-title">{PAGE_LABELS[route.page]}</span>
        {#if store.status.kind !== "live"}
          <a class="phone-status" href="#settings">
            {store.status.kind === "offline" ? "Offline" : `${store.status.pausedCount} paused`}
          </a>
        {/if}
        <a class="phone-settings" href="#settings" aria-label="Settings"><Icon name="settings" size={18} /></a>
      </header>

      <main id="content">
        {#if route.page === "overview"}
          <Overview />
        {:else if route.page === "machine"}
          <Machine />
        {:else if route.page === "workloads"}
          <Workloads {route} {info} />
        {:else if route.page === "screens"}
          <Screens />
        {:else if route.page === "events"}
          <Events />
        {:else if route.page === "settings"}
          <Settings onsignin={() => (showLoginPage = true)} />
        {/if}
      </main>

      <div class="bottom-wrap">
        <BottomNav {route} {pages} workloadCount={store.attention.workloadCount} />
      </div>
    </div>
  </div>
{/if}

<style>
  .shell {
    display: flex;
    height: 100dvh;
  }

  .side-wrap {
    display: flex;
    flex: none;
  }

  .column {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  main {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  .phone-bar,
  .bottom-wrap {
    display: none;
  }

  @media (max-width: 640px) {
    .side-wrap {
      display: none;
    }

    .bottom-wrap {
      display: block;
    }

    .phone-bar {
      display: flex;
      align-items: center;
      gap: 12px;
      min-height: 48px;
      padding: 0 16px;
      border-bottom: 1px solid var(--border);
      flex: none;
    }

    .phone-title {
      font-weight: 600;
      font-size: 14px;
    }

    .phone-status {
      color: var(--warning);
      font-size: 12px;
    }

    .phone-settings {
      margin-left: auto;
      width: 44px;
      height: 44px;
      margin-right: -12px;
      display: grid;
      place-items: center;
      color: var(--muted);
    }
  }
</style>
