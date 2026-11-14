export const relTime = (ts: number): string => {
  const diff = Date.now() - ts;
  const s = Math.floor(diff / 1000);
  if (s < 45) return "just now";
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ago`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ago`;
  const d = Math.floor(h / 24);
  if (d < 7) return `${d}d ago`;
  return new Date(ts).toLocaleDateString();
};

export const statusLabel = (status: string): string =>
  status === "queued" ? "Queued" : status === "starting" ? "Starting" : status === "cancelling" ? "Stopping" : status === "idle"
    ? "Idle"
    : status === "running"
      ? "Running"
      : status === "done"
        ? "Done"
        : status === "error"
          ? "Error"
          : "Stopped";

export const fmtDuration = (ms: number): string => {
  if (!Number.isFinite(ms) || ms < 0) return "";
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)}s`;
  const m = Math.floor(ms / 60_000);
  const s = Math.round((ms % 60_000) / 1000);
  return `${m}m ${s}s`;
};
