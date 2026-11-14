import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { isActiveStatus, type AppConfig } from "@zee/contracts";
import { Zee, type ZeeDeps } from "./Zee.js";
import { AdapterManager } from "./adapters/AdapterManager.js";
import type { HarnessAdapter, ProviderEvent, SessionHandle } from "./adapters/HarnessAdapter.js";
import { EventStore } from "./event/EventStore.js";
import { ReadModel } from "./event/ReadModel.js";
import { Broadcaster } from "./Broadcaster.js";
import { MemoryStore } from "./memory/MemoryStore.js";
import { OpenCodeAdapter } from "./adapters/OpenCodeAdapter.js";
import { OpenCodeServerPool, type ServerHandle } from "./adapters/OpenCodeServerPool.js";
import { settlesWithin } from "./util/abort.js";

class Runtime implements HarnessAdapter {
  readonly name: string;
  readonly color = "#888";
  readonly status = "connected";
  readonly canExecute = true;
  held = false;
  starting: Promise<void> | undefined;
  sessions = 0;
  active = 0;
  peak = 0;
  calls: { prompt: string; model: string; session: SessionHandle }[] = [];
  releases = new Map<string, () => void>();
  constructor(readonly id: string) { this.name = id; }
  async detect() { return true; }
  async start() {}
  async stop() { for (const release of this.releases.values()) release(); }
  async models() { return [{ id: `${this.id}/test`, name: "Test" }]; }
  async startSession(cwd: string): Promise<SessionHandle> { const id = `${this.id}-${++this.sessions}`; await this.starting; return { id, cwd }; }
  async *sendTurn(session: SessionHandle, prompt: string, model: string): AsyncGenerator<ProviderEvent> {
    this.calls.push({ session, prompt, model });
    this.peak = Math.max(this.peak, ++this.active);
    try {
      if (this.held) await new Promise<void>((resolve) => this.releases.set(session.id, resolve));
      else await delay(5);
      yield { kind: "assistant", text: `Result: ${prompt}` };
      yield { kind: "done" };
    } finally { this.active--; this.releases.delete(session.id); }
  }
  async interrupt(session: SessionHandle) { this.releases.get(session.id)?.(); }
  async disposeSession() {}
}

async function fixture(limit = 8) {
  const opencode = new Runtime("opencode");
  const antigravity = new Runtime("antigravity");
  const adapters = new AdapterManager();
  adapters.register(opencode);
  adapters.register(antigravity);
  const config: AppConfig = {
    workspace: "/repo", model: { harness: "opencode", id: "opencode/test", name: "Test" },
    harnesses: await Promise.all([opencode, antigravity].map(async (runtime) => ({ id: runtime.id, name: runtime.name, color: runtime.color, enabled: true, status: runtime.status, detail: "", models: await runtime.models() }))),
    mcp: [], skills: [], updates: { autoUpdate: false, developerSettings: false }, version: "test",
  };
  let next = 0;
  const worktrees = {
    acquire: async () => { const threadId = `th_${++next}`; return { threadId, handle: { dir: `/trees/${threadId}`, branch: `orch/${threadId}` } }; },
    create: async () => null, startWarm: () => undefined, stopWarm: async () => undefined,
  };
  const readModel = new ReadModel(config);
  const deps: ZeeDeps = {
    workspace: "/repo", adapters, readModel, store: new EventStore(), bus: new Broadcaster(), memory: new MemoryStore(),
    config: { assemble: async () => config, setModel: (model: AppConfig["model"]) => { config.model = model; } } as ZeeDeps["config"],
    mcp: { revision: 0, subscribe: () => () => undefined, connectEnabled: async () => undefined } as unknown as ZeeDeps["mcp"],
    skills: { systemPrompt: () => "", matchInvocation: () => null } as unknown as ZeeDeps["skills"],
    worktrees: worktrees as unknown as ZeeDeps["worktrees"], updates: {} as ZeeDeps["updates"],
  };
  const previous = process.env.ZEE_MAX_CONCURRENT_AGENTS;
  process.env.ZEE_MAX_CONCURRENT_AGENTS = String(limit);
  const zee = new Zee(deps);
  if (previous === undefined) delete process.env.ZEE_MAX_CONCURRENT_AGENTS; else process.env.ZEE_MAX_CONCURRENT_AGENTS = previous;
  await zee.init();
  return { zee, opencode, antigravity, config, worktrees, deps };
}

async function until(condition: () => boolean) {
  for (let i = 0; i < 300; i++) { if (condition()) return; await delay(10); }
  assert.fail("Condition did not become true");
}

test("simultaneous instructions serialize and reuse one native session", async (t) => {
  const { zee, opencode } = await fixture();
  t.after(() => zee.shutdown());
  await Promise.all([zee.sendMessage("th_zee", "one"), zee.sendMessage("th_zee", "two"), zee.sendMessage("th_zee", "three")]);
  await until(() => zee.threadView("th_zee")?.messages.filter((m) => m.role === "assistant" && m.text).length === 3);
  assert.deepEqual(opencode.calls.map((call) => call.prompt), ["one", "two", "three"]);
  assert.equal(opencode.sessions, 1);
  assert.equal(opencode.peak, 1);
});

test("changing the orchestrator harness takes effect on its next turn", async (t) => {
  const { zee, opencode, antigravity } = await fixture();
  t.after(() => zee.shutdown());
  await zee.sendMessage("th_zee", "first");
  await until(() => zee.threadView("th_zee")?.status === "idle");
  await zee.handle({ kind: "SetModel", model: { harness: "antigravity", id: "antigravity/test", name: "Test" } });
  await zee.sendMessage("th_zee", "second");
  await until(() => antigravity.calls.length === 1 && zee.threadView("th_zee")?.status === "idle");
  assert.equal(opencode.calls.length, 1);
  assert.equal(zee.threadView("th_zee")?.harness, "antigravity");
  assert.match(antigravity.calls[0]!.prompt, /first[\s\S]*second/);
});

test("24 delegated tasks use distinct worktrees and respect the execution limit", async (t) => {
  const { zee, opencode } = await fixture(3);
  t.after(() => zee.shutdown());
  const ids = await Promise.all(Array.from({ length: 24 }, (_, i) => zee.spawnThread({ prompt: `Task ${i}` })));
  await until(() => ids.every((id) => zee.threadView(id)?.status === "done"));
  assert.equal(new Set(opencode.calls.map((call) => call.session.cwd)).size, 24);
  assert.ok(opencode.peak <= 3);
  assert.equal(opencode.calls.length, 24);
});

test("a waiting parent does not deadlock its child when the limit is one", async (t) => {
  const { zee, opencode } = await fixture(1);
  t.after(() => zee.shutdown());
  opencode.held = true;
  const parent = await zee.spawnThread({ prompt: "parent" });
  await until(() => opencode.active === 1);
  const child = await zee.spawnThread({ prompt: "child", parentId: parent });
  assert.equal(zee.threadView(child)?.status, "queued");
  opencode.held = false;
  const result = await zee.awaitThread(child, 3000);
  assert.equal(result?.status, "done");
});

test("stop during session startup prevents a prompt from running", async (t) => {
  const { zee, opencode } = await fixture();
  t.after(() => zee.shutdown());
  let release = () => {};
  opencode.starting = new Promise<void>((resolve) => { release = resolve; });
  const id = await zee.spawnThread({ prompt: "never run" });
  await until(() => zee.threadView(id)?.status === "starting");
  const stopping = zee.interrupt(id);
  release();
  await stopping;
  assert.equal(opencode.calls.length, 0);
  assert.equal(zee.threadView(id)?.status, "stopped");
});

test("stopping cancels queued instructions and continuation retains the session", async (t) => {
  const { zee, opencode } = await fixture();
  t.after(() => zee.shutdown());
  opencode.held = true;
  const id = await zee.spawnThread({ prompt: "first" });
  await until(() => opencode.active === 1);
  await zee.sendMessage(id, "cancel this queued instruction");
  await zee.interrupt(id);
  opencode.held = false;
  await zee.sendMessage(id, "continue");
  await until(() => !isActiveStatus(zee.threadView(id)!.status));
  assert.deepEqual(opencode.calls.map((call) => call.prompt), ["first", "continue"]);
  assert.equal(opencode.sessions, 1);
});

test("unavailable harnesses and failed isolation never execute in the shared workspace", async (t) => {
  const { zee, config, worktrees, opencode, deps } = await fixture();
  t.after(() => zee.shutdown());
  config.harnesses[1]!.enabled = false;
  deps.readModel.setConfig(config);
  await assert.rejects(zee.spawnThread({ prompt: "task", harness: "antigravity" }), /not ready/);
  worktrees.acquire = async () => null as unknown as Awaited<ReturnType<typeof worktrees.acquire>>;
  await assert.rejects(zee.spawnThread({ prompt: "task" }), /isolated worktree/);
  assert.equal(opencode.calls.length, 0);
});

test("queued instructions remain recoverable after a service restart", async (t) => {
  const { zee, opencode, deps } = await fixture();
  opencode.held = true;
  await zee.sendMessage("th_zee", "active instruction");
  await until(() => opencode.active === 1);
  await zee.sendMessage("th_zee", "preserve this queued instruction");
  assert.equal(zee.threadView("th_zee")?.pendingTurns?.[0]?.text, "preserve this queued instruction");
  await zee.shutdown();
  const recovered = new Zee(deps);
  t.after(() => recovered.shutdown());
  await recovered.init();
  assert.equal(recovered.threadView("th_zee")?.pendingTurns?.length, 0);
  assert.ok(recovered.threadView("th_zee")?.messages.some((message) => message.details === "preserve this queued instruction"));
});

for (const stage of ["server startup", "session creation"] as const) {
  test(`stop during actual OpenCode adapter ${stage} never submits the prompt, including after late startup completion`, async (t) => {
    const { zee, deps } = await fixture();
    let release = () => {};
    const gate = new Promise<void>((resolve) => { release = resolve; });
    let waiting = false;
    let submitted = 0;
    let disposed = 0;
    const server: ServerHandle = {
      url: async () => { if (stage === "server startup") { waiting = true; await gate; } return "http://127.0.0.1:0"; },
      createSession: async () => { if (stage === "session creation") { waiting = true; await gate; } return "session-test"; },
      sendMessage: async () => { submitted++; }, abort: async () => undefined, summarize: async () => true,
      providerLimits: async () => new Map(), subscribe: () => () => undefined,
      dispose: async () => { disposed++; },
    };
    const adapter = new OpenCodeAdapter({ pool: new OpenCodeServerPool(() => server, () => ({})), probe: async () => ({ stdout: "1.19.0", stderr: "", failed: false, code: 0 }) });
    await adapter.start();
    deps.adapters.register(adapter);
    t.after(async () => { release(); await zee.shutdown(); await adapter.stop(); });
    const id = await zee.spawnThread({ prompt: "Do not submit this cancelled task" });
    await until(() => waiting);
    assert.equal(await settlesWithin(zee.interrupt(id), 1000), true, "Stop must not wait for model inference or late initialization");
    assert.equal(zee.threadView(id)?.status, "stopped");
    release();
    await delay(20);
    assert.equal(submitted, 0);
    assert.ok(disposed >= 1);
    assert.equal(zee.threadView(id)?.status, "stopped");
  });
}

test("cancellation force-disposes an unresponsive harness after a bounded grace period", async (t) => {
  const { zee, opencode, deps } = await fixture();
  deps.cancellationGraceMs = 10;
  t.after(() => zee.shutdown());
  opencode.held = true;
  opencode.interrupt = async () => new Promise<void>(() => {});
  let forced = 0;
  opencode.disposeSession = async () => { forced++; for (const release of opencode.releases.values()) release(); };
  const id = await zee.spawnThread({ prompt: "cancel unresponsive task" });
  await until(() => opencode.active === 1);
  assert.equal(await settlesWithin(zee.interrupt(id), 1000), true);
  assert.equal(zee.threadView(id)?.status, "stopped");
  assert.equal(opencode.active, 0);
  assert.equal(forced, 1);
  opencode.held = false;
  await zee.sendMessage(id, "Continue in a new session");
  await until(() => zee.threadView(id)?.status === "done");
  assert.equal(opencode.sessions, 2);
});
