<script lang="ts">
  import { GitBranch, Paperclip, Gauge, User, Info, CircleCheck } from "@lucide/svelte";
  import { requiredCheckIds, session, harnessOf, harnessName } from "../lib/session.svelte";
  import { fmtTokens, contextUsed, contextPct, usageTooltip } from "../lib/usage";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import ProviderIcon from "./ProviderIcon.svelte";
  import LiveStatus from "./LiveStatus.svelte";
  import Logo from "./Logo.svelte";
  import { isZeeKind, isActiveStatus } from "@zee/contracts";

  let scrollEl = $state<HTMLDivElement | null>(null);

  const thread = $derived(session.activeThread);
  const running = $derived(!!thread && isActiveStatus(thread.status));
  const isZee = $derived(!thread || isZeeKind(thread.kind));
  const sig = $derived.by(() => {
    const messages = thread?.messages ?? [];
    const last = messages[messages.length - 1];
    return messages.length * 1_000_000 + (last ? last.text.length + last.tools.length * 4 : 0);
  });

  const suggestions = [
    "Explain this codebase",
    "Find and fix a bug",
    "Add a feature",
    "Write tests",
  ];

  const setupNeeded = $derived(
    !!session.preflight &&
      (!session.preflight.onboardingDone ||
        session.preflight.checks.some(
          (c) => (requiredCheckIds as readonly string[]).includes(c.id) && !c.ok,
        ) ||
        session.preflight.checks.some((c) => c.fixable && !c.ok)),
  );

  $effect(() => {
    void sig;
    const el = scrollEl;
    if (!el) return;
    const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 140;
    if (nearBottom) el.scrollTop = el.scrollHeight;
  });
</script>

{#snippet hero()}
  <div class="chat-col" style="justify-content:center">
    <div class="center-hero">
      <Logo flat size={44} />
      <div class="h1">What should we build?</div>
      <div class="sub">
        Describe a task and Zee dispatches it to an agent in its own git worktree, so parallel agents never collide.
      </div>
      <div class="hero-chips">
        {#each suggestions as s (s)}
          <button class="hero-chip" onclick={() => session.suggest(s)}>{s}</button>
        {/each}
      </div>
      {#if setupNeeded}
        <button class="setup-cta" onclick={() => void session.startOnboarding()}>
          <CircleCheck size={14} /> Finish setup
        </button>
      {/if}
    </div>
  </div>
{/snippet}

<div class="chat">
  {#if thread}
    <div class="chat-head">
      <span
        class="sdot"
        class:run={isActiveStatus(thread.status)}
        class:stop={thread.status === "stopped"}
        class:err={thread.status === "error"}
      ></span>
      <span class="title" title={thread.title}>{thread.title}</span>
      <span class="meta">
        <span class="pill">
          <ProviderIcon id={thread.harness} color={harnessOf(thread.harness)?.color} size={12} />
          <span class="txt">{harnessName(thread.harness)}</span>
          <span class="msep">·</span>
          <span class="txt">{thread.model}</span>
        </span>
        {#if thread.branch}
          <span class="pill" title="Isolated worktree branch">
            <GitBranch size={11} />
            <span class="txt">{thread.branch}</span>
          </span>
        {/if}
        {#if thread.usage}
          <span class="pill usage" title={usageTooltip(thread.usage)}>
            <Gauge size={11} />
            <span class="txt">
              {fmtTokens(contextUsed(thread.usage))}{thread.usage.contextLimit
                ? `/${fmtTokens(thread.usage.contextLimit)}`
                : " tok"}{contextPct(thread.usage) !== null ? ` · ${contextPct(thread.usage)}%` : ""}
            </span>
          </span>
        {/if}
      </span>
    </div>
    {#if running}
      <LiveStatus {thread} />
    {/if}
  {/if}

  <div class="chat-scroll" bind:this={scrollEl}>
    {#if !thread}
      {@render hero()}
    {:else if isZeeKind(thread.kind) && thread.messages.length === 0}
      {@render hero()}
    {:else if thread.messages.length === 0}
      <div class="chat-col" style="justify-content:center">
        <div class="center-hero">
          <div class="h1">Working…</div>
          <div class="sub">Waiting for the first event from {harnessName(thread.harness)}.</div>
        </div>
      </div>
    {:else}
      <div class="chat-col">
        {#if thread.prompt && !thread.messages.some((m) => m.role === "user")}
          <div class="mrow user">
            <div class="user-req">
              <div class="ububble">{thread.prompt}</div>
              {#if thread.attachments?.length}
                <div class="req-atts">
                  {#each thread.attachments as a (a.name)}
                    <span class="req-att" title={`${a.name} · ${a.mime}`}>
                      <Paperclip size={11} />
                      <span class="rat">{a.name}</span>
                    </span>
                  {/each}
                </div>
              {/if}
            </div>
            {#if isZeeKind(thread.kind)}
              <span class="av av-user" title="You"><User size={14} /></span>
            {:else}
              <span class="av av-user" title="Zee"><Logo flat size={18} /></span>
            {/if}
          </div>
        {/if}
        {#each thread.messages as message, i (message.id)}
          <Message
            {message}
            {thread}
            running={running && i === thread.messages.length - 1}
            showAvatar={i === 0 || thread.messages[i - 1]?.role !== message.role}
          />
        {/each}
        {#if running && thread.messages[thread.messages.length - 1]?.role !== "assistant"}
          <div class="mrow asst">
            {#if isZeeKind(thread.kind)}
              <span class="av av-asst" title="Zee"><Logo flat size={18} /></span>
            {:else}
              <span class="av av-asst" title={harnessName(thread.harness)}>
                <ProviderIcon id={thread.harness} color={harnessOf(thread.harness)?.color} size={16} />
              </span>
            {/if}
            <div class="msg asst">
              <div class="working-line"><span class="dots"><i></i><i></i><i></i></span> working…</div>
            </div>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  {#if thread?.pendingTurns?.length}
    <div class="pending-instructions" aria-live="polite">
      <strong>{thread.pendingTurns.length} queued instruction{thread.pendingTurns.length === 1 ? "" : "s"}</strong>
      {#each thread.pendingTurns as turn (turn.id)}<div>{turn.text}</div>{/each}
    </div>
  {/if}

  {#if isZee}
    <Composer />
  {:else}
    <div class="ro-note">
      <Info size={13} />
      <span>Read-only view of the Zee ↔ agent exchange. Give this agent instructions from the Zee chat.</span>
    </div>
  {/if}
</div>

<style>
  .pending-instructions { padding: 12px 24px; font-size: 12px; border-top: 1px solid var(--border); color: var(--muted); max-height: 140px; overflow: auto; }
  .pending-instructions div { padding-top: 6px; white-space: pre-wrap; overflow-wrap: anywhere; }
  .setup-cta {
    margin-top: 6px;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 7px 14px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 12.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .setup-cta:hover {
    filter: brightness(1.1);
  }
  .working-line {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--faint);
    font-size: 12.5px;
  }
  .dots {
    display: inline-flex;
    gap: 3px;
  }
  .dots i {
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--accent);
    animation: blink 1.2s infinite ease-in-out both;
  }
  .dots i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .dots i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes blink {
    0%,
    80%,
    100% {
      opacity: 0.25;
    }
    40% {
      opacity: 1;
    }
  }
</style>
