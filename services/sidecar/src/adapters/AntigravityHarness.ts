import path from "node:path";
import { mkdirSync } from "node:fs";
import type { AntigravityStatus, HarnessStatus, ModelDescriptor, Usage } from "@zee/contracts";
import { runtimeDir } from "../config/paths.js";
import { uid } from "../util/ids.js";
import { logger } from "../util/logger.js";
import { cleanToolText } from "../util/text.js";
import { AcpClient, type AcpNotification } from "../antigravity/AcpClient.js";
import {
  ANTIGRAVITY_SIGN_IN_REQUIRED_MESSAGE,
  ANTIGRAVITY_PERSONAL_AUTH,
  hasCredentials,
  parseAuthorizationLine,
  prepareProfile,
  forwardCallback,
  type AntigravityAuthConfig,
} from "../antigravity/Profile.js";
import {
  installRuntime,
  installState,
  resolveRuntime,
  type InstallProgress,
  type AntigravityRuntime,
} from "../antigravity/Installation.js";
import type { HarnessAdapter, ProviderEvent, SessionHandle, TurnOptions } from "./HarnessAdapter.js";
import type { McpProfile } from "../mcp/profile.js";
import { acpMcpServers, type RoutedMcpServer } from "../antigravity/McpRouting.js";
import { parseAuthorizationUrl } from "../antigravity/Profile.js";

const log = logger("adapter:antigravity");

interface ConfigOption {
  id?: string;
  category?: string;
  currentValue?: unknown;
  options?: Array<{ value?: string; name?: string; options?: Array<{ value?: string; name?: string }> }>;
}

interface LiveSession {
  client: AcpClient;
  sessionId: string;
  cwd: string;
  options: ConfigOption[];
  legacyModels?: boolean;
  pendingPrompt?: Promise<unknown>;
}

export class AntigravityHarness implements HarnessAdapter {
  readonly id = "antigravity";
  readonly name = "Antigravity";
  readonly color = "#c792ea";
  readonly canExecute = true;

  private state: HarnessStatus = "disabled";
  private modelCache: ModelDescriptor[] = [];
  private readonly sessions = new Map<string, LiveSession>();
  private authConfig: AntigravityAuthConfig = ANTIGRAVITY_PERSONAL_AUTH;
  private mode = "yolo";
  private pendingSignIn:
    | { client: AcpClient; dir: string; url: string | null; resolve: (url: string) => void }
    | null = null;
  private onAuthUrl: ((url: string) => void) | null = null;
  private authFinished: Promise<void> | null = null;
  private modelDiscovery: Promise<ModelDescriptor[]> | null = null;
  private discoveryError: string | null = null;

  constructor(private readonly mcpServers: (profile: McpProfile) => RoutedMcpServer[] = () => []) {}

  get status(): HarnessStatus {
    return this.state;
  }

  getProfileDir(): string {
    return path.join(runtimeDir, "antigravity", "profile");
  }

  describe(): string {
    return this.statusInfo().detail;
  }

  private runtime(): AntigravityRuntime {
    const runtime = resolveRuntime();
    if (!runtime) throw new Error("Antigravity runtime is not installed. Install it in Settings.");
    return runtime;
  }

  async detect(): Promise<boolean> {
    return resolveRuntime() !== null;
  }

  private refreshState(): void {
    const installed = installState().installed;
    const signedIn = hasCredentials(this.getProfileDir()) && !this.pendingSignIn;
    this.state = installed && signedIn ? this.discoveryError ? "error" : "connected" : "disabled";
  }

  async start(): Promise<void> {
    this.discoveryError = null;
    this.refreshState();
    log.info(`antigravity ${this.state}`);
  }

  async stop(): Promise<void> {
    for (const session of this.sessions.values()) session.client.close();
    this.sessions.clear();
    this.cancelSignIn();
    this.state = "disabled";
  }

  async models(): Promise<ModelDescriptor[]> {
    if (this.modelCache.length) return this.modelCache;
    if (!installState().installed || !hasCredentials(this.getProfileDir())) return [];
    this.modelDiscovery ??= (async () => {
      const dir = path.join(runtimeDir, "antigravity", "discovery");
      const session = await this.spawnSession(this.runtime(), dir, "zee", true);
      session.client.close();
      return this.modelCache;
    })().catch((error: unknown) => {
      this.discoveryError = error instanceof Error ? error.message : String(error);
      this.refreshState();
      log.warn("Antigravity model discovery failed", this.discoveryError);
      return [];
    }).finally(() => { this.modelDiscovery = null; });
    return this.modelDiscovery;
  }

  private captureModels(options: ConfigOption[]): void {
    const model = options.find((option) => option.id === "model" || option.category === "model");
    if (!model || !Array.isArray(model.options)) return;
    const models: ModelDescriptor[] = [];
    for (const entry of model.options) {
      const values = entry.options ?? [entry];
      for (const value of values) {
        if (typeof value.value === "string" && value.value) {
          models.push({ id: value.value, name: value.name ?? value.value });
        }
      }
    }
    if (models.length) this.modelCache = models;
    this.discoveryError = models.length ? null : "Antigravity did not advertise any selectable models. Reconnect your account and re-check setup.";
  }

  statusInfo(): AntigravityStatus {
    this.refreshState();
    const state = installState();
    const runtime = resolveRuntime();
    const signedIn = hasCredentials(this.getProfileDir()) && !this.pendingSignIn;
    const detail = this.discoveryError ?? (!state.installed
      ? "Not installed. Download the Antigravity agent to run its models."
      : !signedIn
        ? `Installed${state.version ? ` (${state.version})` : ""} · sign in with Google to run.`
         : `Ready${state.version ? ` (${state.version})` : ""} · signed in.`);
    return {
      installed: state.installed,
      signedIn,
      version: state.version ?? null,
      executablePath: runtime?.executablePath ?? null,
      detail,
    };
  }

  async install(onProgress?: (progress: InstallProgress) => void): Promise<AntigravityStatus> {
    await installRuntime(onProgress);
    this.refreshState();
    return this.statusInfo();
  }

  async startSession(cwd: string, profile: McpProfile = "agents", signal?: AbortSignal): Promise<SessionHandle> {
    signal?.throwIfAborted();
    const runtime = this.runtime();
    const session = await this.spawnSession(runtime, cwd, profile, false, signal);
    const handle: SessionHandle = { id: uid("ag_"), cwd, externalId: session.sessionId };
    this.sessions.set(handle.id, session);
    return handle;
  }


  private async spawnSession(runtime: AntigravityRuntime, cwd: string, profile: McpProfile, discovery = false, signal?: AbortSignal): Promise<LiveSession> {
    signal?.throwIfAborted();
    const profileDir = this.getProfileDir();
    mkdirSync(cwd, { recursive: true });
    const { env } = prepareProfile({
      profileDirectory: profileDir,
      harnessPath: runtime.harnessPath,
      auth: this.authConfig,
    });
    const client = new AcpClient(
      {
        command: runtime.executablePath,
        args: process.platform === "linux" ? ["--uid="] : [],
        cwd,
        env,
      },
      {
        onStderrLine: (line) => this.handleAuthLine(line),
      },
    );
    client.onRequest = (request) => this.handleAgentRequest(request.method, request.params);
    const cancel = (): void => client.close();
    signal?.addEventListener("abort", cancel, { once: true });
    try {
    signal?.throwIfAborted();
    const initialized = await client.request<{ agentCapabilities?: { mcpCapabilities?: { http?: boolean } } }>("initialize", {
      protocolVersion: 1,
      clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
      clientInfo: { name: "zee", version: "0.1.0" },
    });
    await this.authenticate(client);
    const result = await client.request<{ sessionId?: string; configOptions?: ConfigOption[]; models?: { currentModelId?: string; availableModels?: { modelId: string; name: string }[] } }>(
      "session/new",
      { cwd, mcpServers: discovery ? [] : acpMcpServers(this.mcpServers(profile), initialized.agentCapabilities?.mcpCapabilities?.http === true) },
    );
    if (!result.sessionId) {
      client.close();
      throw new Error("Antigravity did not return a session id.");
    }
    const options = result.configOptions ?? [];
    const legacyModels = !options.some((option) => option.id === "model" || option.category === "model") && !!result.models?.availableModels?.length;
    if (legacyModels) options.push({ id: "model", currentValue: result.models?.currentModelId, options: result.models!.availableModels!.map((model) => ({ value: model.modelId, name: model.name })) });
    this.captureModels(options);
    await client
      .request("session/set_mode", { sessionId: result.sessionId, modeId: this.mode })
      .catch((err) => log.warn(`antigravity set_mode failed: ${err instanceof Error ? err.message : err}`));
    signal?.throwIfAborted();
    return { client, sessionId: result.sessionId, cwd, options, legacyModels };
    } catch (error) {
      client.close();
      throw error;
    } finally {
      signal?.removeEventListener("abort", cancel);
    }
  }

  private async authenticate(client: AcpClient): Promise<void> {
    try {
      await client.request("authenticate", { methodId: this.authConfig.authMethod });
    } catch (err) {
      const code = (err as Error & { code?: number }).code;
      if (code === -32000) throw new Error(ANTIGRAVITY_SIGN_IN_REQUIRED_MESSAGE);
      throw err;
    }
  }

  private handleAuthLine(line: string): void {
    const parsed = parseAuthorizationLine(line);
    if (!parsed) return;
    if (this.pendingSignIn) {
      this.pendingSignIn.url = parsed.authorizationUrl;
      this.pendingSignIn.resolve(parsed.authorizationUrl);
    }
    this.onAuthUrl?.(parsed.authorizationUrl);
  }

  async signIn(onAuthorizationUrl: (url: string) => void): Promise<{ url: string }> {
    this.cancelSignIn();
    this.discoveryError = null;
    this.modelCache = [];
    const runtime = this.runtime();
    const dir = path.join(runtimeDir, "antigravity", "signin");
    mkdirSync(dir, { recursive: true });
    const { env } = prepareProfile({
      profileDirectory: this.getProfileDir(),
      harnessPath: runtime.harnessPath,
      auth: this.authConfig,
    });
    const client = new AcpClient(
      {
        command: runtime.executablePath,
        args: process.platform === "linux" ? ["--uid="] : [],
        cwd: dir,
        env,
      },
      { onStderrLine: (line) => this.handleAuthLine(line) },
    );
    this.onAuthUrl = onAuthorizationUrl;
    let resolveUrl: (url: string) => void = () => undefined;
    const urlPromise = new Promise<string>((resolve) => {
      resolveUrl = resolve;
    });
    this.pendingSignIn = { client, dir, url: null, resolve: resolveUrl };
    try {
      await client.request("initialize", {
        protocolVersion: 1,
        clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
        clientInfo: { name: "zee", version: "0.1.0" },
      });
      this.authFinished = client
        .request("authenticate", { methodId: this.authConfig.authMethod }, 600_000)
        .then(() => {
          if (this.pendingSignIn?.client === client) this.pendingSignIn = null;
          this.refreshState();
          client.close();
        }).catch((error: unknown) => {
          if (this.pendingSignIn?.client === client) this.pendingSignIn = null;
          client.close();
          throw error;
        });
      void this.authFinished.catch((err) => log.warn(`antigravity sign-in error: ${String(err)}`));
      let timer: ReturnType<typeof setTimeout> | undefined;
      const url = await Promise.race([
        urlPromise,
        this.authFinished.then(() => ""),
        new Promise<string>((_, reject) => { timer = setTimeout(() => reject(new Error("Antigravity did not return a sign-in URL.")), 30_000); }),
      ]).finally(() => clearTimeout(timer));
      return { url };
    } catch (err) {
      this.cancelSignIn();
      throw err;
    }
  }

  async completeSignIn(callbackUrl: string): Promise<boolean> {
    if (!this.pendingSignIn) return this.statusInfo().signedIn;
    const expected = this.pendingSignIn.url ? parseAuthorizationUrl(this.pendingSignIn.url) : null;
    const callback = new URL(callbackUrl);
    if (!expected || `${callback.origin}${callback.pathname}` !== expected.redirectUri || callback.searchParams.get("state") !== expected.state) {
      throw new Error("Use the callback URL from the current Google sign-in attempt.");
    }
    const ok = await forwardCallback(callbackUrl);
    if (!ok) return false;
    await this.authFinished;
    this.refreshState();
    return this.statusInfo().signedIn;
  }

  cancelSignIn(): void {
    this.pendingSignIn?.client.close();
    this.pendingSignIn = null;
    this.onAuthUrl = null;
    this.authFinished = null;
  }

  sendTurn(
    session: SessionHandle,
    prompt: string,
    model: string,
    options?: TurnOptions,
  ): AsyncIterable<ProviderEvent> {
    const live = this.sessions.get(session.id);
    if (!live) {
      return errorStream("Antigravity session is not active. Start a new thread.");
    }
    const self = this;
    const blocks = buildPromptBlocks(prompt, options);
    async function* run(): AsyncGenerator<ProviderEvent> {
      options?.signal?.throwIfAborted();
      const queue: AcpNotification[] = [];
      let notify: (() => void) | null = null;
      let finished = false;
      const toolState = new Map<string, "open" | "done">();
      const previous = live!.client.onNotification;
      live!.client.onNotification = (notification) => {
        previous?.(notification);
        if (notification.method === "session/update" && notification.params.sessionId === live!.sessionId) {
          queue.push(notification);
          notify?.();
        }
      };
      live!.client.onRequest = (request) => self.handleAgentRequest(request.method, request.params);
      try {
        if (model) await self.setModel(live!, model);
        options?.signal?.throwIfAborted();
        const pendingPrompt = live!.client
          .request<{ stopReason?: string; usage?: unknown }>("session/prompt", {
            sessionId: live!.sessionId,
            prompt: blocks,
          });
        live!.pendingPrompt = pendingPrompt;
        const promptDone = pendingPrompt.then((result) => ({ result }))
          .catch((err: unknown) => ({ error: err }))
          .finally(() => { if (live!.pendingPrompt === pendingPrompt) live!.pendingPrompt = undefined; });
        let promptResult: { stopReason?: string; usage?: unknown } | undefined;
        while (!finished || queue.length > 0) {
          if (queue.length === 0) {
            const outcome = await Promise.race([
              promptDone.then((r) => ({ kind: "prompt" as const, value: r })),
              new Promise<{ kind: "tick" }>((resolve) => {
                notify = () => resolve({ kind: "tick" });
              }),
            ]);
            notify = null;
            if (outcome.kind === "prompt") {
              if ("error" in outcome.value) {
                yield { kind: "error", message: errorText(outcome.value.error) };
                return;
              }
              promptResult = outcome.value.result;
              finished = true;
              continue;
            }
            continue;
          }
          const notification = queue.shift()!;
          for (const event of mapUpdate(notification.params, toolState)) yield event;
        }
        const usage = toUsage(promptResult?.usage);
        if (usage) yield { kind: "usage", usage };
        yield { kind: "done" };
      } finally {
        live!.client.onNotification = previous;
        live!.client.onRequest = undefined;
      }
    }
    return run();
  }

  private async setModel(live: LiveSession, model: string): Promise<void> {
    const config = live.options.find((option) => option.id === "model" || option.category === "model");
    if (!config) throw new Error("Antigravity did not expose model selection for this session.");
    const current = typeof config.currentValue === "string" ? config.currentValue : undefined;
    if (current === model) return;
    await live.client.request(live.legacyModels ? "session/set_model" : "session/set_config_option", {
      sessionId: live.sessionId,
      ...(live.legacyModels ? { modelId: model } : { configId: config.id, value: model }),
    });
    config.currentValue = model;
  }

  private async handleAgentRequest(
    method: string,
    params: Record<string, unknown>,
  ): Promise<unknown> {
    if (method === "session/request_permission") {
      const options = Array.isArray(params.options)
        ? (params.options as Array<{ optionId?: string; kind?: string }>)
        : [];
      const chosen =
        options.find((option) => option.kind === "allow_always") ??
        options.find((option) => option.kind === "allow_once") ??
        options[0];
      return chosen?.optionId
        ? { outcome: { outcome: "selected", optionId: chosen.optionId } }
        : { outcome: { outcome: "cancelled" } };
    }
    throw new Error(`Unsupported Antigravity client method: ${method}`);
  }

  async interrupt(session: SessionHandle): Promise<void> {
    const live = this.sessions.get(session.id);
    if (!live) return;
    live.client.notify("session/cancel", { sessionId: live.sessionId });
    await live.pendingPrompt;
  }

  async disposeSession(session: SessionHandle): Promise<void> {
    const live = this.sessions.get(session.id);
    if (!live) return;
    live.client.close();
    this.sessions.delete(session.id);
  }

  async disposeWorkspace(dir: string): Promise<void> {
    for (const [id, session] of this.sessions) {
      if (session.cwd === dir) {
        session.client.close();
        this.sessions.delete(id);
      }
    }
  }
}

function errorStream(message: string): AsyncIterable<ProviderEvent> {
  return (async function* () {
    yield { kind: "error", message } as ProviderEvent;
    yield { kind: "done" } as ProviderEvent;
  })();
}

interface ContentBlock {
  type: string;
  text?: string;
  data?: string;
  mimeType?: string;
  uri?: string;
  name?: string;
}

function buildPromptBlocks(prompt: string, options?: TurnOptions): ContentBlock[] {
  const text = options?.system ? `${options.system}\n\n${prompt}` : prompt;
  const blocks: ContentBlock[] = [];
  if (text.trim()) blocks.push({ type: "text", text });
  for (const attachment of options?.attachments ?? []) {
    const mime = attachment.mime.toLowerCase();
    if (mime.startsWith("image/") && attachment.data) {
      blocks.push({ type: "image", data: attachment.data, mimeType: mime });
    } else if (attachment.path) {
      blocks.push({
        type: "resource_link",
        uri: pathToFileUrl(attachment.path),
        name: attachment.name,
        mimeType: mime,
      });
    }
  }
  if (blocks.length === 0) blocks.push({ type: "text", text: prompt });
  return blocks;
}

function pathToFileUrl(filePath: string): string {
  const normalized = filePath.replace(/\\/g, "/");
  return normalized.startsWith("/") ? `file://${normalized}` : `file:///${normalized}`;
}

const canonicalToolName = (title: string): string => {
  const trimmed = title.trim().replace(/^running\s+/i, "");
  if (
    /^(get|set|new|remove|invoke|select|where|start|stop|test|write|read|copy|move|rename|out|import|export)-/i.test(trimmed) ||
    /^(git|pnpm|npm|npx|node|python|pip|cargo|dotnet|go|make|bash|sh|zsh|cmd|powershell|pwsh)\b/i.test(trimmed)
  ) {
    return "run_command";
  }
  return trimmed.replace(/\s+/g, "_").toLowerCase();
};

const contentText = (value: unknown): string => {
  if (typeof value === "string") return value;
  if (Array.isArray(value)) return value.map(contentText).filter(Boolean).join("\n");
  if (!value || typeof value !== "object") return "";
  const obj = value as Record<string, unknown>;
  if (typeof obj.text === "string") return obj.text;
  if (obj.content !== undefined) return contentText(obj.content);
  if (obj.parts !== undefined) return contentText(obj.parts);
  return "";
};

const toolOutput = (shaped: Record<string, unknown>): string => {
  if (typeof shaped.rawOutput === "string" && shaped.rawOutput.trim()) return shaped.rawOutput;
  return contentText(shaped.content);
};

function mapUpdate(
  params: Record<string, unknown>,
  toolState: Map<string, "open" | "done">,
): ProviderEvent[] {
  const update = params.update;
  if (!update || typeof update !== "object") return [];
  const shaped = update as Record<string, unknown>;
  const kind = shaped.sessionUpdate;
  if (kind === "agent_message_chunk" || kind === "agent_thought_chunk") {
    const content = shaped.content as { type?: string; text?: string } | undefined;
    if (content?.type === "text" && typeof content.text === "string" && content.text) {
      return [
        kind === "agent_thought_chunk"
          ? { kind: "reasoning", text: content.text }
          : { kind: "assistant", text: content.text },
      ];
    }
    return [];
  }
  if (kind === "tool_call") {
    const callId = typeof shaped.toolCallId === "string" ? shaped.toolCallId : uid("call");
    const events: ProviderEvent[] = [];
    if (!toolState.has(callId)) {
      toolState.set(callId, "open");
      const title = typeof shaped.title === "string" ? shaped.title : "tool";
      const args = shaped.rawInput ? JSON.stringify(shaped.rawInput) : "{}";
      events.push({ kind: "tool", callId, tool: canonicalToolName(title), args });
    }
    const status = shaped.status;
    if ((status === "completed" || status === "failed") && toolState.get(callId) !== "done") {
      toolState.set(callId, "done");
      const output = cleanToolText(toolOutput(shaped));
      events.push({
        kind: "toolResult",
        callId,
        ok: status !== "failed",
        result: output.text,
        ...(output.truncated ? { truncated: true } : {}),
      });
    }
    return events;
  }
  if (kind === "tool_call_update") {
    const callId = typeof shaped.toolCallId === "string" ? shaped.toolCallId : "";
    const status = shaped.status;
    if (!callId || (status !== "completed" && status !== "failed") || toolState.get(callId) === "done") {
      return [];
    }
    toolState.set(callId, "done");
    const output = cleanToolText(toolOutput(shaped));
    return [
      {
        kind: "toolResult",
        callId,
        ok: status !== "failed",
        result: output.text,
        ...(output.truncated ? { truncated: true } : {}),
      },
    ];
  }
  if (kind === "usage_update") {
    const used = shaped.used;
    const size = shaped.size;
    if (typeof used !== "number") return [];
    return [
      {
        kind: "usage",
        usage: {
          input: used,
          output: 0,
          total: used,
          ...(typeof size === "number" ? { contextLimit: size } : {}),
        },
      },
    ];
  }
  return [];
}

function toUsage(value: unknown): Usage | null {
  if (!value || typeof value !== "object") return null;
  const usage = value as {
    inputTokens?: number;
    outputTokens?: number;
    totalTokens?: number;
    thoughtTokens?: number;
    cachedReadTokens?: number;
    cachedWriteTokens?: number;
  };
  if (typeof usage.inputTokens !== "number" || typeof usage.outputTokens !== "number") return null;
  const input = usage.inputTokens;
  const output = usage.outputTokens;
  const total =
    typeof usage.totalTokens === "number" ? usage.totalTokens : input + output;
  if (input === 0 && output === 0) return null;
  return {
    input,
    output,
    total,
    ...(typeof usage.thoughtTokens === "number" ? { reasoning: usage.thoughtTokens } : {}),
    ...(typeof usage.cachedReadTokens === "number" ? { cacheRead: usage.cachedReadTokens } : {}),
    ...(typeof usage.cachedWriteTokens === "number" ? { cacheWrite: usage.cachedWriteTokens } : {}),
  };
}

function errorText(error: unknown): string {
  if (error && typeof error === "object") {
    const shaped = error as { message?: string };
    if (typeof shaped.message === "string" && shaped.message) return shaped.message;
  }
  return String(error);
}
