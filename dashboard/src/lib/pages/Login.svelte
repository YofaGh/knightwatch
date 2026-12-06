<script>
  import { auth } from "../api.js";
  import { loginErrorMessage } from "../data/login.js";

  let { onLogin, onBack = null } = $props();

  let username = $state("");
  let password = $state("");
  let error = $state("");
  let loading = $state(false);

  async function handleSubmit(e) {
    e.preventDefault();
    if (!username || !password) {
      error = "Username and password are required.";
      return;
    }
    loading = true;
    error = "";
    try {
      const r = await fetch("/api/auth/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ username, password }),
      });
      if (!r.ok) {
        error = loginErrorMessage(r.status);
        return;
      }
      const { token } = await r.json();
      auth.login(token);
      onLogin();
    } catch {
      error = "Could not reach the server.";
    } finally {
      loading = false;
    }
  }
</script>

<main class="login">
  <form class="card" onsubmit={handleSubmit}>
    <img src="/logo.webp" alt="" width="96" height="133" />
    <h1>Knightwatch</h1>
    <p class="dim">Sign in to continue</p>

    <label>
      <span>Username</span>
      <input class="input" type="text" autocomplete="username" bind:value={username} disabled={loading} />
    </label>
    <label>
      <span>Password</span>
      <input class="input" type="password" autocomplete="current-password" bind:value={password} disabled={loading} />
    </label>

    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <div class="actions">
      <button class="btn primary" type="submit" disabled={loading}>
        {loading ? "Signing in" : "Sign in"}
      </button>
      {#if onBack}
        <button class="btn" type="button" onclick={onBack}>Back</button>
      {/if}
    </div>
  </form>
</main>

<style>
  .login {
    height: 100dvh;
    overflow-y: auto;
    display: flex;
    padding: 24px 16px;
  }

  .card {
    margin: auto;
    width: 100%;
    max-width: 340px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 28px 24px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }

  img {
    display: block;
    width: 96px;
    height: auto;
    align-self: center;
  }

  h1 {
    font-size: 22px;
    font-weight: 600;
    text-align: center;
    margin-top: 4px;
  }

  .card > .dim {
    text-align: center;
    margin-bottom: 6px;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  label span {
    font-weight: 500;
  }

  .input {
    width: 100%;
    min-height: 38px;
  }

  .error {
    color: var(--negative);
  }

  .actions {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 6px;
  }

  .primary {
    min-height: 38px;
    background: var(--text);
    border-color: var(--text);
    color: #131217;
    font-weight: 600;
  }

  .primary:hover:not(:disabled) {
    background: #dcdce0;
    border-color: #dcdce0;
  }
</style>
