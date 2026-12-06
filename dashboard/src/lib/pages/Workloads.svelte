<script>
  import Containers from "./Containers.svelte";
  import Services from "./Services.svelte";
  import Processes from "./Processes.svelte";
  import { routeHash, workloadTypes } from "../routes.js";

  let { route, info } = $props();

  const LABELS = { containers: "Containers", services: "Services", processes: "Processes" };

  let types = $derived(workloadTypes(info));
  let query = $state("");

  let view = $derived(route.view);

  $effect(() => {
    view;
    query = "";
  });

  function select(item) {
    location.hash = routeHash({ page: "workloads", view: route.view, item });
  }

  function closeItem() {
    location.hash = routeHash({ page: "workloads", view: route.view, item: null });
  }
</script>

<div class="workloads" class:has-panel={route.item !== null}>
  <div class="page list">
    <h1 class="page-title">Workloads</h1>
    <div class="bar">
      {#if types.length > 1}
        <nav class="switcher" aria-label="Workload type">
          {#each types as type (type)}
            <a
              href={routeHash({ page: "workloads", view: type, item: null })}
              class:on={route.view === type}
              aria-current={route.view === type ? "page" : undefined}
            >
              {LABELS[type]}
            </a>
          {/each}
        </nav>
      {/if}
      <input
        class="input search"
        type="search"
        placeholder="Search {LABELS[route.view].toLowerCase()}"
        aria-label="Search {LABELS[route.view].toLowerCase()}"
        bind:value={query}
      />
    </div>

    {#if route.view === "containers"}
      <Containers {query} item={route.item} onselect={select} onclose={closeItem} />
    {:else if route.view === "services"}
      <Services {query} item={route.item} onselect={select} onclose={closeItem} />
    {:else if route.view === "processes"}
      <Processes {query} item={route.item} onselect={select} onclose={closeItem} />
    {/if}
  </div>
</div>

<style>
  .workloads {
    position: relative;
    height: 100%;
    overflow: hidden;
  }

  .list {
    transition: margin-right 0.15s ease-out;
  }

  .has-panel .list {
    margin-right: 340px;
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 18px;
    margin: 14px 0 12px;
  }

  .search {
    margin-left: auto;
    width: 220px;
  }

  @media (max-width: 640px) {
    .has-panel .list {
      margin-right: 0;
    }

    .search {
      width: 100%;
      margin-left: 0;
    }
  }
</style>
