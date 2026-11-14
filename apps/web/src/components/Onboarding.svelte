<script lang="ts">
  import { ArrowLeft, ChevronDown, Copy, FolderOpen, Loader2 } from "@lucide/svelte";
  import { session } from "../lib/session.svelte";
  import Logo from "./Logo.svelte";
  import ModelPicker from "./ModelPicker.svelte";

  let busy = $state(false);
  let cloneOpen = $state(false);
  let cloneUrl = $state("");
  let cloneParent = $state("");
  let showAll = $state(false);
  let error = $state("");
  let callback = $state("");

  const perform = async (action: () => Promise<unknown>): Promise<void> => {
    busy = true;
    error = "";
    try { await action(); } catch (err) { error = err instanceof Error ? err.message : String(err); }
    finally { busy = false; }
  };

  const current = $derived(session.config?.workspace ?? "");
  const workspaces = $derived.by(() => {
    const list = [...session.recentWorkspaces];
    if (current && !list.includes(current)) list.unshift(current);
    return list;
  });
  const visible = $derived(showAll ? workspaces : workspaces.slice(0, 3));

  const nameOf = (path: string): string => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
  const parentOf = (path: string): string => {
    const normalized = /^[A-Za-z]:\//.test(path) ? path.replace(/\//g, "\\") : path;
    const sep = normalized.includes("\\") ? "\\" : "/";
    const index = normalized.lastIndexOf(sep);
    return index > 0 ? normalized.slice(0, index) : normalized;
  };

  const openFolder = async (): Promise<void> => {
    busy = true;
    try {
      await session.openWorkspace();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  };

  const openRecent = async (path: string): Promise<void> => {
    busy = true;
    try {
      await session.openWorkspacePath(path);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  };

  const startClone = (): void => {
    cloneOpen = true;
    cloneParent = current ? parentOf(current) : "";
  };

  const pickParent = async (): Promise<void> => {
    const dir = await session.pickDirectory("Choose where to clone the repository");
    if (dir) cloneParent = dir;
  };

  const doClone = async (): Promise<void> => {
    if (!cloneUrl.trim() || !cloneParent.trim()) return;
    busy = true;
    try {
      const path = await session.cloneRepository(cloneUrl.trim(), cloneParent.trim());
      if (path) cloneOpen = false;
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  };
</script>

<div class="overlay">
  <div class="welcome">
    <div class="brand">
      <Logo flat size={54} />
      <span class="wordmark">zee</span>
    </div>

    <div class="steps" aria-label="Setup progress">
      <button class:chosen={session.onboardingStep === "workspace"} onclick={() => (session.onboardingStep = "workspace")}>1 · Workspace</button>
      <span>→</span>
      <button class:chosen={session.onboardingStep === "setup"} disabled={!current} onclick={() => (session.onboardingStep = "setup")}>2 · Ready to build</button>
    </div>
    {#if error || session.setupError}<div class="error" role="alert">{error || session.setupError}</div>{/if}

    {#if session.onboardingStep === "setup"}
      <h1>Set up your workspace</h1>
      <p class="intro">{current}</p>
      <div class="setup-card">
        <h2>Repository</h2>
        {#if !session.preflight}<p>Checking your environment…</p>{/if}
        {#each session.preflight?.checks.filter((c) => c.id === "git" || c.id === "repo") ?? [] as check (check.id)}
          <div class="check">
            <span class:ready={check.ok}>{check.ok ? "✓" : "!"}</span>
            <div><strong>{check.label}</strong><p>{check.detail}</p></div>
            {#if check.fixable && !check.ok}
              <button class="btn" disabled={busy} onclick={() => void perform(() => session.applySetupFix("init-repo"))}>Initialize repository</button>
            {/if}
          </div>
        {/each}
      </div>
      <div class="setup-card">
        <h2>Choose an agent runtime</h2>
        <p class="intro">Either harness can run Zee and isolated agents. Set up one to get started.</p>
        {#each session.config?.harnesses ?? [] as harness (harness.id)}
          <div class="check">
            <span class:ready={harness.enabled && harness.status === "connected"}>{harness.status === "connected" ? "✓" : "!"}</span>
            <div><strong>{harness.name}</strong><p>{harness.detail}</p></div>
            <label class="enable"><input type="checkbox" checked={harness.enabled} onchange={(e) => { const checked = e.currentTarget.checked; void perform(() => session.toggle("harness", harness.id, checked)); }} /> Enabled</label>
          </div>
          {#if harness.id === "opencode" && harness.status !== "connected"}
            <p>Install OpenCode from <a href="https://opencode.ai" target="_blank" rel="noreferrer">opencode.ai</a>, then re-check the environment.</p>
          {/if}
          {#if harness.id === "antigravity" && session.antigravity}
            {#if !session.antigravity.installed}
              <button class="btn" disabled={busy} onclick={() => void perform(() => session.installAntigravity())}>Install Antigravity agent</button>
            {:else if !session.antigravity.signedIn || session.antigravityAuthUrl}
              <button class="btn" disabled={busy} onclick={() => void perform(() => session.signInAntigravity())}>Sign in with Google</button>
              {#if session.antigravityAuthUrl}
                <p><a href={session.antigravityAuthUrl} target="_blank" rel="noreferrer">Open Google sign-in ↗</a></p>
                <p>After approval, re-check sign-in. If the browser could not complete the redirect, paste its final URL here.</p>
                <input class="input" aria-label="Google sign-in callback URL" bind:value={callback} placeholder="http://127.0.0.1:…/?code=…&state=…" />
                <div class="clone-actions">
                  <button class="btn" disabled={busy || !callback.trim()} onclick={() => void perform(() => session.completeAntigravitySignIn(callback))}>Complete sign-in</button>
                  <button class="btn" disabled={busy} onclick={() => void perform(() => session.cancelAntigravitySignIn())}>Cancel sign-in</button>
                </div>
              {/if}
            {/if}
          {/if}
        {/each}
        <div class="model-row"><span>Model for Zee and new agents</span><ModelPicker /></div>
      </div>
      <div class="setup-card">
        <h2>Your tools</h2>
        <p>Existing OpenCode and Antigravity MCP configurations are imported. Choose which servers Zee and its agents can use in Settings.</p>
        <div class="clone-actions">
          <button class="btn" onclick={() => { session.settingsSection = "mcp"; session.openSettings(); }}>Configure MCP servers</button>
          <button class="btn" onclick={() => { session.settingsSection = "skills"; session.openSettings(); }}>Choose skills</button>
        </div>
      </div>
      <div class="clone-actions">
        <button class="btn" disabled={busy} onclick={() => void perform(() => session.recheckEnvironment())}>Re-check environment</button>
        <button class="btn primary" disabled={busy || !session.setupReady} onclick={() => void perform(() => session.completeOnboarding())}>{busy ? "Working…" : "Start building"}</button>
      </div>
    {:else if cloneOpen}
      <div class="clone">
        <div class="clone-head">
          <button class="back" title="Back" onclick={() => (cloneOpen = false)}>
            <ArrowLeft size={15} />
          </button>
          <strong>Clone Repository</strong>
        </div>
        <label class="field">
          <span>Repository URL</span>
          <input
            class="input"
            bind:value={cloneUrl}
            placeholder="https://github.com/owner/repo.git"
            autocomplete="off"
            spellcheck="false"
          />
        </label>
        <label class="field">
          <span>Location</span>
          <div class="folder-row">
            <input class="input" bind:value={cloneParent} placeholder="Choose a folder…" />
            <button class="btn" onclick={() => void pickParent()}>Browse…</button>
          </div>
        </label>
        <div class="clone-actions">
          <button class="btn primary" disabled={busy || !cloneUrl.trim() || !cloneParent.trim()} onclick={() => void doClone()}>
            {#if busy}<span class="spin"><Loader2 size={15} /></span>{/if}
            Clone
          </button>
          <button class="btn" onclick={() => (cloneOpen = false)}>Cancel</button>
        </div>
      </div>
    {:else}
      <div class="actions">
        <button class="action primary" disabled={busy || !session.config} onclick={() => void (session.desktop ? openFolder() : openRecent(current))}>
          {#if busy}<span class="spin"><Loader2 size={17} /></span>{:else}<FolderOpen size={17} />{/if}
          {session.desktop ? "Open Folder" : "Use current workspace"}
        </button>
        <button class="action secondary" disabled={!session.desktop || busy} onclick={startClone}>
          <Copy size={16} />
          Clone Repository
        </button>
        {#if !session.desktop}<p class="intro">Browser development uses the local service workspace shown below. To change it, restart the sidecar with <code>ZEE_WORKSPACE</code> set to your folder.</p>{/if}
      </div>

      <div class="workspaces">
        <h2>Workspaces</h2>
        {#if visible.length === 0}
          <div class="empty">No workspaces yet. Open a folder to get started.</div>
        {:else}
          {#each visible as path (path)}
            <button class="ws" disabled={busy || (!session.desktop && path !== current)} onclick={() => void openRecent(path)}>
              <span class="ws-name">{nameOf(path)}</span>
              <span class="ws-path">{parentOf(path)}</span>
            </button>
          {/each}
          {#if workspaces.length > 3}
            <button class="showmore" onclick={() => (showAll = !showAll)}>
              {showAll ? "Show Less" : "Show More…"}
              <span class="chev" class:flip={showAll}><ChevronDown size={14} /></span>
            </button>
          {/if}
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  h1 { font-size: 23px; margin: 0 0 8px; }
  .intro { color: var(--muted); font-size: 13px; overflow-wrap: anywhere; }
  .steps { display: flex; align-items: center; gap: 12px; margin-bottom: 24px; color: var(--faint); }
  .steps button { background: none; color: var(--muted); border: 0; padding: 8px 0; }
  .steps .chosen { color: var(--accent); }
  .error { padding: 12px; border: 1px solid #a44; background: #a441; color: var(--text); border-radius: 8px; margin-bottom: 16px; overflow-wrap: anywhere; }
  .setup-card { padding: 20px; border: 1px solid var(--border); border-radius: 12px; margin: 12px 0; background: var(--surface); font-size: 13px; }
  .setup-card h2 { font-size: 15px; margin: 0 0 14px; }
  .setup-card p { color: var(--muted); line-height: 1.6; margin: 5px 0 12px; }
  .setup-card a { color: var(--accent); }
  .check { display: flex; align-items: center; gap: 12px; margin: 12px 0; }
  .check > div { flex: 1; }
  .check > span { color: #f6b26b; }
  .check > .ready { color: #71c994; }
  .enable { display: flex; gap: 6px; align-items: center; white-space: nowrap; color: var(--muted); }
  .model-row { display: flex; justify-content: space-between; align-items: center; margin-top: 20px; gap: 12px; }
  .overlay {
    position: fixed;
    inset: 38px 0 0 0;
    z-index: 60;
    background: var(--canvas);
    display: flex;
    justify-content: center;
    overflow: auto;
  }
  .welcome {
    width: min(600px, calc(100% - 48px));
    padding: 56px 0 64px;
    display: flex;
    flex-direction: column;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 34px;
    padding-left: 2px;
  }
  .wordmark {
    font-size: 21px;
    font-weight: 650;
    letter-spacing: -0.4px;
    color: var(--text);
  }
  .actions {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .action {
    width: 100%;
    height: 52px;
    border-radius: 9px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    font-size: 14.5px;
    font-weight: 600;
  }
  .action.primary {
    background: var(--accent);
    border: 1px solid transparent;
    color: var(--accent-fg);
  }
  .action.primary:hover {
    filter: brightness(1.06);
  }
  .action.secondary {
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text);
    font-weight: 500;
  }
  .action.secondary:hover {
    background: var(--overlay);
    border-color: var(--border);
  }
  .action:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .workspaces {
    margin-top: 38px;
  }
  .workspaces h2 {
    margin: 0 0 12px;
    font-size: 14.5px;
    font-weight: 650;
    color: var(--text);
  }
  .ws {
    width: 100%;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    text-align: left;
    padding: 12px 16px;
    margin-bottom: 8px;
    background: transparent;
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--text);
  }
  .ws:hover {
    background: var(--surface);
    border-color: var(--border);
  }
  .ws-name {
    font-size: 14.5px;
    color: var(--text);
  }
  .ws-path {
    font-size: 13px;
    color: var(--faint);
  }
  .showmore {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    width: 100%;
    margin-top: 12px;
    padding: 10px;
    background: transparent;
    border: 0;
    color: var(--faint);
    font-size: 13px;
  }
  .showmore:hover {
    color: var(--muted);
  }
  .chev {
    display: inline-flex;
    transition: transform 0.15s;
  }
  .chev.flip {
    transform: rotate(180deg);
  }
  .empty {
    font-size: 13px;
    color: var(--faint);
    padding: 10px 2px;
  }
  .clone {
    display: flex;
    flex-direction: column;
    gap: 16px;
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 20px;
    background: var(--surface);
  }
  .clone-head {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 15px;
    color: var(--text);
  }
  .back {
    width: 26px;
    height: 26px;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
  }
  .back:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 7px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .input {
    width: 100%;
    height: 38px;
    padding: 0 11px;
    background: var(--input);
    border: 1px solid var(--border-soft);
    border-radius: 8px;
    color: var(--text);
    font-size: 13px;
    outline: none;
  }
  .input::placeholder {
    color: var(--faint);
  }
  .input:focus {
    border-color: var(--accent);
  }
  .folder-row {
    display: flex;
    gap: 8px;
  }
  .folder-row .btn {
    height: 38px;
  }
  .clone-actions {
    display: flex;
    gap: 10px;
    padding-top: 4px;
  }
  .btn {
    background: var(--surface-2);
    border: 1px solid var(--border-soft);
    color: var(--muted);
    border-radius: 8px;
    padding: 7px 13px;
    font-size: 12.5px;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    white-space: nowrap;
  }
  .btn:hover {
    color: var(--text);
    background: var(--overlay);
  }
  .btn.primary {
    background: var(--accent);
    border-color: transparent;
    color: var(--accent-fg);
    font-weight: 600;
  }
  .btn.primary:hover {
    filter: brightness(1.06);
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .spin {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
