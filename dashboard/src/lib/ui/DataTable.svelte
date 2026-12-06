<script>
  // A column is { key, label, numeric, grow, phone: "title" | "value" | "meta", value(row) }.
  // Phone rows show title and value on line one, and every meta column on line two.
  let {
    columns,
    rows,
    rowKey,
    selectedKey = null,
    onselect,
    emptyText,
    total = null,
    cell = null,
    label,
  } = $props();

  let metaColumns = $derived(columns.filter((c) => c.phone === "meta"));

  function onKeydown(e, key) {
    if (e.target !== e.currentTarget) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onselect(key);
    }
  }

  const metaText = (row) =>
    metaColumns.map((c) => c.value(row)).filter((v) => v !== "" && v != null).join(" · ");
</script>

<table aria-label={label}>
  <thead>
    <tr>
      {#each columns as col (col.key)}
        <th scope="col" class:num-col={col.numeric}>{col.label}</th>
      {/each}
    </tr>
  </thead>
  <tbody>
    {#each rows as row (rowKey(row))}
      {@const key = rowKey(row)}
      <tr
        class:selected={key === selectedKey}
        tabindex="0"
        aria-selected={key === selectedKey}
        onclick={() => onselect(key)}
        onkeydown={(e) => onKeydown(e, key)}
      >
        {#each columns as col (col.key)}
          <td class:num-col={col.numeric} class:grow={col.grow} data-phone={col.phone}>
            {#if cell}
              {@render cell(row, col)}
            {:else}
              {col.value(row)}
            {/if}
          </td>
        {/each}
        <td class="phone-meta" colspan={columns.length}>{metaText(row)}</td>
      </tr>
    {:else}
      <tr class="empty-row"><td colspan={columns.length}>{emptyText}</td></tr>
    {/each}
  </tbody>
</table>

{#if total !== null && total > rows.length}
  <p class="capped">
    Showing {rows.length.toLocaleString()} of {total.toLocaleString()}. Search to narrow the list.
  </p>
{/if}

<style>
  table {
    width: 100%;
    border-collapse: collapse;
  }

  th {
    font-weight: 400;
    font-size: 12px;
    color: var(--muted);
    text-align: left;
    padding: 6px 10px;
    white-space: nowrap;
  }

  td {
    height: var(--row);
    padding: 4px 10px;
    border-top: 1px solid var(--rule);
    white-space: nowrap;
  }

  .num-col {
    text-align: right;
    font-family: var(--figure);
    font-variant-numeric: tabular-nums;
  }

  th.num-col {
    font-family: inherit;
  }

  .grow {
    width: 45%;
    max-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  tbody tr {
    cursor: pointer;
  }

  tbody tr:hover td {
    background: #1b1a1f;
  }

  tbody tr.selected td {
    background: var(--raised);
  }

  tbody tr:focus-visible {
    outline-offset: -2px;
  }

  .phone-meta {
    display: none;
  }

  .empty-row {
    cursor: default;
  }

  .empty-row td {
    color: var(--muted);
    white-space: normal;
    background: none !important;
  }

  .capped {
    color: var(--muted);
    padding: 10px;
  }

  @media (max-width: 640px) {
    thead {
      display: none;
    }

    table,
    tbody {
      display: block;
    }

    tbody tr {
      display: grid;
      grid-template-columns: minmax(0, 1fr) auto;
      gap: 2px 12px;
      padding: 10px 0;
      border-top: 1px solid var(--rule);
      min-height: 44px;
    }

    td {
      display: block;
      height: auto;
      padding: 0;
      border: 0;
      background: none !important;
    }

    td[data-phone="meta"] {
      display: none;
    }

    td[data-phone="title"] {
      grid-column: 1;
      max-width: none;
      width: auto;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    td[data-phone="value"] {
      grid-column: 2;
    }

    .phone-meta {
      display: block;
      grid-column: 1 / -1;
      color: var(--muted);
      font-size: 13px;
      white-space: normal;
      overflow-wrap: anywhere;
    }

    tbody tr.selected {
      background: var(--raised);
    }

    .empty-row {
      display: block;
    }

    .empty-row td {
      display: block;
    }
  }
</style>
