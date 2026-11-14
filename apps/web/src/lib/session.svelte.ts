import {
  isZeeKind,
  isActiveStatus,
  type AntigravityStatus,
  type AppConfig,
  type Attachment,
  type Checkpoint,
  type DomainEvent,
  type FileNode,
  type GitBranches,
  type GitStatus,
  type MessageView,
  type ModelRef,
  type Preflight,
  type ThreadView,
} from "@zee/contracts";
import { RpcClient, type ConnState } from "./rpc";
import { explainError, firstLine } from "./errorHints";
import { workspaceIdentity } from "./paths";

type EditorView = "code" | "diff";
export type SettingsSection = "harnesses" | "mcp" | "skills" | "updates" | "setup";
export const requiredCheckIds = ["git", "repo"] as const;

const RECENTS_KEY = "zee.workspaces";
const readRecents = (): string[] => {
  if (typeof localStorage === "undefined") return [];
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(RECENTS_KEY) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter((value): value is string => typeof value === "string") : [];
  } catch {
    return [];
  }
};

const uid = (): string =>
  typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : Math.random().toString(36).slice(2);

/** Normalize a file reference from markdown/tool output into a path the sidecar can read. */
export const normalizeFileRef = (raw: string): string | null => {
  let value = raw.trim().replace(/^[`"'<(]+|[`"'>)]+$/g, "");
  if (!value) return null;
  if (value.startsWith("file://")) {
    try {
      value = decodeURIComponent(new URL(value).pathname);
    } catch {
      value = decodeURIComponent(value.slice("file://".length));
    }
    if (/^\/[A-Za-z]:/.test(value)) value = value.slice(1);
  }
  value = value.replace(/[#?].*$/, "").replace(/:(\d+)(?::\d+)?$/, "");
  value = value.trim();
  if (!value || /[\n\r]/.test(value)) return null;
  return value;
};

const resolveUrl = (): string => {
  if (typeof window === "undefined") return "ws://127.0.0.1:4123";
  if (window.__ZEE_WS__) return window.__ZEE_WS__;
  const param = new URLSearchParams(window.location.search).get("ws");
  if (param) return param;
  const env = import.meta.env.VITE_ZEE_WS as string | undefined;
  return env ?? "ws://127.0.0.1:4123";
};

class Session {
  config = $state<AppConfig | null>(null);
  threads = $state<ThreadView[]>([]);
  connection = $state<ConnState>("connecting");
  serviceAddress = $state(resolveUrl());
  view = $state<"chat" | "editor">("chat");
  showRight = $state(true);
  favorites = $state<string[]>([]);
  activeThreadId = $state<string | null>(null);
  editorView = $state<EditorView>("code");
  mdPreview = $state(false);
  settingsOpen = $state(false);
  settingsSection = $state<SettingsSection>("harnesses");
  onboardingOpen = $state(false);
  onboardingStep = $state<"workspace" | "setup">("workspace");
  startupError = $state<string | null>(typeof window === "undefined" ? null : window.__ZEE_STARTUP_ERROR__ ?? null);
  setupError = $state<string | null>(null);
  switchingWorkspace = $state(false);
  readonly desktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  preflight = $state<Preflight | null>(null);
  recentWorkspaces = $state<string[]>(readRecents());

  tree = $state<FileNode[]>([]);
  chatTabs = $state<string[]>([]);
  openTabs = $state<string[]>([]);
  activeFile = $state<string | null>(null);
  fileContents = $state<Record<string, string>>({});
  dirty = $state<Record<string, boolean>>({});
  collapsed = $state<Record<string, boolean>>({});
  git = $state<GitStatus | null>(null);
  diff = $state("");
  commitMessage = $state("");
  branches = $state<GitBranches | null>(null);
  diffStaged = $state(false);
  diffPath = $state<string | null>(null);
  prTitle = $state("");
  prBody = $state("");
  checkpoints = $state<Record<string, Checkpoint[]>>({});
  antigravity = $state<AntigravityStatus | null>(null);
  antigravityAuthUrl = $state<string | null>(null);
  toast = $state<string | null>(null);

  private lastSeq = -1;
  private setupChecked = false;
  private client = new RpcClient(this.serviceAddress);
  private bootstrapVersion = 0;
  private bootstrapTimer: ReturnType<typeof setTimeout> | undefined;
  private workspaceVerified = false;
  private verifiedAddress: string | null = null;

  async init(): Promise<void> {
    this.client.onError((error) => { this.startupError = error.message; });
    this.client.onState((state) => {
      this.connection = state;
      if (state === "open") void this.onOpen();
      else {
        this.workspaceVerified = false;
        this.bootstrapVersion++;
        clearTimeout(this.bootstrapTimer);
        this.client.pause();
      }
    });
    this.client.onEvent((event) => this.applyEvent(event));
    this.client.connect();
  }

  private async onOpen(): Promise<void> {
    await this.bootstrap();
  }

  private async bootstrap(): Promise<void> {
    clearTimeout(this.bootstrapTimer);
    const version = this.bootstrapVersion;
    try {
      const snapshot = await this.client.request("getSnapshot");
      if (version !== this.bootstrapVersion) return;
      const changed = !!this.config && workspaceIdentity(this.config.workspace) !== workspaceIdentity(snapshot.config.workspace);
      if (changed && Object.values(this.dirty).some(Boolean) && !confirm(`The service is now connected to ${snapshot.config.workspace}. Switch workspace and discard unsaved editor changes?`)) {
        this.client.dispose();
        if (this.verifiedAddress) this.serviceAddress = this.verifiedAddress;
        this.startupError = "Workspace change cancelled. Your unsaved edits are preserved. Reconnect to the original workspace to save them.";
        this.switchingWorkspace = false;
        return;
      }
      const missed = await this.client.request("replayEvents", { fromSeq: snapshot.lastSeq + 1 });
      if (version !== this.bootstrapVersion) return;
      if (changed) this.resetWorkspaceState();
      this.threads = snapshot.threads;
      this.config = snapshot.config;
      this.lastSeq = snapshot.lastSeq;
      this.startupError = null;
      this.switchingWorkspace = false;
      this.workspaceVerified = true;
      this.verifiedAddress = this.client.address;
      if (snapshot.config.workspace) this.rememberWorkspace(snapshot.config.workspace);
      this.ensureActive();
      const zee = this.zee;
      if (zee && !this.chatTabs.includes(zee.id)) {
        this.chatTabs = [zee.id, ...this.chatTabs];
      }
      for (const event of missed) this.applyEvent(event);
      this.client.resume();
      void this.refreshTree();
      void this.refreshGit();
      void this.refreshAntigravity();
      void this.checkSetup();
    } catch (error) {
      if (version !== this.bootstrapVersion) return;
      this.startupError = error instanceof Error ? error.message : String(error);
      clearTimeout(this.bootstrapTimer);
      this.bootstrapTimer = setTimeout(() => { if (this.connection === "open") void this.bootstrap(); }, 1000);
    }
  }

  private async checkSetup(): Promise<void> {
    if (this.setupChecked) return;
    const version = this.bootstrapVersion;
    try {
      const preflight = await this.refreshPreflight();
      if (version !== this.bootstrapVersion) return;
      if (preflight) { this.setupChecked = true; this.maybeOpenOnboarding(preflight); }
    } catch {
      /* setup check is best-effort */
    }
  }

  private maybeOpenOnboarding(preflight: Preflight): void {
    if (!preflight.onboardingDone || !this.setupReady) {
      this.onboardingOpen = true;
      if (preflight.onboardingDone) this.onboardingStep = "setup";
    }
  }

  get setupReady(): boolean {
    const model = this.config?.model;
    return !!this.preflight && requiredCheckIds.every((id) => this.preflight?.checks.some((check) => check.id === id && check.ok)) &&
      !!model?.id && !!this.config?.harnesses.some((h) => h.id === model.harness && h.enabled && h.status === "connected" && h.models.some((m) => m.id === model.id));
  }

  private rememberWorkspace(path: string): void {
    if (!path) return;
    const next = [path, ...this.recentWorkspaces.filter((entry) => entry !== path)].slice(0, 20);
    this.recentWorkspaces = next;
    try {
      localStorage.setItem(RECENTS_KEY, JSON.stringify(next));
    } catch {
      /* storage may be unavailable */
    }
  }

  private resetWorkspaceState(): void {
    this.setupChecked = false;
    this.threads = [];
    this.config = null;
    this.preflight = null;
    this.tree = [];
    this.chatTabs = [];
    this.openTabs = [];
    this.activeFile = null;
    this.fileContents = {};
    this.dirty = {};
    this.collapsed = {};
    this.branches = null;
    this.diff = "";
    this.diffPath = null;
    this.diffStaged = false;
    this.commitMessage = "";
    this.prTitle = "";
    this.prBody = "";
    this.antigravity = null;
    this.antigravityAuthUrl = null;
    this.activeThreadId = null;
    this.git = null;
    this.checkpoints = {};
    this.lastSeq = -1;
    this.view = "chat";
    this.editorView = "code";
    this.mdPreview = false;
    this.settingsOpen = false;
    this.onboardingOpen = false;
    this.onboardingStep = "setup";
    this.setupError = null;
    this.toast = null;
  }

  async startOnboarding(): Promise<void> {
    this.settingsOpen = false;
    this.onboardingStep = "workspace";
    this.onboardingOpen = true;
    await this.refreshPreflight();
  }

  async refreshPreflight(): Promise<Preflight | null> {
    const version = this.bootstrapVersion;
    try {
      const preflight = await this.client.request("preflight", undefined);
      if (version !== this.bootstrapVersion) return null;
      this.preflight = preflight;
      this.setupError = null;
    } catch (error) {
      if (version !== this.bootstrapVersion) return null;
      this.preflight = null;
      this.setupError = error instanceof Error ? error.message : String(error);
    }
    return this.preflight;
  }

  async applySetupFix(fix: string): Promise<void> {
    const result = await this.client.request("preflightFix", { fix: fix as "init-repo" });
    if (!result.ok) {
      this.notify(`Fix failed — ${firstLine(result.output) || "unknown error"}`);
    }
    await this.refreshPreflight();
  }

  async completeOnboarding(): Promise<void> {
    await this.refreshPreflight();
    if (!this.setupReady) throw new Error("Finish repository and harness setup before continuing.");
    await this.client.request("dispatchCommand", { kind: "SetOnboardingDone", done: true });
    if (this.preflight) this.preflight.onboardingDone = true;
    this.onboardingOpen = false;
  }

  private ensureActive(): void {
    if (this.activeThreadId && !this.threads.some((t) => t.id === this.activeThreadId)) {
      this.activeThreadId = this.zee?.id ?? this.threads[this.threads.length - 1]?.id ?? null;
    } else if (!this.activeThreadId && this.threads[0]) {
      this.activeThreadId = this.zee?.id ?? this.threads[0].id;
    }
  }

  private findThread(id: string): ThreadView | undefined {
    return this.threads.find((t) => t.id === id);
  }

  get zee(): ThreadView | undefined {
    return this.threads.find((t) => isZeeKind(t.kind));
  }

  private applyEvent(event: DomainEvent): void {
    if (event.seq <= this.lastSeq) return;
    this.lastSeq = event.seq;
    const e = event.event;
    if ("threadId" in e) {
      const thread = this.findThread(e.threadId);
      if (thread) thread.updatedAt = event.ts;
    }

    switch (e.type) {
      case "thread.started": {
        const now = event.ts;
        this.threads.push({
          id: e.threadId,
          title: e.title,
          harness: e.harness,
          model: e.model,
          status: isZeeKind(e.kind) ? "idle" : "running",
          createdAt: now,
          updatedAt: now,
          messages: [],
          ...(e.kind ? { kind: e.kind } : {}),
          ...(e.prompt ? { prompt: e.prompt } : {}),
          ...(e.branch ? { branch: e.branch } : {}),
          ...(e.worktree ? { worktree: e.worktree } : {}),
          ...(e.parentId ? { parentId: e.parentId } : {}),
          ...(e.attachments ? { attachments: e.attachments } : {}),
        });
        if (!this.activeThreadId) this.activeThreadId = e.threadId;
        if (isZeeKind(e.kind) && !this.chatTabs.includes(e.threadId)) {
          this.chatTabs = [e.threadId, ...this.chatTabs];
        }
        break;
      }
      case "agent.status": {
        const t = this.findThread(e.threadId);
        if (t) t.status = e.status;
        break;
      }
      case "thread.model.changed": {
        const t = this.findThread(e.threadId);
        if (t) { t.harness = e.harness; t.model = e.model; }
        break;
      }
      case "turn.queued": {
        const t = this.findThread(e.threadId);
        if (t) (t.pendingTurns ??= []).push({ id: e.turnId, text: e.text });
        break;
      }
      case "turn.dequeued": {
        const t = this.findThread(e.threadId);
        if (t) t.pendingTurns = t.pendingTurns?.filter((turn) => turn.id !== e.turnId);
        break;
      }
      case "thread.unread": {
        const t = this.findThread(e.threadId);
        if (t) t.unread = true;
        if (this.isWatching(e.threadId)) void this.markRead(e.threadId);
        break;
      }
      case "thread.read": {
        const t = this.findThread(e.threadId);
        if (t) t.unread = false;
        break;
      }
      case "message.appended": {
        const t = this.findThread(e.threadId);
        if (t) {
          t.messages.push({
            id: e.messageId,
            role: e.role,
            text: e.text,
            tools: [],
            ...(e.source ? { source: e.source } : {}),
            ...(e.level ? { level: e.level } : {}),
            ...(e.details ? { details: e.details } : {}),
          });
        }
        break;
      }
      case "message.delta": {
        const t = this.findThread(e.threadId);
        const msg = t?.messages.find((m) => m.id === e.messageId);
        if (msg) msg.text += e.delta;
        break;
      }
      case "message.reasoning": {
        const t = this.findThread(e.threadId);
        const msg = t?.messages.find((m) => m.id === e.messageId);
        if (msg) msg.reasoning = (msg.reasoning ?? "") + e.delta;
        break;
      }
      case "tool.called": {
        const t = this.findThread(e.threadId);
        if (!t) break;
        const last = e.messageId ? t.messages.find((m) => m.id === e.messageId) : t.messages[t.messages.length - 1];
        const target: MessageView =
          last && last.role === "assistant"
            ? last
            : { id: uid(), role: "assistant", text: "", tools: [] };
        if (target !== last) t.messages.push(target);
        target.tools.push({ callId: e.callId, tool: e.tool, args: e.args, startedAt: event.ts });
        break;
      }
      case "tool.result": {
        const t = this.findThread(e.threadId);
        if (!t) break;
        for (const m of t.messages) {
          const tool = m.tools.find((x) => x.callId === e.callId);
          if (tool) {
            tool.ok = e.ok;
            tool.result = e.result;
            tool.endedAt = event.ts;
            if (e.truncated) tool.truncated = true;
            break;
          }
        }
        break;
      }
      case "agent.error": {
        const t = this.findThread(e.threadId);
        if (t) {
          t.status = "error";
          t.messages.push({ id: uid(), role: "system", text: e.message, level: "error", tools: [] });
        }
        break;
      }
      case "thread.removed": {
        this.threads = this.threads.filter((t) => t.id !== e.threadId);
        this.chatTabs = this.chatTabs.filter((t) => t !== e.threadId);
        const checkpoints = { ...this.checkpoints };
        delete checkpoints[e.threadId];
        this.checkpoints = checkpoints;
        this.ensureActive();
        break;
      }
      case "usage.updated": {
        const t = this.findThread(e.threadId);
        if (t) t.usage = e.usage;
        break;
      }
      case "config.changed": {
        this.config = e.config;
        break;
      }
      case "harness.status": {
        const harness = this.config?.harnesses.find((h) => h.id === e.harnessId);
        if (harness && e.status) harness.status = e.status;
        break;
      }
      case "mcp.status": {
        const server = this.config?.mcp.find((m) => m.name === e.name);
        if (server) {
          server.status = e.status;
          server.tools = e.tools;
          server.schemaChars = e.schemaChars;
          server.error = e.error;
        }
        break;
      }
      case "turn.completed":
        break;
    }
  }

  private notify(text: string): void {
    this.toast = text;
    setTimeout(() => {
      if (this.toast === text) this.toast = null;
    }, 3200);
  }

  private notifyError(err: unknown): void {
    const raw = err instanceof Error ? err.message : String(err);
    const explanation = explainError(raw);
    this.notify(`${explanation.title} — ${explanation.hint}`);
  }

  async send(prompt: string, attachments?: Attachment[]): Promise<void> {
    const text = prompt.trim();
    if (!text || !this.config) return;
    this.view = "chat";
    const zee = this.zee;
    if (zee) {
      this.activeThreadId = zee.id;
      await this.client.request("dispatchCommand", {
        kind: "SendMessage",
        threadId: zee.id,
        text,
        ...(attachments?.length ? { attachments } : {}),
      });
      return;
    }
    const { harness, id } = this.config.model;
    await this.client.request("dispatchCommand", {
      kind: "StartThread",
      prompt: text,
      harness,
      model: id,
      ...(attachments?.length ? { attachments } : {}),
    });
  }

  async stop(threadId: string): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "StopAgent", threadId });
  }

  async continueThread(threadId: string): Promise<void> {
    const thread = this.threads.find((t) => t.id === threadId);
    const lastUser = [...(thread?.messages ?? [])].reverse().find((m) => m.role === "user")?.text;
    const task = thread?.prompt ?? lastUser ?? "";
    const text = task
      ? `Continue from where you left off.\n\nTask: ${task}`
      : "Continue from where you left off.";
    await this.client.request("dispatchCommand", { kind: "SendMessage", threadId, text });
  }

  async clearFinished(): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "ClearFinished" });
  }

  async clearAll(): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "ClearAll" });
  }

  async retryThread(threadId: string, model?: string): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "RetryThread", threadId, ...(model ? { model } : {}) });
  }

  async forkThread(threadId: string): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "ForkThread", threadId });
  }

  async discardThread(threadId: string): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "DiscardThread", threadId });
  }

  async mergeThread(threadId: string): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "MergeThread", threadId });
  }

  async selectModel(model: ModelRef): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "SetModel", model });
  }

  async toggle(target: "harness" | "mcp" | "skill", id: string, enabled: boolean): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "SetEnabled", target, id, enabled });
  }

  async setMcpRoute(name: string, route: boolean): Promise<void> {
    await this.client.request("dispatchCommand", { kind: "SetMcpRoute", name, route });
  }

  async setUpdateSettings(patch: { autoUpdate?: boolean; developerSettings?: boolean }): Promise<void> {
    if (this.config) {
      if (patch.autoUpdate !== undefined) this.config.updates.autoUpdate = patch.autoUpdate;
      if (patch.developerSettings !== undefined) {
        this.config.updates.developerSettings = patch.developerSettings;
      }
    }
    await this.client.request("dispatchCommand", { kind: "SetUpdateSettings", ...patch });
  }

  setView(view: "chat" | "editor"): void {
    this.view = view;
    this.settingsOpen = false;
  }

  toggleRight(): void {
    this.showRight = !this.showRight;
  }

  toggleFavorite(id: string): void {
    this.favorites = this.favorites.includes(id)
      ? this.favorites.filter((f) => f !== id)
      : [...this.favorites, id];
  }

  selectThread(id: string): void {
    this.openConversation(id);
  }

  isWatching(id: string): boolean {
    return (
      this.activeThreadId === id &&
      this.view === "chat" &&
      (typeof document === "undefined" || document.hasFocus())
    );
  }

  async markRead(threadId: string): Promise<void> {
    const thread = this.findThread(threadId);
    if (!thread?.unread) return;
    await this.client.request("dispatchCommand", { kind: "MarkRead", threadId });
  }

  openConversation(id: string): void {
    if (!this.chatTabs.includes(id)) this.chatTabs = [...this.chatTabs, id];
    this.activeThreadId = id;
    this.view = "chat";
    void this.markRead(id);
  }

  closeConversation(id: string): void {
    if (isZeeKind(this.findThread(id)?.kind)) return;
    this.chatTabs = this.chatTabs.filter((t) => t !== id);
    if (this.activeThreadId === id) {
      this.activeThreadId = this.chatTabs[this.chatTabs.length - 1] ?? this.zee?.id ?? null;
      this.view = "chat";
    }
  }

  newAgent(): void {
    const zee = this.zee;
    if (zee) this.openConversation(zee.id);
    this.view = "chat";
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("zee:focus-composer"));
    }
  }

  suggest(text: string): void {
    const zee = this.zee;
    if (zee) this.openConversation(zee.id);
    this.view = "chat";
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent("zee:set-composer", { detail: text }));
    }
  }

  get activeThread(): ThreadView | undefined {
    return this.threads.find((t) => t.id === this.activeThreadId);
  }

  openSettings(): void {
    this.settingsOpen = true;
  }

  closeSettings(): void {
    this.settingsOpen = false;
  }

  toggleDir(path: string): void {
    this.collapsed = { ...this.collapsed, [path]: !this.collapsed[path] };
  }

  collapseAll(): void {
    const next: Record<string, boolean> = {};
    const walk = (nodes: FileNode[]): void => {
      for (const node of nodes) {
        if (node.type !== "dir") continue;
        next[node.path] = true;
        walk(node.children ?? []);
      }
    };
    walk(this.tree);
    this.collapsed = next;
  }

  async createPath(path: string, type: "file" | "dir"): Promise<void> {
    try {
      await this.client.request("createPath", { path, type });
      if (type === "file") await this.openFile(path);
      await this.refreshTree();
      await this.refreshGit();
    } catch (err) {
      this.notifyError(err);
    }
  }

  async renamePath(from: string, to: string): Promise<void> {
    try {
      await this.client.request("renamePath", { from, to });
      const contents = { ...this.fileContents };
      if (contents[from] !== undefined) {
        contents[to] = contents[from]!;
        delete contents[from];
        this.fileContents = contents;
      }
      this.openTabs = this.openTabs.map((t) => (t === from ? to : t));
      if (this.activeFile === from) this.activeFile = to;
      await this.refreshTree();
      await this.refreshGit();
    } catch (err) {
      this.notifyError(err);
    }
  }

  async deletePath(path: string): Promise<void> {
    try {
      await this.client.request("deletePath", { path });
      this.closeTab(path);
      await this.refreshTree();
      await this.refreshGit();
    } catch (err) {
      this.notifyError(err);
    }
  }

  async testTool(server: string, tool: string, args: Record<string, unknown>): Promise<string> {
    const result = await this.client.request("mcpCallTool", { server, tool, args });
    return result.result;
  }

  async refreshTree(): Promise<void> {
    const version = this.bootstrapVersion;
    try {
      const tree = await this.client.request("listTree", {});
      if (version === this.bootstrapVersion) this.tree = tree;
    } catch {
      /* ignore */
    }
  }

  async openFile(path: string): Promise<void> {
    const target = normalizeFileRef(path);
    if (!target) return;
    const version = this.bootstrapVersion;
    try {
      if (this.fileContents[target] === undefined) {
        const file = await this.client.request("readFile", { path: target });
        if (version !== this.bootstrapVersion) return;
        this.fileContents = { ...this.fileContents, [target]: file.content };
      }
      if (!this.openTabs.includes(target)) this.openTabs = [...this.openTabs, target];
      this.activeFile = target;
      this.editorView = "code";
      this.view = "editor";
    } catch (err) {
      this.notifyError(err);
    }
  }

  closeTab(path: string): void {
    this.openTabs = this.openTabs.filter((t) => t !== path);
    const next = { ...this.fileContents };
    delete next[path];
    this.fileContents = next;
    const dirty = { ...this.dirty };
    delete dirty[path];
    this.dirty = dirty;
    if (this.activeFile === path) this.activeFile = this.openTabs[this.openTabs.length - 1] ?? null;
  }

  updateContent(path: string, content: string): void {
    this.fileContents = { ...this.fileContents, [path]: content };
    this.dirty = { ...this.dirty, [path]: true };
  }

  async saveActive(): Promise<void> {
    const path = this.activeFile;
    if (!path) return;
    if (!this.workspaceVerified || this.connection !== "open" || this.switchingWorkspace) {
      this.notify("Reconnect to the original workspace before saving editor changes.");
      return;
    }
    const version = this.bootstrapVersion;
    const content = this.fileContents[path] ?? "";
    try {
      await this.client.request("writeFile", { path, content });
      if (version !== this.bootstrapVersion) return;
      const dirty = { ...this.dirty };
      if (this.fileContents[path] === content) delete dirty[path];
      this.dirty = dirty;
      this.notify(`Saved ${path}`);
      await this.refreshGit();
    } catch (err) {
      this.notifyError(err);
    }
  }

  async refreshGit(): Promise<void> {
    const version = this.bootstrapVersion;
    try {
      const status = await this.client.request("gitStatus");
      if (version !== this.bootstrapVersion) return;
      this.git = status;
    } catch {
      if (version !== this.bootstrapVersion) return;
      this.git = null;
    }
    await this.refreshBranches();
  }

  async refreshBranches(): Promise<void> {
    const version = this.bootstrapVersion;
    try {
      const branches = await this.client.request("gitBranches");
      if (version === this.bootstrapVersion) this.branches = branches;
    } catch {
      if (version === this.bootstrapVersion) this.branches = null;
    }
  }

  async loadDiff(path?: string, staged = this.diffStaged): Promise<void> {
    const version = this.bootstrapVersion;
    this.diffPath = path ?? null;
    try {
      const params: { path?: string; staged?: boolean } = {};
      if (path) params.path = path;
      if (staged) params.staged = true;
      const result = await this.client.request("gitDiff", params);
      if (version === this.bootstrapVersion) this.diff = result.diff;
    } catch (err) {
      this.notifyError(err);
    }
  }

  async setDiffStaged(staged: boolean): Promise<void> {
    this.diffStaged = staged;
    await this.loadDiff(this.diffPath ?? undefined, staged);
  }

  async openDiff(path: string): Promise<void> {
    this.activeFile = path;
    this.editorView = "diff";
    this.view = "editor";
    await this.loadDiff(path);
  }

  async stageAll(): Promise<void> {
    await this.client.request("gitStage", {});
    await this.refreshGit();
  }

  async stageFile(path: string): Promise<void> {
    await this.client.request("gitStage", { path });
    await this.refreshGit();
  }

  async checkout(branch: string): Promise<void> {
    if (branch === this.git?.branch) return;
    const result = await this.client.request("gitCheckout", { branch });
    this.notify(
      result.ok
        ? `Switched to ${branch}`
        : `Could not switch branch — ${firstLine(result.output) || "unknown error"}`,
    );
    if (result.ok) await this.refreshGit();
  }

  async createPr(): Promise<void> {
    const title = this.prTitle.trim() || `Zee: ${this.git?.branch ?? "changes"}`;
    const body = this.prBody.trim();
    const result = await this.client.request("gitCreatePr", body ? { title, body } : { title });
    this.notify(
      result.ok
        ? firstLine(result.output) || "Pull request created"
        : `Pull request failed — ${firstLine(result.output) || "unknown error"}`,
    );
  }

  async loadCheckpoints(threadId: string): Promise<void> {
    try {
      this.checkpoints[threadId] = await this.client.request("listCheckpoints", { threadId });
    } catch {
      this.checkpoints[threadId] = [];
    }
  }

  async createCheckpoint(threadId: string): Promise<void> {
    const result = await this.client.request("createCheckpoint", { threadId });
    this.notify(
      result.ok
        ? `Checkpoint ${result.sha.slice(0, 7)} saved`
        : `Checkpoint failed — ${firstLine(result.output) || "unknown error"}`,
    );
    await this.loadCheckpoints(threadId);
  }

  async restoreCheckpoint(threadId: string, sha: string): Promise<void> {
    if (!confirm(`Restore this agent's worktree to ${sha}? Later changes will be discarded.`)) return;
    const result = await this.client.request("restoreCheckpoint", { threadId, sha });
    this.notify(
      result.ok
        ? `Restored to ${sha.slice(0, 7)}`
        : `Restore failed — ${firstLine(result.output) || "unknown error"}`,
    );
    await this.loadCheckpoints(threadId);
  }

  async landThread(threadId: string, title?: string): Promise<void> {
    const result = await this.client.request(
      "landThread",
      title && title.trim() ? { threadId, title: title.trim() } : { threadId },
    );
    this.notify(
      result.ok
        ? firstLine(result.output) || "Pull request opened"
        : `Landing failed — ${firstLine(result.output) || "unknown error"}`,
    );
    await this.loadCheckpoints(threadId);
  }

  async push(): Promise<void> {
    const result = await this.client.request("gitPush");
    this.notify(result.ok ? "Pushed" : `Push failed — ${firstLine(result.output) || "unknown error"}`);
    await this.refreshGit();
  }

  async commit(): Promise<void> {
    const message = this.commitMessage.trim();
    if (!message) return;
    const result = await this.client.request("gitCommit", { message });
    this.notify(result.ok ? "Committed" : `Commit failed — ${firstLine(result.output) || "unknown error"}`);
    if (result.ok) this.commitMessage = "";
    await this.refreshGit();
  }

  async commitAndPush(): Promise<void> {
    const message = this.commitMessage.trim();
    if (!message) return;
    const committed = await this.client.request("gitCommit", { message });
    if (!committed.ok) {
      this.notify(`Commit failed — ${firstLine(committed.output) || "unknown error"}`);
      return;
    }
    this.commitMessage = "";
    const pushed = await this.client.request("gitPush");
    this.notify(pushed.ok ? "Committed & pushed" : `Push failed — ${firstLine(pushed.output) || "unknown error"}`);
    await this.refreshGit();
  }

  async refreshAntigravity(): Promise<void> {
    try {
      this.antigravity = await this.client.request("antigravityStatus");
      if (this.antigravity.signedIn) this.antigravityAuthUrl = null;
    } catch (err) {
      this.notifyError(err);
    }
  }

  async installAntigravity(): Promise<void> {
    this.notify("Installing Antigravity agent…");
    try {
      this.antigravity = await this.client.request("installAntigravity");
      await this.refreshPreflight();
      this.notify("Antigravity agent installed");
    } catch (err) {
      this.notifyError(err);
    }
  }

  async signInAntigravity(): Promise<void> {
    this.antigravityAuthUrl = null;
    try {
      const result = await this.client.request("antigravitySignIn");
      this.antigravityAuthUrl = result.url;
      if (!result.url) await this.refreshAntigravity();
      this.notify("Open the sign-in link to authenticate with Google.");
    } catch (err) {
      this.notifyError(err);
    }
  }

  async completeAntigravitySignIn(callbackUrl: string): Promise<void> {
    try {
      const result = await this.client.request("antigravitySignInComplete", { callbackUrl });
      this.notify(result.ok ? "Antigravity signed in" : "Sign-in callback failed");
      if (result.ok) this.antigravityAuthUrl = null;
      await this.refreshAntigravity();
      await this.refreshPreflight();
    } catch (err) {
      this.notifyError(err);
    }
  }

  async cancelAntigravitySignIn(): Promise<void> {
    this.antigravityAuthUrl = null;
    await this.client.request("antigravitySignInCancel");
  }

  private isDesktop(): boolean {
    return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  }

  async pickDirectory(title?: string): Promise<string | null> {
    if (!this.isDesktop()) {
      this.notify("Folder picker is only available in the desktop app.");
      return null;
    }
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const selected = await open({ directory: true, multiple: false, ...(title ? { title } : {}) });
      return typeof selected === "string" ? selected : null;
    } catch (err) {
      this.notifyError(err);
      return null;
    }
  }

  async openWorkspacePath(path: string): Promise<void> {
    const target = path.trim();
    if (!target) return;
    if (!this.isDesktop()) {
      if (target !== this.config?.workspace) throw new Error("Browser development uses the sidecar workspace. Restart it with ZEE_WORKSPACE set to the folder you want to open.");
      this.onboardingStep = "setup";
      return;
    }
    if (target === this.config?.workspace) {
      this.onboardingStep = "setup";
      await this.refreshPreflight();
      return;
    }
    if (Object.keys(this.dirty).length && !confirm("Switch workspace and discard unsaved editor changes?")) return;
    this.switchingWorkspace = true;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const url = await invoke<string>("restart_sidecar", { workspace: target });
      this.bootstrapVersion++;
      clearTimeout(this.bootstrapTimer);
      this.resetWorkspaceState();
      this.rememberWorkspace(target);
      this.onboardingStep = "setup";
      this.onboardingOpen = true;
      this.serviceAddress = url;
      this.client.setUrl(url);
      this.notify(`Workspace: ${target}`);
    } catch (err) {
      this.switchingWorkspace = false;
      this.startupError = err instanceof Error ? err.message : String(err);
      throw err;
    }
  }

  async retryStartup(): Promise<void> {
    if (this.desktop) {
      const target = this.config?.workspace ?? this.recentWorkspaces[0];
      if (!target) { this.onboardingOpen = true; return; }
      const { invoke } = await import("@tauri-apps/api/core");
      const url = await invoke<string>("restart_sidecar", { workspace: target });
      this.bootstrapVersion++;
      this.lastSeq = -1;
      this.serviceAddress = url;
      this.client.setUrl(url);
    } else {
      const address = new URL(this.serviceAddress.trim());
      if (address.protocol !== "ws:" && address.protocol !== "wss:") throw new Error("Enter a ws:// or wss:// local service address.");
      this.serviceAddress = address.href;
      const page = new URL(window.location.href);
      page.searchParams.set("ws", address.href);
      window.history.replaceState(null, "", page);
      this.bootstrapVersion++;
      clearTimeout(this.bootstrapTimer);
      this.lastSeq = -1;
      this.client.setUrl(address.href);
    }
  }

  async rescanMcp(): Promise<void> {
    await this.client.request("mcpRescan");
  }

  async recheckEnvironment(): Promise<void> {
    await this.client.request("refreshEnvironment");
    await this.refreshAntigravity();
    await this.refreshPreflight();
  }

  async openExternal(url: string): Promise<void> {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    } catch (error) { this.notifyError(error); }
  }

  async openWorkspace(): Promise<void> {
    if (!this.isDesktop()) {
      this.notify("Open folder is only available in the desktop app.");
      return;
    }
    const selected = await this.pickDirectory("Open a folder as workspace");
    if (selected) await this.openWorkspacePath(selected);
  }

  async cloneRepository(url: string, parent: string): Promise<string | null> {
    if (!this.isDesktop()) {
      this.notify("Clone repository is only available in the desktop app.");
      return null;
    }
    const result = await this.client.request("gitClone", { url, parent });
    if (!result.ok) {
      this.notify(`Clone failed — ${firstLine(result.output) || "unknown error"}`);
      return null;
    }
    this.rememberWorkspace(result.path);
    await this.openWorkspacePath(result.path);
    return result.path;
  }
}

export const session = new Session();

export const harnessOf = (id: string) => session.config?.harnesses.find((h) => h.id === id);
export const harnessName = (id: string) => harnessOf(id)?.name ?? id;
export const runningCount = () => session.threads.filter((t) => isActiveStatus(t.status)).length;
export const allModels = (): Array<{ id: string; name: string; harness: string }> =>
  (session.config?.harnesses ?? [])
    .filter((h) => h.enabled)
    .flatMap((h) => h.models.map((m) => ({ id: m.id, name: m.name, harness: h.id })));
