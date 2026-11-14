<script lang="ts">
  import { onMount } from "svelte";
  import { session } from "./lib/session.svelte";
  import TopBar from "./components/TopBar.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import CenterTabs from "./components/CenterTabs.svelte";
  import ChatView from "./components/ChatView.svelte";
  import EditorView from "./components/EditorView.svelte";
  import RightPanel from "./components/RightPanel.svelte";
  import SettingsModal from "./components/SettingsModal.svelte";
  import Onboarding from "./components/Onboarding.svelte";

  onMount(() => {
    void session.init();
    const openExternal = (event: MouseEvent): void => {
      if (!session.desktop || event.defaultPrevented || !(event.target instanceof Element)) return;
      const anchor = event.target.closest("a");
      if (!anchor || !/^https?:\/\//.test(anchor.href)) return;
      event.preventDefault();
      void session.openExternal(anchor.href);
    };
    document.addEventListener("click", openExternal);
    return () => document.removeEventListener("click", openExternal);
  });

  const showEditor = $derived(session.view === "editor" && !!session.activeFile);
  let retrying = $state(false);
  const retry = async (): Promise<void> => {
    retrying = true;
    try { await session.retryStartup(); }
    catch (error) { session.startupError = error instanceof Error ? error.message : String(error); }
    finally { retrying = false; }
  };
</script>

<div id="app" data-view={session.view}>
  <TopBar />

  <div class="body">
    <Sidebar />

    <section class="center">
      <CenterTabs />
      {#if showEditor}
        <EditorView />
      {:else}
        <ChatView />
      {/if}
    </section>

  {#if session.showRight}
    <RightPanel />
  {/if}
  </div>

  {#if session.onboardingOpen}
    <Onboarding />
  {/if}

  {#if !session.config || session.switchingWorkspace || session.startupError}
    <div class="startup" role="status">
      <h1>{session.startupError ? "Could not connect to Zee" : session.switchingWorkspace ? "Opening workspace…" : "Starting Zee…"}</h1>
      <p>{session.startupError ?? "Connecting to your local agent service."}</p>
      {#if session.startupError}
        {#if !session.desktop}
          <label class="service-address">
            Local service address
            <input aria-label="Local service address" bind:value={session.serviceAddress} spellcheck="false" autocomplete="off" onkeydown={(event) => { if (event.key === "Enter") void retry(); }} />
          </label>
        {/if}
        <button onclick={() => void retry()} disabled={retrying}>{retrying ? "Retrying…" : "Retry connection"}</button>
        {#if session.desktop}<button onclick={() => { session.startupError = null; void session.openWorkspace(); }}>Choose workspace</button>{/if}
      {/if}
    </div>
  {/if}

  {#if session.settingsOpen}
    <SettingsModal />
  {/if}

  {#if session.toast}
    <div class="toast">{session.toast}</div>
  {/if}
</div>

<style>
  .startup { position: fixed; inset: 38px 0 0; z-index: 1500; background: var(--canvas); display: flex; align-items: center; justify-content: center; flex-direction: column; padding: 48px; text-align: center; gap: 16px; }
  .startup h1 { font-size: 22px; }
  .startup p { color: var(--muted); max-width: 600px; overflow-wrap: anywhere; }
  .startup button { padding: 10px 18px; background: var(--surface-2); color: var(--text); border: 1px solid var(--border); border-radius: 8px; }
  .service-address { display: flex; flex-direction: column; gap: 8px; width: min(100%, 480px); text-align: left; font-size: 12px; color: var(--muted); }
  .service-address input { width: 100%; padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); color: var(--text); font-family: var(--mono); }
</style>
