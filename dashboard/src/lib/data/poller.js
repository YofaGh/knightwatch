export function createPoller({ load, intervalMs, onChange = () => {} }) {
  const state = { data: null, error: null, lastOkAt: null, loading: false, paused: false };
  let interval = intervalMs;
  let running = false;
  let latest = 0;
  let timer = null;

  function clearTimer() {
    clearTimeout(timer);
    timer = null;
  }

  function schedule() {
    clearTimer();
    if (running && !state.paused) timer = setTimeout(run, interval);
  }

  function run() {
    clearTimer();
    const id = ++latest;
    state.loading = true;
    onChange(state);
    return new Promise((resolve) => resolve(load()))
      .then(
        (data) => {
          if (id !== latest || !running) return;
          state.data = data;
          state.error = null;
          state.lastOkAt = Date.now();
        },
        (e) => {
          if (id !== latest || !running) return;
          // A 401 is handled by the auth store, which sends the user to login.
          if (e?.message !== "Unauthorized") state.error = e?.message ?? "Request failed";
        },
      )
      .then(() => {
        if (id !== latest || !running) return;
        state.loading = false;
        schedule();
        onChange(state);
      });
  }

  return {
    state,
    start() {
      if (running) return;
      running = true;
      run();
    },
    stop() {
      running = false;
      latest++;
      state.loading = false;
      clearTimer();
    },
    refresh() {
      return running ? run() : Promise.resolve();
    },
    setIntervalMs(ms) {
      if (ms === interval) return;
      interval = ms;
      if (timer !== null) schedule();
    },
    setPaused(paused) {
      if (paused === state.paused) return;
      state.paused = paused;
      if (paused) clearTimer();
      else if (running) run();
      onChange(state);
    },
  };
}
