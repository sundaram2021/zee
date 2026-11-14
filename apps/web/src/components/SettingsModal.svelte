<script lang="ts">
  import { Blocks, Plug, Sparkles, Download, ExternalLink } from "@lucide/svelte";
  import { session, type SettingsSection } from "../lib/session.svelte";
  import { explainError } from "../lib/errorHints";
  import ProviderIcon from "./ProviderIcon.svelte";

  const sections: Array<{ id: SettingsSection; label: string; icon: typeof Blocks }> = [
    { id: "harnesses", label: "Harnesses", icon: Blocks },
    { id: "mcp", label: "MCP Servers", icon: Plug },
    { id: "skills", label: "Skills", icon: Sparkles },
    { id: "updates", label: "Updates", icon: Download },
    { id: "setup", label: "Setup", icon: Blocks },
  ];
  const onToggle = (target: "harness" | "mcp" | "skill", id: string, enabled: boolean): void => {
    void session.toggle(target, id, enabled);
  };

  let testFor = $state<string | null>(null);
  let testToolName = $state("");
  let testArgs = $state("{}");
  let testResult = $state<string | null>(null);
  let testBusy = $state(false);
  let callbackUrl = $state("");
  let installBusy = $state(false);

  $effect(() => {
    void session.refreshAntigravity();
  });

  const install = async (): Promise<void> => {
    installBusy = true;
    try {
      await session.installAntigravity();
    } finally {
      installBusy = false;
    }
  };

  const toggleTest = (name: string): void => {
    testFor = testFor === name ? null : name;
    testToolName = "";
    testArgs = "{}";
    testResult = null;
  };

  const runTest = async (server: string): Promise<void> => {
    testBusy = true;
    testResult = null;
    try {
      const args = JSON.parse(testArgs || "{}") as Record<string, unknown>;
      testResult = await session.testTool(server, testToolName, args);
    } catch (err) {
      testResult = err instanceof Error ? err.message : String(err);
    } finally {
      testBusy = false;
    }
  };

  const prettyResult = (text: string): string => {
    try {
      return JSON.stringify(JSON.parse(text), null, 2);
    } catch {
      return text;
    }
  };
</script>

<div
  class="modal-overlay"
  role="presentation"
  onclick={(e) => e.target === e.currentTarget && session.closeSettings()}
>
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="settingsTitle" tabindex="-1">
    <div class="modal-head">
      <strong id="settingsTitle">Settings</strong>
      <span class="sub">Harnesses, MCP servers, skills and updates</span>
      <div class="spacer"></div>
      <button class="btn" onclick={() => session.closeSettings()}>Close</button>
    </div>
    <div class="modal-body">
      <nav class="settings-nav">
        {#each sections as section (section.id)}
          <button class:active={session.settingsSection === section.id} onclick={() => (session.settingsSection = section.id)}>
            <section.icon size={14} />
            {section.label}
          </button>
        {/each}
      </nav>
      <div class="settings-main">
        {#if session.settingsSection === "harnesses"}
          <h3>Harnesses</h3>
          <div class="sub">Agent runtimes Zee connects to.</div>
          {#each session.config?.harnesses ?? [] as h (h.id)}
            <div class="srow">
              <ProviderIcon id={h.id} color={h.color} size={24} />
              <div class="grow">
                <div class="name">{h.name}</div>
                <div class="detail">{h.detail}</div>
              </div>
              <span class="badge" class:ok={h.status === "connected"}>{h.status}</span>
              <label class="switch"><input type="checkbox" aria-label={`Enable ${h.name}`} checked={h.enabled} onchange={(e) => onToggle("harness", h.id, e.currentTarget.checked)} /><span class="slider"></span></label>
            </div>
            {#if h.id === "antigravity" && session.antigravity}
              <div class="test-panel">
                {#if !session.antigravity.installed}
                  <div class="row">
                    <button class="btn" disabled={installBusy} onclick={() => void install()}>
                      {installBusy ? "Installing…" : "Install Antigravity agent"}
                    </button>
                    <span class="detail">Downloads the official Antigravity ACP agent (~120 MB).</span>
                  </div>
                {:else if !session.antigravity.signedIn || session.antigravityAuthUrl}
                  <div class="row">
                    <button class="btn" onclick={() => void session.signInAntigravity()}>Sign in with Google</button>
                  </div>
                  {#if session.antigravityAuthUrl}
                    <div class="detail">
                      Open the link, approve access, then paste the final redirect URL below.
                    </div>
                    <a class="search" href={session.antigravityAuthUrl} target="_blank" rel="noreferrer">
                      <ExternalLink size={12} /> Open Google sign-in
                    </a>
                    <div class="test-fields">
                      <input class="search" bind:value={callbackUrl} placeholder="http://127.0.0.1:…/?code=…" />
                    </div>
                    <div class="row">
                      <button
                        class="btn"
                        disabled={!callbackUrl.trim()}
                        onclick={() => void session.completeAntigravitySignIn(callbackUrl)}
                      >
                        Complete sign-in
                      </button>
                      <button class="btn" onclick={() => void session.cancelAntigravitySignIn()}>Cancel</button>
                      <button class="btn" onclick={() => void session.refreshAntigravity()}>Re-check sign-in</button>
                    </div>
                  {/if}
                {:else}
                  <div class="detail">Signed in. Antigravity models are ready to run.</div>
                  <button class="btn" onclick={() => void session.signInAntigravity()}>Reconnect Google account</button>
                {/if}
              </div>
            {/if}
          {/each}
        {:else if session.settingsSection === "mcp"}
          <h3>MCP Servers</h3>
          <button class="btn" onclick={() => void session.rescanMcp()}>Rescan configurations</button>
          <div class="sub">
            {(session.config?.mcp ?? []).filter((s) => s.enabled).length} of {(session.config?.mcp ?? []).length} enabled.
            Only servers shared with agents add their tool schemas to every request.
          </div>
          {#each session.config?.mcp ?? [] as s (s.name)}
            {@const mcpError = s.status === "error" && s.error ? explainError(s.error) : null}
            {@const schemaTokens = Math.round((s.schemaChars ?? 0) / 4)}
            <div class="srow">
              <div class="grow">
                <div class="name">
                  {s.name}
                  <span class="badge" class:ok={s.status === "connected"} class:warn={s.status === "error"}>{s.status}</span>
                </div>
                <div class="detail">
                  {s.transport} · {s.source} · {s.detail}{s.tools.length ? ` · ${s.tools.length} tools` : ""}{schemaTokens
                    ? ` · ~${schemaTokens.toLocaleString()} tokens`
                    : ""}
                </div>
                {#if mcpError}
                  <div class="mcp-error">{mcpError.title} — {mcpError.hint}</div>
                {/if}
                <label class="route-toggle">
                  <input
                    type="checkbox"
                    checked={s.route ?? false}
                    disabled={!s.enabled}
                    onchange={(e) => void session.setMcpRoute(s.name, e.currentTarget.checked)}
                  />
                  Share with Zee and agents
                </label>
                {#if s.route && schemaTokens > 20000}
                  <div class="mcp-warn">
                    Large tool schema — adds roughly {schemaTokens.toLocaleString()} tokens to every agent request.
                  </div>
                {/if}
              </div>
              {#if s.status === "connected"}
                <button class="btn" onclick={() => toggleTest(s.name)}>Test</button>
              {/if}
              <label class="switch">
                <input type="checkbox" checked={s.enabled} onchange={(e) => onToggle("mcp", s.name, e.currentTarget.checked)} />
                <span class="slider"></span>
              </label>
            </div>
            {#if testFor === s.name}
              <div class="test-panel">
                <div class="test-fields">
                  <input class="search" list="tools-{s.name}" bind:value={testToolName} placeholder="tool name" />
                  <datalist id="tools-{s.name}">
                    {#each s.tools as t (t)}<option value={t}></option>{/each}
                  </datalist>
                  <textarea class="test-args" bind:value={testArgs} placeholder={'{"key":"value"}'}></textarea>
                </div>
                <div class="row">
                  <button class="btn" disabled={testBusy || !testToolName.trim()} onclick={() => void runTest(s.name)}>Run tool</button>
                </div>
                {#if testResult !== null}
                  <pre class="test-out">{prettyResult(testResult)}</pre>
                {/if}
              </div>
            {/if}
          {/each}
        {:else if session.settingsSection === "skills"}
          <h3>Skills</h3>
          <div class="sub">Enabled skills are injected as the agent system prompt.</div>
          {#each session.config?.skills ?? [] as s (s.name)}
            <div class="srow">
              <div class="grow">
                <div class="name">{s.name}</div>
                <div class="detail">{s.description || s.path}</div>
              </div>
              <label class="switch"><input type="checkbox" aria-label={`Enable skill ${s.name}`} checked={s.enabled} onchange={(e) => onToggle("skill", s.name, e.currentTarget.checked)} /><span class="slider"></span></label>
            </div>
          {/each}
        {:else if session.settingsSection === "setup"}
          <h3>Setup</h3>
          <div class="sub">Environment and workspace status, re-verified on demand.</div>
          {#each session.preflight?.checks ?? [] as check (check.id)}
            <div class="srow">
              <div class="grow">
                <div class="name">
                  {check.label}
                  <span class="badge" class:ok={check.ok} class:warn={!check.ok}>{check.ok ? "ok" : "attention"}</span>
                </div>
                <div class="detail">{check.detail}</div>
              </div>
              {#if check.fixable && !check.ok}
                <button class="btn" onclick={() => void session.applySetupFix("init-repo")}>Initialize repository</button>
              {/if}
            </div>
          {/each}
          <div class="row" style="margin-top:12px">
            <button class="btn" onclick={() => void session.recheckEnvironment()}>Re-check environment</button>
            <button class="btn primary" onclick={() => void session.startOnboarding()}>Re-run setup</button>
          </div>
        {:else}
          <h3>Updates</h3>
          <div class="sub">Zee can check for new releases and install them automatically.</div>
          <div class="srow">
            <div class="grow">
              <div class="name">Install updates automatically</div>
              <div class="detail">Check for a newer stable release at startup and install it.</div>
            </div>
            <label class="switch">
              <input
                type="checkbox"
                checked={session.config?.updates.autoUpdate ?? true}
                onchange={(e) => void session.setUpdateSettings({ autoUpdate: e.currentTarget.checked })}
              />
              <span class="slider"></span>
            </label>
          </div>
          <div class="srow">
            <div class="grow">
              <div class="name">Developer Settings</div>
              <div class="detail">Include prerelease, nightly, and dev builds. Off by default.</div>
            </div>
            <label class="switch">
              <input
                type="checkbox"
                checked={session.config?.updates.developerSettings ?? false}
                disabled={!(session.config?.updates.autoUpdate ?? true)}
                onchange={(e) =>
                  void session.setUpdateSettings({ developerSettings: e.currentTarget.checked })}
              />
              <span class="slider"></span>
            </label>
          </div>
        {/if}
      </div>
    </div>
  </div>
</div>
