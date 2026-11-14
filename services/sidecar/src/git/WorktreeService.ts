import { mkdirSync, readdirSync } from "node:fs";
import path from "node:path";
import type { Checkpoint } from "@zee/contracts";
import { runCapture } from "../util/process.js";
import { createPullRequest, type PullRequestOptions } from "./gh.js";
import { worktreesDir, workspaceKey } from "../config/paths.js";

export interface WorktreeHandle {
  dir: string;
  branch: string;
  threadId?: string;
}

export interface AcquiredWorktree {
  threadId: string;
  handle: WorktreeHandle;
}

export class WorktreeService {
  private warmSlot: { threadId: string; handle: Promise<WorktreeHandle | null> } | null = null;
  private onWarmReady?: (handle: WorktreeHandle, threadId: string) => void;
  private warmStarted = false;

  constructor(
    private readonly workspace: string,
    private readonly root = path.join(worktreesDir, workspaceKey(workspace)),
  ) {}

  get rootDirectory(): string { return this.root; }

  startWarm(onReady?: (handle: WorktreeHandle, threadId: string) => void): void {
    this.warmStarted = true;
    if (onReady) this.onWarmReady = onReady;
    this.replenishWarm();
  }

  async stopWarm(): Promise<void> {
    this.warmStarted = false;
    this.onWarmReady = undefined;
    const slot = this.warmSlot;
    this.warmSlot = null;
    const handle = await slot?.handle.catch(() => null);
    if (handle) await this.remove(handle);
  }

  replenishWarm(): void {
    if (!this.warmStarted || this.warmSlot) return;
    const threadId = `th_${Math.random().toString(36).slice(2, 10)}`;
    const promise = this.create(threadId);
    this.warmSlot = { threadId, handle: promise };
    promise
      .then((handle) => {
        if (handle && this.onWarmReady) {
          this.onWarmReady(handle, threadId);
        }
      })
      .catch(() => {
        if (this.warmSlot?.threadId === threadId) {
          this.warmSlot = null;
        }
      });
  }

  async acquire(): Promise<AcquiredWorktree | null> {
    if (this.warmSlot) {
      const slot = this.warmSlot;
      this.warmSlot = null;
      if (this.warmStarted) this.replenishWarm();
      const handle = await slot.handle;
      if (handle) {
        return { threadId: slot.threadId, handle: { ...handle, threadId: slot.threadId } };
      }
    }
    const threadId = `th_${Math.random().toString(36).slice(2, 10)}`;
    const handle = await this.create(threadId);
    if (!handle) return null;
    if (this.warmStarted) this.replenishWarm();
    return { threadId, handle: { ...handle, threadId } };
  }

  private dir(threadId: string): string {
    return path.join(this.root, threadId.replace(/[^A-Za-z0-9_-]/g, ""));
  }

  handle(threadId: string): WorktreeHandle {
    const short = threadId.replace(/[^A-Za-z0-9]/g, "").slice(-8) || "agent";
    return { dir: this.dir(threadId), branch: `orch/${short}` };
  }

  list(): string[] {
    try {
      return readdirSync(this.root, { withFileTypes: true })
        .filter((entry) => entry.isDirectory() && entry.name.startsWith("th_"))
        .map((entry) => entry.name);
    } catch {
      return [];
    }
  }

  async create(threadId: string, base = "HEAD"): Promise<WorktreeHandle | null> {
    const inside = await runCapture("git", ["rev-parse", "--is-inside-work-tree"], { cwd: this.workspace });
    if (inside.failed || inside.stdout.trim() !== "true") return null;
    const head = await runCapture("git", ["rev-parse", "--verify", "HEAD"], { cwd: this.workspace });
    if (head.failed) return null;

    const { branch, dir } = this.handle(threadId);
    try {
      mkdirSync(this.root, { recursive: true });
    } catch {
      /* directory may already exist */
    }
    const res = await runCapture("git", ["worktree", "add", "-b", branch, dir, base], {
      cwd: this.workspace,
      timeoutMs: 30_000,
    });
    return res.failed ? null : { dir, branch };
  }

  async remove(handle: WorktreeHandle): Promise<void> {
    const owned = await this.registered();
    if (!owned.some((dir) => path.resolve(dir) === path.resolve(handle.dir))) {
      throw new Error("Worktree does not belong to this repository; nothing was removed.");
    }
    const res = await runCapture("git", ["worktree", "remove", "--force", handle.dir], {
      cwd: this.workspace,
    });
    if (res.failed) throw new Error(res.stderr || "Could not remove worktree");
    await runCapture("git", ["branch", "-D", handle.branch], { cwd: this.workspace });
  }

  async sweep(activeThreadIds: Iterable<string>): Promise<string[]> {
    const alive = new Set([...activeThreadIds].map((id) => id.replace(/[^A-Za-z0-9_-]/g, "")));
    if (this.warmSlot) {
      alive.add(this.warmSlot.threadId.replace(/[^A-Za-z0-9_-]/g, ""));
    }
    const removed: string[] = [];
    const owned = new Set((await this.registered()).map((dir) => path.resolve(dir)));
    for (const name of this.list()) {
      if (alive.has(name)) continue;
      if (!owned.has(path.resolve(this.dir(name)))) continue;
      const status = await runCapture("git", ["status", "--porcelain"], { cwd: this.dir(name) });
      if (status.failed || status.stdout.trim()) continue;
      const landed = await runCapture("git", ["merge-base", "--is-ancestor", this.handle(name).branch, "HEAD"], { cwd: this.workspace });
      if (landed.failed) continue;
      await this.remove(this.handle(name));
      removed.push(name);
    }
    await this.prune();
    return removed;
  }

  private async registered(): Promise<string[]> {
    const result = await runCapture("git", ["worktree", "list", "--porcelain", "-z"], { cwd: this.workspace });
    if (result.failed) return [];
    return result.stdout.split("\0").filter((line) => line.startsWith("worktree ")).map((line) => line.slice(9));
  }

  async prune(): Promise<void> {
    await runCapture("git", ["worktree", "prune"], { cwd: this.workspace });
  }

  async merge(branch: string): Promise<{ ok: boolean; output: string }> {
    const res = await runCapture("git", ["merge", "--no-edit", branch], {
      cwd: this.workspace,
      timeoutMs: 60_000,
    });
    return { ok: !res.failed, output: `${res.stdout}${res.stderr}`.trim() };
  }

  async log(dir: string, limit = 50): Promise<Checkpoint[]> {
    const res = await runCapture("git", ["log", "-n", String(limit), "--format=%h%x1f%s%x1f%ct"], {
      cwd: dir,
    });
    if (res.failed) return [];
    return res.stdout
      .split(/\r?\n/)
      .filter(Boolean)
      .map((line) => {
        const [sha = "", label = "", ts = "0"] = line.split("\x1f");
        return { sha, label, ts: Number(ts) * 1000 };
      });
  }

  async checkpoint(dir: string, message: string): Promise<{ ok: boolean; sha: string; output: string }> {
    const status = await runCapture("git", ["status", "--porcelain"], { cwd: dir });
    if (status.failed) return { ok: false, sha: "", output: status.stderr };
    if (!status.stdout.trim()) {
      const head = await runCapture("git", ["rev-parse", "--short", "HEAD"], { cwd: dir });
      return { ok: !head.failed, sha: head.stdout.trim(), output: "No uncommitted changes." };
    }
    const add = await runCapture("git", ["add", "-A"], { cwd: dir });
    if (add.failed) return { ok: false, sha: "", output: add.stderr.trim() };
    const commit = await runCapture("git", ["commit", "-m", message], { cwd: dir });
    if (commit.failed) return { ok: false, sha: "", output: `${commit.stdout}${commit.stderr}`.trim() };
    const sha = await runCapture("git", ["rev-parse", "--short", "HEAD"], { cwd: dir });
    return { ok: true, sha: sha.stdout.trim(), output: commit.stdout.trim() };
  }

  async restore(dir: string, sha: string): Promise<{ ok: boolean; output: string }> {
    const reset = await runCapture("git", ["reset", "--hard", sha], { cwd: dir });
    if (reset.failed) return { ok: false, output: `${reset.stdout}${reset.stderr}`.trim() };
    await runCapture("git", ["clean", "-fd"], { cwd: dir });
    return { ok: true, output: reset.stdout.trim() };
  }

  async push(dir: string, branch: string): Promise<{ ok: boolean; output: string }> {
    const res = await runCapture("git", ["push", "-u", "origin", branch], { cwd: dir, timeoutMs: 60_000 });
    return { ok: !res.failed, output: `${res.stdout}${res.stderr}`.trim() };
  }

  async createPullRequest(
    dir: string,
    options: PullRequestOptions,
  ): Promise<{ ok: boolean; output: string }> {
    return createPullRequest(dir, options);
  }
}
