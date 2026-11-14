<script lang="ts">
  interface Props { size?: number; wordmark?: boolean; flat?: boolean }
  let { size = 22, wordmark = false, flat = false }: Props = $props();
</script>

<span class="logo" class:flat>
  <img src="/zee.svg" width={size} height={size} alt="" aria-hidden="true" />
  {#if wordmark}<span class="wm">zee</span>{/if}
</span>

<style>
  .logo { display: inline-flex; align-items: center; gap: 8px; flex-shrink: 0; }
  .logo img { display: block; }
  .flat { gap: 10px; }
  .wm { font-weight: 650; font-size: 13px; letter-spacing: -0.1px; color: var(--text); }
</style>
