import {
  isZeeKind,
  isActiveStatus,
  type AppConfig,
  type Attachment,
  type AttachmentMeta,
  type Checkpoint,
  type Command,
  type DomainEvent,
  type EventBody,
  type ModelRef,
  type MessageLevel,
  type ReadModel as ReadModelData,
  type ThreadView,
  type Usage,
} from "@zee/contracts";
import { mkdir, writeFile } from "node:fs/promises";
import { errMessage } from "./util/coerce.js";
import { join } from "node:path";
import { runtimeDir } from "./config/paths.js";
import { EventStore } from "./event/EventStore.js";
import { ReadModel } from "./event/ReadModel.js";
import type { Broadcaster } from "./Broadcaster.js";
import type { AdapterManager } from "./adapters/AdapterManager.js";
import type { HarnessAdapter, SessionHandle } from "./adapters/HarnessAdapter.js";
import type { ConfigService } from "./config/ConfigService.js";
import type { McpManager } from "./mcp/McpManager.js";
import type { SkillsLoader } from "./skills/SkillsLoader.js";
import type { WorktreeService } from "./git/WorktreeService.js";
import type { MemoryStore } from "./memory/MemoryStore.js";
import type { UpdateService } from "./updates/UpdateService.js";
import { uid, truncate } from "./util/ids.js";
import { parseAgentMentions, slugify, stripAgentMentions } from "./util/mentions.js";
import { logger } from "./util/logger.js";
import { settlesWithin } from "./util/abort.js";

const log = logger("zee");

const ZEE_THREAD_ID = "th_zee";

const ZEE_TOOL_NAMES =
  "zee_capabilities, zee_create_thread, zee_delegate_task, zee_task_status, zee_task_cancel, zee_thread_list, zee_thread_read, zee_thread_wait, zee_thread_interrupt, zee_send_message, zee_memory_write, zee_memory_search, zee_memory_list, zee_agent_registry";

const threadContext = (threadId: string, persistent: boolean): string => {
  const role = persistent
    ? "You are Zee, the lead agent of this workspace."
    : "You are a subagent in this workspace.";
  return (
    `${role} Your thread id is "${threadId}". ` +
    `You can orchestrate other agents through the "zee" MCP tools (${ZEE_TOOL_NAMES}). ` +
    `Use zee_delegate_task to hand off independent work to a child agent and wait for its result; ` +
    `pass parent_id="${threadId}" so the child is linked to this thread. ` +
    `When asked what an agent is doing or how it is going, answer in plain conversational prose: ` +
    `one or two sentences about its actual current activity. Never use headings, labels, bullet lists, ` +
    `or a status-report template.`
  );
};

interface Run {
  threadId: string;
  session: SessionHandle;
  executor: HarnessAdapter;
  harness: string;
  model: string;
  persistent: boolean;
  stopped: boolean;
  busy: boolean;
  lastUsage?: Usage;
  mcpRevision?: number;
}

interface PendingTurn { id?: string; text: string; attachments?: Attachment[] }

export interface ZeeDeps {
  cancellationGraceMs?: number;
  workspace: string;
  store: EventStore;
  readModel: ReadModel;
  adapters: AdapterManager;
  config: ConfigService;
  mcp: McpManager;
  skills: SkillsLoader;
  worktrees: WorktreeService;
  memory: MemoryStore;
  bus: Broadcaster;
  updates: UpdateService;
}

export class Zee {
  private readonly runs = new Map<string, Run>();
  private readonly deps: ZeeDeps;
  private zeeId: string | null = null;
  private readonly queued = new Map<string, PendingTurn[]>();
  private readonly tasks = new Map<string, Promise<void>>();
  private readonly cancelled = new Set<string>();
  private readonly stopping = new Set<string>();
  private readonly stopTasks = new Map<string, Promise<void>>();
  private readonly abortControllers = new Map<string, AbortController>();
  private shuttingDown = false;
  private readonly waiting = new Map<string, number>();
  private readonly idleTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private readonly maxConcurrent = Math.max(1, Math.min(64, Number(process.env.ZEE_MAX_CONCURRENT_AGENTS) || 8));

  constructor(deps: ZeeDeps) {
    this.deps = deps;
  }

  private emit(body: EventBody): DomainEvent {
    const event = this.deps.store.append(body);
    this.deps.readModel.apply(event);
    this.deps.bus.emit(event);
    return event;
  }

  private async publishConfig(): Promise<void> {
    const config = await this.deps.config.assemble();
    this.deps.readModel.setConfig(config);
    this.emit({ type: "config.changed", config });
  }

  async refreshConfig(): Promise<void> {
    await this.publishConfig();
  }

  async init(): Promise<void> {
    await this.deps.adapters.startAll();
    const config = await this.deps.config.assemble();
    this.deps.readModel.setConfig(config);
    this.emit({ type: "config.changed", config });
    for (const adapter of this.deps.adapters.list()) {
      this.emit({ type: "harness.status", harnessId: adapter.id, status: adapter.status });
    }
    for (const thread of this.deps.readModel.snapshot().threads) {
      if (isActiveStatus(thread.status)) {
        this.emit({ type: "agent.status", threadId: thread.id, status: "stopped" });
      }
      for (const turn of thread.pendingTurns ?? []) {
        this.system(thread.id, "Queued instruction interrupted by restart. Send it again to resume.", { details: turn.text });
        this.emit({ type: "turn.dequeued", threadId: thread.id, turnId: turn.id });
      }
    }
    this.ensureZee();
    this.deps.mcp.subscribe((server) => {
      this.emit({
        type: "mcp.status",
        name: server.name,
        status: server.status,
        tools: server.tools,
        ...(server.schemaChars !== undefined ? { schemaChars: server.schemaChars } : {}),
        ...(server.error ? { error: server.error } : {}),
      });
    });
    void this.deps.mcp.connectEnabled();
    this.deps.worktrees.startWarm();
    log.info("zee initialised");
  }

  private ensureZee(): void {
    const existing = this.deps.readModel.snapshot().threads.find((t) => isZeeKind(t.kind));
    if (existing) {
      this.zeeId = existing.id;
      return;
    }
    const config = this.deps.readModel.snapshot().config;
    this.zeeId = ZEE_THREAD_ID;
    this.emit({
      type: "thread.started",
      threadId: ZEE_THREAD_ID,
      title: "Zee",
      harness: config.model.harness || "opencode",
      model: config.model.id,
      kind: "zee",
    });
  }

  snapshot(): ReadModelData {
    return this.deps.readModel.snapshot();
  }

  capabilities(): {
    harnesses: { id: string; name: string; models: { id: string; name: string }[] }[];
    model: ModelRef;
  } {
    const config = this.deps.readModel.snapshot().config;
    return {
      model: config.model,
      harnesses: config.harnesses.filter((h) => h.enabled && h.status === "connected").map((h) => ({
        id: h.id,
        name: h.name,
        models: h.models.map((m) => ({ id: m.id, name: m.name })),
      })),
    };
  }

  async spawnThread(opts: {
    prompt: string;
    harness?: string;
    model?: string;
    parentId?: string;
  }): Promise<string> {
    const config = this.deps.readModel.snapshot().config;
    const harness = opts.harness?.trim() || config.model.harness;
    const model = opts.model?.trim() || (harness === config.model.harness ? config.model.id : config.harnesses.find((h) => h.id === harness)?.models[0]?.id ?? "");
    return this.startThread(opts.prompt, harness, model, opts.parentId);
  }

  threadView(threadId: string): ThreadView | undefined {
    return this.findThread(threadId);
  }

  listThreadViews(): ThreadView[] {
    return this.deps.readModel.snapshot().threads;
  }

  async interrupt(threadId: string): Promise<void> {
    await this.stopAgent(threadId);
  }

  async awaitThread(threadId: string, timeoutMs = 600_000): Promise<ThreadView | undefined> {
    const parent = this.findThread(threadId)?.parentId;
    if (parent) { this.waiting.set(parent, (this.waiting.get(parent) ?? 0) + 1); this.drain(); }
    try {
      const deadline = Date.now() + Math.max(0, timeoutMs);
      for (;;) {
        const view = this.findThread(threadId);
        if (!view) return undefined;
        if (!isActiveStatus(view.status)) return view;
        if (Date.now() >= deadline) return view;
        await new Promise((resolve) => setTimeout(resolve, 250));
      }
    } finally {
      if (parent) {
        const count = (this.waiting.get(parent) ?? 1) - 1;
        if (count) this.waiting.set(parent, count); else this.waiting.delete(parent);
      }
    }
  }

  replay(fromSeq: number): DomainEvent[] {
    return this.deps.store.since(fromSeq);
  }

  async listCheckpoints(threadId: string): Promise<Checkpoint[]> {
    const thread = this.findThread(threadId);
    if (!thread?.worktree) return [];
    return this.deps.worktrees.log(thread.worktree);
  }

  async createCheckpoint(
    threadId: string,
    label?: string,
  ): Promise<{ ok: boolean; sha: string; output: string }> {
    const thread = this.findThread(threadId);
    if (!thread?.worktree) return { ok: false, sha: "", output: "This thread has no isolated worktree." };
    if (isActiveStatus(thread.status)) throw new Error("Stop the agent before creating a checkpoint.");
    const message = label?.trim() || `checkpoint ${new Date().toISOString()}`;
    const res = await this.deps.worktrees.checkpoint(thread.worktree, message);
    this.system(
      threadId,
      res.ok ? `Checkpoint ${res.sha.slice(0, 7)} saved` : "Checkpoint failed",
      res.ok ? { details: message } : { level: "warning", details: res.output },
    );
    return res;
  }

  async restoreCheckpoint(threadId: string, sha: string): Promise<{ ok: boolean; output: string }> {
    const thread = this.findThread(threadId);
    if (!thread?.worktree) return { ok: false, output: "This thread has no isolated worktree." };
    if (isActiveStatus(thread.status)) throw new Error("Stop the agent before restoring a checkpoint.");
    if (!/^[0-9a-f]{7,40}$/i.test(sha)) throw new Error("Invalid checkpoint revision.");
    const res = await this.deps.worktrees.restore(thread.worktree, sha);
    this.system(
      threadId,
      res.ok ? `Restored worktree to ${sha.slice(0, 7)}.` : "Restore failed",
      res.ok ? {} : { level: "warning", details: res.output },
    );
    return res;
  }

  async landThread(
    threadId: string,
    options: { title?: string; body?: string; base?: string } = {},
  ): Promise<{ ok: boolean; output: string }> {
    const thread = this.findThread(threadId);
    if (!thread?.branch || !thread.worktree) {
      return { ok: false, output: "This thread has no isolated branch to land." };
    }
    const title = options.title?.trim() || thread.title;
    if (isActiveStatus(thread.status)) throw new Error("Stop the agent before landing its work.");
    const commit = await this.deps.worktrees.checkpoint(thread.worktree, title);
    if (!commit.ok) {
      this.system(threadId, "Commit failed", { level: "warning", details: commit.output });
      return { ok: false, output: commit.output };
    }
    const push = await this.deps.worktrees.push(thread.worktree, thread.branch);
    if (!push.ok) {
      this.system(threadId, "Push failed", { level: "warning", details: push.output });
      return { ok: false, output: push.output };
    }
    const pr = await this.deps.worktrees.createPullRequest(thread.worktree, {
      title,
      body: options.body,
      base: options.base,
    });
    const url = /https?:\/\/\S+/.exec(pr.output)?.[0];
    this.system(
      threadId,
      pr.ok
        ? url
          ? `Pull request created: ${url}`
          : "Pull request created"
        : "Pushed, but no pull request was created",
      { level: pr.ok ? "info" : "warning", details: pr.output },
    );
    return pr;
  }

  private system(
    threadId: string,
    text: string,
    opts: { level?: MessageLevel; details?: string } = {},
  ): void {
    const details = opts.details?.trim();
    this.emit({
      type: "message.appended",
      threadId,
      messageId: uid("m"),
      role: "system",
      text,
      ...(opts.level ? { level: opts.level } : {}),
      ...(details ? { details } : {}),
    });
  }

  async handle(command: Command): Promise<{ accepted: true }> {
    switch (command.kind) {
      case "StartThread":
        await this.startThread(command.prompt, command.harness, command.model, undefined, command.attachments);
        break;
      case "StopAgent":
        await this.stopAgent(command.threadId);
        break;
      case "SendMessage":
        await this.sendMessage(command.threadId, command.text, command.attachments);
        break;
      case "MarkRead":
        this.markRead(command.threadId);
        break;
      case "RetryThread":
        await this.retryThread(command.threadId, command.model);
        break;
      case "ForkThread":
        await this.forkThread(command.threadId);
        break;
      case "DiscardThread":
        await this.deleteThread(command.threadId);
        break;
      case "MergeThread":
        await this.mergeThread(command.threadId);
        break;
      case "ClearFinished":
        await this.clearFinished();
        break;
      case "ClearAll":
        await this.clearAll();
        break;
      case "SetModel":
        this.validateModel(command.model.harness, command.model.id);
        this.deps.config.setModel(command.model as ModelRef);
        await this.publishConfig();
        if (this.zeeId && !this.tasks.has(this.zeeId)) this.emit({ type: "thread.model.changed", threadId: this.zeeId, harness: command.model.harness, model: command.model.id });
        break;
      case "SetEnabled":
        await this.setEnabled(command.target, command.id, command.enabled);
        break;
      case "SetMcpRoute":
        this.deps.mcp.setRoute(command.name, command.route);
        await this.publishConfig();
        break;
      case "SetUpdateSettings":
        this.deps.config.setUpdateSettings({
          ...(command.autoUpdate !== undefined ? { autoUpdate: command.autoUpdate } : {}),
          ...(command.developerSettings !== undefined
            ? { developerSettings: command.developerSettings }
            : {}),
        });
        await this.publishConfig();
        void this.deps.updates
          .maybeCheckAndInstall()
          .catch((err) => log.warn("update check failed", err));
        break;
      case "SetOnboardingDone":
        this.deps.config.setOnboardingDone(command.done);
        break;
    }
    return { accepted: true };
  }

  private async startThread(
    prompt: string,
    harness: string,
    model: string,
    parentId?: string,
    attachments?: Attachment[],
    base?: string,
  ): Promise<string> {
    this.validateModel(harness, model);
    if (parentId) {
      if (!this.findThread(parentId)) throw new Error("Parent thread no longer exists.");
      let depth = 0;
      let parent = this.findThread(parentId);
      while (parent?.parentId) { if (++depth >= 8) throw new Error("Delegation depth limit reached."); parent = this.findThread(parent.parentId); }
    }
    const acquired = base ? null : await this.deps.worktrees.acquire();
    const threadId = acquired?.threadId ?? uid("th_");
    const worktree = acquired?.handle ?? (await this.deps.worktrees.create(threadId, base));
    if (!worktree) throw new Error("Could not create an isolated worktree. Open a Git repository with an initial commit, then re-check Setup.");
    const meta: AttachmentMeta[] = (attachments ?? []).map((a) => ({ name: a.name, mime: a.mime, size: Buffer.byteLength(a.data, "base64") }));
    this.emit({
      type: "thread.started",
      threadId,
      title: truncate(prompt),
      harness,
      model,
      prompt,
      ...(worktree ? { branch: worktree.branch, worktree: worktree.dir } : {}),
      ...(parentId ? { parentId } : {}),
      ...(meta.length ? { attachments: meta } : {}),
    });
    this.enqueue(threadId, { text: prompt, attachments });
    return threadId;
  }

  private validateModel(harness: string, model: string): HarnessAdapter {
    const config = this.deps.readModel.snapshot().config.harnesses.find((h) => h.id === harness);
    const executor = this.deps.adapters.executorFor(harness);
    if (!config?.enabled || !executor) throw new Error(`${config?.name ?? harness} is not ready. Enable it and finish setup in Settings.`);
    if (!model || !config.models.some((m) => m.id === model)) throw new Error("Select an available model for this harness.");
    return executor;
  }

  private enqueue(threadId: string, turn: PendingTurn): void {
    const queue = this.queued.get(threadId) ?? [];
    if (queue.length >= 50) throw new Error("This thread already has 50 queued instructions. Wait or stop it before sending more.");
    queue.push(turn);
    turn.id = uid("turn_");
    this.emit({ type: "turn.queued", threadId, turnId: turn.id, text: turn.text });
    this.queued.set(threadId, queue);
    if (!this.tasks.has(threadId)) this.emit({ type: "agent.status", threadId, status: "queued" });
    queueMicrotask(() => this.drain());
  }

  private drain(): void {
    if (this.shuttingDown) return;
    let active = [...this.tasks.keys()].filter((id) => id !== this.zeeId && !this.waiting.has(id)).length;
    for (const [threadId, queue] of this.queued) {
      if (!queue.length) { this.queued.delete(threadId); continue; }
      if (this.tasks.has(threadId) || this.stopping.has(threadId) || (threadId !== this.zeeId && active >= this.maxConcurrent)) continue;
      const turn = queue.shift()!;
      const controller = new AbortController();
      this.abortControllers.set(threadId, controller);
      this.cancelled.delete(threadId);
      if (threadId !== this.zeeId) active++;
      const task = this.executeTurn(threadId, turn, controller.signal).catch((error: unknown) => {
        if (!this.cancelled.has(threadId)) this.emit({ type: "agent.error", threadId, message: errMessage(error) });
      }).finally(() => {
        this.tasks.delete(threadId);
        this.abortControllers.delete(threadId);
        this.cancelled.delete(threadId);
        if (this.queued.get(threadId)?.length) this.emit({ type: "agent.status", threadId, status: "queued" });
        this.drain();
      });
      this.tasks.set(threadId, task);
    }
  }

  private async executeTurn(threadId: string, turn: PendingTurn, signal: AbortSignal): Promise<void> {
    signal.throwIfAborted();
    const thread = this.findThread(threadId);
    if (!thread) return;
    const persistent = isZeeKind(thread.kind);
    const earlierConversation = thread.messages.filter((m) => m.text.trim()).slice(-20).map((m) => `${m.role}: ${m.text}`).join("\n\n").slice(-12_000);
    if (turn.id) this.emit({ type: "turn.dequeued", threadId, turnId: turn.id });
    this.emit({ type: "message.appended", threadId, messageId: uid("m"), role: "user", text: turn.text, source: persistent ? "user" : "zee" });
    const selected = persistent ? this.deps.readModel.snapshot().config.model : { harness: thread.harness, id: thread.model };
    const executor = this.validateModel(selected.harness, selected.id);
    clearTimeout(this.idleTimers.get(threadId));
    this.idleTimers.delete(threadId);
    let run = this.runs.get(threadId);
    if (run && (run.harness !== selected.harness || run.mcpRevision !== this.deps.mcp.revision)) {
      await run.executor.disposeSession?.(run.session);
      await run.executor.disposeWorkspace?.(run.session.cwd);
      this.runs.delete(threadId);
      run = undefined;
    }
    this.emit({ type: "thread.model.changed", threadId, harness: selected.harness, model: selected.id });
    this.emit({ type: "agent.status", threadId, status: "starting" });
    const saved = turn.attachments?.length ? await this.saveAttachments(threadId, turn.attachments) : [];
    const resumed = !run && thread.messages.some((m) => m.role === "assistant");
    if (!run) {
      const session = await executor.startSession(thread.worktree ?? this.deps.workspace, persistent ? "zee" : "agents", signal);
      run = { threadId, executor, session, harness: selected.harness, model: selected.id, persistent, stopped: false, busy: false, mcpRevision: this.deps.mcp.revision };
      this.runs.set(threadId, run);
    }
    if (signal.aborted) {
      await executor.disposeSession?.(run.session);
      this.runs.delete(threadId);
      return;
    }
    run.model = selected.id;
    const history = resumed ? earlierConversation : "";
    this.emit({ type: "agent.status", threadId, status: "running" });
    await this.runTurn(run, history ? `Earlier conversation (context only):\n${history}\n\nCurrent instruction:\n${turn.text}` : turn.text, saved, signal);
    if (!persistent && this.runs.get(threadId) === run) {
      const timer = setTimeout(() => {
        if (this.tasks.has(threadId) || this.runs.get(threadId) !== run) return;
        this.runs.delete(threadId);
        this.idleTimers.delete(threadId);
        void executor.disposeSession?.(run.session);
      }, 5 * 60_000);
      timer.unref();
      this.idleTimers.set(threadId, timer);
    }
  }

  private async runTurn(
    run: Run,
    prompt: string,
    saved: { name: string; mime: string; data: string; size: number; path: string }[],
    signal: AbortSignal,
  ): Promise<void> {
    signal.throwIfAborted();
    const { threadId } = run;
    run.stopped = false;
    run.busy = true;

    const view = this.findThread(threadId);
    const memoryBlock =
      run.persistent && view ? this.deps.memory.render(view, this.listThreadViews()) : "";
    const system = [threadContext(threadId, run.persistent), memoryBlock, this.deps.skills.systemPrompt()]
      .filter(Boolean)
      .join("\n\n");

    const invocation = this.deps.skills.matchInvocation(prompt);
    const effectivePrompt = invocation
      ? `${invocation.body ? `# Skill: ${invocation.name}\n${invocation.body}\n\n` : ""}${invocation.prompt || prompt}`
      : prompt;
    if (invocation) {
      this.emit({ type: "message.appended", threadId, messageId: uid("m"), role: "system", text: `Invoking skill /${invocation.name}` });
    }

    let assistantId: string | null = null;
    const ensureAssistant = (): string => {
      if (!assistantId) {
        assistantId = uid("m");
        this.markUnread(threadId);
        this.emit({ type: "message.appended", threadId, messageId: assistantId, role: "assistant", text: "" });
      }
      return assistantId;
    };
    ensureAssistant();

    try {
      const options = {
        system,
        signal,
        ...(saved.length
          ? {
              attachments: saved.map((a) => ({
                name: a.name,
                mime: a.mime,
                data: a.data,
                path: a.path,
              })),
            }
          : {}),
      };
      for await (const evt of run.executor.sendTurn(run.session, effectivePrompt, run.model, options)) {
        if (run.stopped) break;
        switch (evt.kind) {
          case "system":
            this.emit({ type: "message.appended", threadId, messageId: uid("m"), role: "system", text: evt.text });
            assistantId = null;
            break;
          case "assistant":
            this.emit({ type: "message.delta", threadId, messageId: ensureAssistant(), delta: evt.text });
            break;
          case "reasoning":
            this.emit({ type: "message.reasoning", threadId, messageId: ensureAssistant(), delta: evt.text });
            break;
          case "tool":
            this.emit({ type: "tool.called", threadId, messageId: ensureAssistant(), callId: evt.callId, tool: evt.tool, args: evt.args });
            break;
          case "toolResult":
            this.emit({
              type: "tool.result",
              threadId,
              callId: evt.callId,
              ok: evt.ok,
              result: evt.result,
              ...(evt.truncated ? { truncated: true } : {}),
            });
            break;
          case "usage":
            run.lastUsage = evt.usage;
            this.emit({ type: "usage.updated", threadId, usage: evt.usage });
            break;
          case "error":
            this.markUnread(threadId);
            this.emit({ type: "agent.error", threadId, message: evt.message });
            run.stopped = true;
            break;
          case "done":
            this.emit({ type: "turn.completed", threadId });
            this.emit({ type: "agent.status", threadId, status: run.persistent ? "idle" : "done" });
            break;
        }
      }
    } catch (err) {
      if (!signal.aborted && !run.stopped) {
        this.markUnread(threadId);
        this.emit({ type: "agent.error", threadId, message: errMessage(err) });
      }
    } finally {
      if (run.persistent && !run.stopped) {
        await this.maybeCompact(run, signal);
        this.compactMemory();
      }
      run.busy = false;
      if (!run.stopped && this.findThread(threadId)?.status === "running") this.emit({ type: "agent.status", threadId, status: run.persistent ? "idle" : "done" });
    }
  }

  private async maybeCompact(run: Run, signal: AbortSignal): Promise<void> {
    const usage = run.lastUsage;
    if (!usage) return;
    const used =
      usage.total ??
      usage.input + usage.output + (usage.reasoning ?? 0) + (usage.cacheRead ?? 0) + (usage.cacheWrite ?? 0);
    const limit = usage.contextLimit;
    if (!limit || used < limit * 0.7) return;
    run.lastUsage = undefined;
    const compacted = run.executor.compact
      ? await run.executor.compact(run.session, run.model).catch(() => false)
      : false;
    if (signal.aborted) return;
    if (compacted) {
      this.system(run.threadId, "Compacted the conversation to free context.", { level: "info" });
      return;
    }
    await run.executor.disposeSession?.(run.session);
    run.session = await run.executor.startSession(run.session.cwd, run.persistent ? "zee" : "agents", signal);
    this.system(run.threadId, "Started a fresh session to free context. Earlier work is preserved in memory.", {
      level: "info",
    });
  }

  private markUnread(threadId: string): void {
    if (threadId === this.zeeId) return;
    const thread = this.findThread(threadId);
    if (!thread || thread.unread) return;
    this.emit({ type: "thread.unread", threadId });
  }

  private markRead(threadId: string): void {
    const thread = this.findThread(threadId);
    if (!thread?.unread) return;
    this.emit({ type: "thread.read", threadId });
  }

  private compactMemory(): void {
    const thread = this.zeeId ? this.findThread(this.zeeId) : undefined;
    if (!thread) return;
    this.deps.memory.compact(thread.messages);
    this.deps.memory.syncAgents(this.listThreadViews());
  }

  memoryWrite(text: string, tags: string[] = []): string {
    const note = this.deps.memory.writeNote(text, tags, "zee");
    const tagText = note.tags.length ? ` (tags: ${note.tags.join(", ")})` : "";
    return `Saved to memory${tagText}: "${note.text}"`;
  }

  memorySearch(query: string, limit = 10): string {
    const notes = this.deps.memory.search(query, limit);
    if (!notes.length) return `No memories matched "${query}".`;
    const rows = notes.map((note) => {
      const tags = note.tags.length ? ` [${note.tags.join(", ")}]` : "";
      return `• ${note.text.slice(0, 240)}${tags}`;
    });
    return `Found ${notes.length} ${notes.length === 1 ? "memory" : "memories"} for "${query}":\n${rows.join("\n")}`;
  }

  memoryList(limit = 20): string {
    const notes = this.deps.memory.snapshot().notes.slice(-limit);
    if (!notes.length) return "No memories yet.";
    const rows = notes.map((note) => {
      const tags = note.tags.length ? ` [${note.tags.join(", ")}]` : "";
      return `• ${note.text.slice(0, 240)}${tags}`;
    });
    return `${notes.length} recent ${notes.length === 1 ? "memory" : "memories"}:\n${rows.join("\n")}`;
  }

  agentRegistry(): string {
    const threads = this.listThreadViews().filter((thread) => !isZeeKind(thread.kind));
    if (!threads.length) return "No agents yet.";
    const titles = new Map(threads.map((thread) => [thread.id, thread.title]));
    const shown = threads.slice(-20);
    const rows = shown.map((thread) => {
      const last = [...thread.messages].reverse().find((m) => m.role === "assistant" && m.text.trim());
      const parent = thread.parentId
        ? ` — child of "${titles.get(thread.parentId) ?? "another agent"}"`
        : "";
      const tail = last ? `\n  latest: ${last.text.replace(/\s+/g, " ").slice(0, 120)}` : "";
      return `• "${truncate(thread.title, 80)}" [${thread.status}]${parent}\n  id: ${thread.id}${tail}`;
    });
    const more = threads.length > shown.length ? `\n… and ${threads.length - shown.length} older` : "";
    return `${threads.length} ${threads.length === 1 ? "agent" : "agents"}:\n${rows.join("\n")}${more}`;
  }

  async sendMessage(
    threadId: string,
    text: string,
    attachments?: Attachment[],
  ): Promise<void> {
    const thread = this.findThread(threadId);
    if (!thread) return;

    if (isZeeKind(thread.kind)) {
      const targets = this.resolveMentionTargets(text);
      if (targets.length) {
        this.emit({ type: "message.appended", threadId, messageId: uid("m"), role: "user", text, source: "user" });
        const instruction = stripAgentMentions(text) || "Continue with your task and report your current status.";
        for (const target of targets) await this.sendMessage(target.id, instruction, attachments);
        this.system(threadId, `Sent to ${targets.map((t) => truncate(t.title, 40)).join(", ")}.`);
        return;
      }
    }

    const selected = isZeeKind(thread.kind) ? this.deps.readModel.snapshot().config.model : { harness: thread.harness, id: thread.model };
    this.validateModel(selected.harness, selected.id);
    if (!isZeeKind(thread.kind) && !thread.worktree) throw new Error("This legacy thread has no isolated worktree. Retry it to create one.");
    this.enqueue(threadId, { text, attachments });
  }

  private resolveMentionTargets(text: string): ThreadView[] {
    const slugs = parseAgentMentions(text);
    if (!slugs.length) return [];
    const agents = this.deps.readModel.snapshot().threads.filter((t) => t.kind !== "zee");
    const bySlug = new Map<string, ThreadView>();
    for (const agent of agents) {
      const slug = slugify(agent.title);
      if (!bySlug.has(slug)) bySlug.set(slug, agent);
    }
    const targets: ThreadView[] = [];
    for (const slug of slugs) {
      const agent = bySlug.get(slug);
      if (agent && !targets.includes(agent)) targets.push(agent);
    }
    return targets;
  }

  private async saveAttachments(
    threadId: string,
    attachments: Attachment[],
  ): Promise<{ name: string; mime: string; data: string; size: number; path: string }[]> {
    const dir = join(runtimeDir, "uploads", threadId);
    await mkdir(dir, { recursive: true });
    const saved: { name: string; mime: string; data: string; size: number; path: string }[] = [];
    for (const [index, a] of attachments.entries()) {
      const bytes = Buffer.from(a.data, "base64");
      const safe = `${index + 1}-${a.name.replace(/[^A-Za-z0-9._-]/g, "_")}`;
      const filePath = join(dir, safe);
      await writeFile(filePath, bytes);
      saved.push({ name: a.name, mime: a.mime, data: a.data, size: bytes.length, path: filePath });
    }
    return saved;
  }

  private async stopAgent(threadId: string): Promise<void> {
    const existing = this.stopTasks.get(threadId);
    if (existing) return existing;
    this.stopping.add(threadId);
    const stopping = this.cancelThread(threadId).finally(() => {
      this.stopping.delete(threadId);
      this.stopTasks.delete(threadId);
      this.drain();
    });
    this.stopTasks.set(threadId, stopping);
    return stopping;
  }

  private async cancelThread(threadId: string): Promise<void> {
    for (const turn of this.queued.get(threadId) ?? []) {
      this.system(threadId, "Cancelled queued instruction.", { details: turn.text });
      if (turn.id) this.emit({ type: "turn.dequeued", threadId, turnId: turn.id });
    }
    this.queued.delete(threadId);
    this.cancelled.add(threadId);
    const task = this.tasks.get(threadId);
    const run = this.runs.get(threadId);
    if (task) this.emit({ type: "agent.status", threadId, status: "cancelling" });
    if (run) run.stopped = true;
    this.abortControllers.get(threadId)?.abort();
    const grace = this.deps.cancellationGraceMs ?? 5000;
    const interrupt = run ? Promise.resolve().then(() => run.executor.interrupt(run.session)) : Promise.resolve();
    if (!await settlesWithin(Promise.all([interrupt, task]), grace)) {
      const current = this.runs.get(threadId);
      const cleanup = (async () => {
        if (current) {
          await current.executor.disposeSession?.(current.session);
          await current.executor.disposeWorkspace?.(current.session.cwd);
          this.runs.delete(threadId);
          clearTimeout(this.idleTimers.get(threadId));
          this.idleTimers.delete(threadId);
        }
      })();
      if (!await settlesWithin(cleanup, grace) || !await settlesWithin(task ?? Promise.resolve(), grace)) {
        const message = "The harness did not confirm cancellation. The existing execution remains isolated; retry in a new thread.";
        this.emit({ type: "agent.error", threadId, message });
        throw new Error(message);
      }
    }
    if (!this.findThread(threadId)) return;
    this.emit({ type: "agent.status", threadId, status: threadId === this.zeeId ? "idle" : "stopped" });
    this.emit({ type: "message.appended", threadId, messageId: uid("m"), role: "system", text: "Stopped by user." });
  }

  async shutdown(): Promise<void> {
    this.shuttingDown = true;
    this.queued.clear();
    for (const timer of this.idleTimers.values()) clearTimeout(timer);
    this.idleTimers.clear();
    await Promise.all([...this.tasks.keys()].map((id) => this.stopAgent(id)));
    await this.deps.worktrees.stopWarm();
  }

  private async clearFinished(): Promise<void> {
    const threads = this.deps.readModel.snapshot().threads;
    const byId = new Map(threads.map((thread) => [thread.id, thread]));
    const blocked = new Set<string>();
    for (const thread of threads) {
      if (!isActiveStatus(thread.status)) continue;
      let current: ThreadView | undefined = thread;
      while (current && !blocked.has(current.id)) {
        blocked.add(current.id);
        current = current.parentId ? byId.get(current.parentId) : undefined;
      }
    }
    for (const thread of threads) {
      if (isZeeKind(thread.kind) || blocked.has(thread.id)) continue;
      await this.deleteThread(thread.id);
    }
  }

  private async clearAll(): Promise<void> {
    for (const threadId of [...this.runs.keys()]) {
      if (threadId === this.zeeId) continue;
      await this.stopAgent(threadId);
    }
    for (const thread of this.deps.readModel.snapshot().threads) {
      if (isZeeKind(thread.kind)) continue;
      await this.deleteThread(thread.id);
    }
  }

  private findThread(threadId: string): ThreadView | undefined {
    return this.deps.readModel.find(threadId);
  }

  private async retryThread(threadId: string, model?: string): Promise<void> {
    const thread = this.findThread(threadId);
    if (!thread || isZeeKind(thread.kind)) return;
    await this.startThread(thread.prompt ?? thread.title, thread.harness, model ?? thread.model, thread.id);
  }

  private async forkThread(threadId: string): Promise<void> {
    const thread = this.findThread(threadId);
    if (!thread || isZeeKind(thread.kind)) return;
    if (isActiveStatus(thread.status)) throw new Error("Stop the agent before forking its work.");
    if (!thread.worktree) throw new Error("This thread has no isolated worktree to fork.");
    const checkpoint = await this.deps.worktrees.checkpoint(thread.worktree, `Fork: ${thread.title}`);
    if (!checkpoint.ok) throw new Error(checkpoint.output);
    const latest = [...thread.messages].reverse().find((message) => message.role === "assistant" && message.text.trim())?.text.slice(-4000) ?? "";
    await this.startThread(`Continue this task from a fork of its existing checkpoint. The checkpointed changes are already applied; inspect them before making further edits.\n\nOriginal task: ${thread.prompt ?? thread.title}\n\nLatest result:\n${latest}`, thread.harness, thread.model, thread.id, undefined, checkpoint.sha);
  }

  private async deleteThread(threadId: string): Promise<void> {
    if (threadId === this.zeeId) {
      this.system(threadId, "Zee can't be deleted.");
      return;
    }
    const thread = this.findThread(threadId);
    if (!thread) return;
    const children = this.deps.readModel
      .snapshot()
      .threads.filter((candidate) => candidate.parentId === threadId);
    for (const child of children) await this.deleteThread(child.id);
    await this.stopAgent(threadId);
    clearTimeout(this.idleTimers.get(threadId));
    this.idleTimers.delete(threadId);
    const run = this.runs.get(threadId);
    if (run) await run.executor.disposeSession?.(run.session);
    this.runs.delete(threadId);
    if (thread.worktree) {
      await this.deps.adapters.releaseWorkspace(thread.worktree);
      await this.deps.worktrees.remove({
        branch: thread.branch ?? this.deps.worktrees.handle(threadId).branch,
        dir: thread.worktree,
      });
    }
    this.emit({ type: "thread.removed", threadId });
  }

  private async mergeThread(threadId: string): Promise<void> {
    const thread = this.findThread(threadId);
    if (!thread?.branch) {
      this.system(threadId, "Nothing to merge — this thread has no isolated branch.", { level: "warning" });
      return;
    }
    if (isActiveStatus(thread.status)) throw new Error("Stop the agent before merging its work.");
    if (thread.worktree) {
      const checkpoint = await this.deps.worktrees.checkpoint(thread.worktree, thread.title);
      if (!checkpoint.ok) throw new Error(checkpoint.output);
    }
    const res = await this.deps.worktrees.merge(thread.branch);
    this.system(
      threadId,
      res.ok ? `Merged ${thread.branch} into the workspace.` : "Merge failed",
      res.ok ? {} : { level: "warning", details: res.output || "Unknown error" },
    );
  }

  private async setEnabled(target: "harness" | "mcp" | "skill", id: string, enabled: boolean): Promise<void> {
    if (target === "harness") {
      this.deps.config.setHarnessEnabled(id, enabled);
    } else if (target === "skill") {
      this.deps.skills.setEnabled(id, enabled);
    } else {
      const server = this.deps.mcp.setEnabled(id, enabled);
      if (server) {
        this.emit({
          type: "mcp.status",
          name: server.name,
          status: server.status,
          tools: server.tools,
          ...(server.schemaChars !== undefined ? { schemaChars: server.schemaChars } : {}),
        });
      }
    }
    await this.publishConfig();
  }

  get config(): AppConfig | null {
    return this.deps.readModel.snapshot().config;
  }
}
