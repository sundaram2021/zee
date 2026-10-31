<script lang="ts">
  interface Props {
    size?: number;
    wordmark?: boolean;
    flat?: boolean;
  }
  let { size = 22, wordmark = false, flat = false }: Props = $props();

  const gid = `zee-${Math.random().toString(36).slice(2, 8)}`;
</script>

{#snippet mark(scale: number)}
  <svg width={size * scale} height={size * scale} viewBox="0 0 512 512" fill="none" aria-hidden="true">
    <defs>
      <linearGradient id={gid} x1="148" y1="158" x2="364" y2="354" gradientUnits="userSpaceOnUse">
        <stop stop-color="#fde68a" />
        <stop offset="0.52" stop-color="#fb923c" />
        <stop offset="1" stop-color="#f43f5e" />
      </linearGradient>
    </defs>
    <path
      d="M148 158 H364 L148 354 H364"
      stroke="url(#{gid})"
      stroke-width="30"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
    <g fill="#0a0b0e" stroke="#fff7ed" stroke-width="10">
      <circle cx="148" cy="158" r="22" />
      <circle cx="364" cy="158" r="22" />
      <circle cx="148" cy="354" r="22" />
      <circle cx="364" cy="354" r="22" />
    </g>
    <circle cx="256" cy="256" r="26" fill="#fff7ed" />
    <circle cx="256" cy="256" r="11" fill="#f97316" />
  </svg>
{/snippet}

<span class="logo" style="--s:{size}px">
  {#if flat}
    {@render mark(1)}
  {:else}
    <span class="tile">{@render mark(0.72)}</span>
  {/if}
  {#if wordmark}<span class="wm">zee</span>{/if}
</span>

<style>
  .logo {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .tile {
    width: var(--s);
    height: var(--s);
    border-radius: calc(var(--s) * 0.28);
    background:
      radial-gradient(circle at 50% 42%, rgba(251, 146, 60, 0.24), transparent 62%),
      linear-gradient(180deg, #16181d, #0a0b0e);
    display: grid;
    place-items: center;
    box-shadow:
      0 2px 10px rgba(251, 146, 60, 0.22),
      0 0 0 1px rgba(255, 255, 255, 0.08) inset;
    flex-shrink: 0;
  }
  .wm {
    font-weight: 650;
    font-size: 13px;
    letter-spacing: -0.1px;
    color: var(--text);
  }
</style>
