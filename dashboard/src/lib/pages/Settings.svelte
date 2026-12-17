<script>
  import { onMount } from "svelte";
  import { auth } from "../api.js";
  import Panel from "../ui/Panel.svelte";
  import PollControls from "../ui/PollControls.svelte";
  import {
    installUpdate,
    setRefreshMask,
    setThresholds,
    setUpdateCheck,
    shutdownServer,
  } from "../data/commands.js";
  import { canCommand, getJson, refreshUpdate, store } from "../data/store.svelte.js";

  let { onsignin } = $props();

  const MONITORS = [
    { key: "resources", label: "System resources", flag: "allow_system_resources_commands" },
    { key: "process", label: "Processes", flag: "allow_process_commands" },
    { key: "systemd", label: "Systemd", flag: "allow_systemd_commands" },
    { key: "docker", label: "Docker", flag: "allow_docker_commands" },
    { key: "screen", label: "Screen capture", flag: "allow_screen_commands" },
  ];

  const THRESHOLD_FIELDS = [
    ["cpu_warn", "CPU"],
    ["memory_warn", "Memory"],
    ["disk_warn", "Disk"],
    ["battery_low", "Battery low"],
  ];

  const MASK_LABELS = {
    cpu: "CPU",
    memory: "Memory",
    disks: "Disks",
    networks: "Networks",
    temperatures: "Temperatures",
    gpus: "GPUs",
  };

  let info = $derived(store.info);
  let monitors = $derived(MONITORS.filter((m) => store.polls[m.key].enabled));
  // shutdown needs a sign-in like any command, even without --enable-auth
  let anyCommands = $derived(MONITORS.some((m) => info?.[m.flag]) || Boolean(info?.shutdown_enabled));
  let signedIn = $derived(Boolean(store.token));
  // the server only offers a login when auth or a command flag is on
  let loginAvailable = $derived(Boolean(info?.auth_enabled) || anyCommands);
  let canSignIn = $derived(!info?.auth_enabled && anyCommands && !signedIn);
  let canSignOut = $derived(signedIn && (info?.auth_enabled || anyCommands));
  let systemAllowed = $derived(canCommand("allow_system_resources_commands"));

  let thresholds = $state(null);
  let thresholdsError = $state(null);
  let thresholdsSaved = $state(false);
  let mask = $state(null);
  let maskError = $state(null);
  let maskSaved = $state(false);
  let systemError = $state(null);

  let shuttingDown = $state(false);
  let shutdownError = $state(null);

  let update = $derived(store.update);
  let updateLine = $derived(
    !update
      ? null
      : update.installed
        ? `${update.installed} installed, restart knightwatch to run it`
        : update.latest
          ? `${update.latest} available`
          : update.check_enabled
            ? "Up to date"
            : "Automatic check is off",
  );
  let updating = $state(false);
  let updateMessage = $state(null);
  let updateError = $state(null);
  let checkError = $state(null);

  onMount(refreshUpdate);

  async function runUpdate() {
    updating = true;
    updateMessage = null;
    updateError = null;
    try {
      updateMessage = await installUpdate();
    } catch (e) {
      // The server keeps downloading after a request timeout; the status shows when it's done.
      updateError = e.message === "HTTP 408" ? "Still updating. Check back in a minute." : e.message;
    } finally {
      updating = false;
      refreshUpdate();
    }
  }

  async function toggleCheck(event) {
    checkError = null;
    try {
      await setUpdateCheck(event.currentTarget.checked);
    } catch (e) {
      checkError = e.message;
    }
    refreshUpdate();
  }

  onMount(async () => {
    if (!info?.system_resources) return;
    try {
      [thresholds, mask] = await Promise.all([
        getJson("/api/resources/thresholds"),
        getJson("/api/resources/refresh-mask"),
      ]);
    } catch (e) {
      systemError = e.message;
    }
  });

  function flash(setter) {
    setter(true);
    setTimeout(() => setter(false), 2000);
  }

  async function applyThresholds() {
    thresholdsError = null;
    thresholdsSaved = false;
    const values = THRESHOLD_FIELDS.map(([key]) => thresholds[key]);
    if (values.some((v) => v == null || v === "" || v < 0 || v > 100)) {
      thresholdsError = "All values must be 0 to 100.";
      return;
    }
    try {
      await setThresholds(thresholds);
      flash((v) => (thresholdsSaved = v));
    } catch (e) {
      thresholdsError = e.message;
    }
  }

  async function applyMask() {
    maskError = null;
    maskSaved = false;
    try {
      await setRefreshMask(mask);
      flash((v) => (maskSaved = v));
    } catch (e) {
      maskError = e.message;
    }
  }

  async function shutdown() {
    if (!confirm("Shut down the server? Monitoring stops until it's started again.")) return;
    shuttingDown = true;
    shutdownError = null;
    try {
      await shutdownServer();
    } catch (e) {
      shutdownError = e.message;
      shuttingDown = false;
    }
  }
</script>

<div class="page">
  <h1 class="page-title">Settings</h1>
  <p class="page-line">How this server monitors the machine.</p>

  <div class="stack">
    <Panel title="Monitoring">
      {#if monitors.length === 0}
        <p class="dim">No monitors are enabled on this server.</p>
      {:else}
        <p class="dim intro">
          Pausing stops the server polling that monitor. Alarms and notifications that depend on it stop too.
        </p>
        {#each monitors as m (m.key)}
          <PollControls monitor={m.key} label={m.label} source={store.polls[m.key]} allowed={canCommand(m.flag)} />
        {/each}
        {#if canSignIn}
          <p class="dim hint">Sign in to change these settings.</p>
        {/if}
      {/if}
    </Panel>

    {#if info?.system_resources}
      {#if systemError}
        <Panel title="Alarm thresholds"><p class="error">Couldn't load thresholds: {systemError}</p></Panel>
      {/if}

      {#if thresholds}
        <Panel title="Alarm thresholds">
          <div class="fields">
            {#each THRESHOLD_FIELDS as [key, label] (key)}
              <label class="field">
                <span>{label} (%)</span>
                <input
                  class="input num"
                  type="number"
                  min="0"
                  max="100"
                  disabled={!systemAllowed}
                  bind:value={thresholds[key]}
                />
              </label>
            {/each}
          </div>
          {#if systemAllowed}
            <div class="apply">
              {#if thresholdsSaved}<span class="dim">Saved</span>{/if}
              {#if thresholdsError}<span class="error" role="alert">{thresholdsError}</span>{/if}
              <button class="btn" type="button" onclick={applyThresholds}>Apply</button>
            </div>
          {/if}
        </Panel>
      {/if}

      {#if mask}
        <Panel title="Refresh mask">
          <p class="dim intro">Choose which hardware data the server refreshes.</p>
          <div class="checks">
            {#each Object.keys(mask) as key (key)}
              <label class="check">
                <input type="checkbox" disabled={!systemAllowed} bind:checked={mask[key]} />
                <span>{MASK_LABELS[key] ?? key}</span>
              </label>
            {/each}
          </div>
          {#if systemAllowed}
            <div class="apply">
              {#if maskSaved}<span class="dim">Saved</span>{/if}
              {#if maskError}<span class="error" role="alert">{maskError}</span>{/if}
              <button class="btn" type="button" onclick={applyMask}>Apply</button>
            </div>
          {/if}
        </Panel>
      {/if}
    {/if}

    <Panel title="Server">
      <div class="kv"><span>Telegram bot</span><span>{info?.telegram_bot ? "Running" : "Not running"}</span></div>
      <div class="kv"><span>Slack bot</span><span>{info?.slack_bot ? "Running" : "Not running"}</span></div>
      <div class="kv"><span>Sign-in</span><span>{signedIn ? "Signed in" : "Not signed in"}</span></div>
      {#if canSignIn || canSignOut}
        <div class="apply">
          {#if canSignIn}
            <button class="btn" type="button" onclick={onsignin}>Sign in</button>
          {:else}
            <button class="btn" type="button" onclick={() => auth.logout()}>Sign out</button>
          {/if}
        </div>
      {/if}
    </Panel>

    <Panel title="Updates">
      <div class="kv"><span>knightwatch {update?.current ?? ""}</span><span>{updateLine ?? "Unknown"}</span></div>
      <label class="check">
        <input
          type="checkbox"
          disabled={!signedIn || !update}
          checked={update?.check_enabled ?? false}
          onchange={toggleCheck}
        />
        <span>Check for updates automatically</span>
      </label>
      {#if checkError}<p class="error" role="alert">{checkError}</p>{/if}
      {#if updateMessage}<p class="dim">{updateMessage}</p>{/if}
      {#if updateError}<p class="error" role="alert">{updateError}</p>{/if}
      <div class="apply">
        {#if signedIn}
          <button class="btn" type="button" disabled={updating} onclick={runUpdate}>
            {updating ? "Updating" : "Update knightwatch"}
          </button>
        {:else if loginAvailable}
          <p class="dim">Sign in to update from here, or run "knightwatch update" on the machine.</p>
        {:else}
          <p class="dim">Updating from here needs the server started with --enable-auth. Otherwise, run "knightwatch update" on the machine.</p>
        {/if}
      </div>
    </Panel>

    {#if info?.shutdown_enabled}
      <Panel title="Shut down">
        <p class="dim intro">Stops this Knightwatch server. Monitoring, alarms and this dashboard stop until it's started again.</p>
        {#if shutdownError}<p class="error" role="alert">{shutdownError}</p>{/if}
        <div class="apply">
          {#if !signedIn}<p class="dim">Sign in to shut down.</p>{/if}
          <button class="btn btn-danger" type="button" disabled={shuttingDown || !signedIn} onclick={shutdown}>
            {shuttingDown ? "Shutting down" : "Shut down server"}
          </button>
        </div>
      </Panel>
    {/if}
  </div>
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
    max-width: 760px;
  }

  .intro {
    margin-bottom: 8px;
  }

  .hint {
    padding-top: 8px;
  }

  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .field span {
    color: var(--muted);
    font-size: 12px;
  }

  .checks {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
  }

  .apply {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 12px;
    margin-top: 12px;
  }

  .error {
    color: var(--negative);
  }
</style>
