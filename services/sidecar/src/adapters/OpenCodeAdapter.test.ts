import { test } from "node:test";
import assert from "node:assert/strict";
import { OpenCodeAdapter, parseRunLine } from "./OpenCodeAdapter.js";
import { OpenCodeServerPool, type ServerHandle } from "./OpenCodeServerPool.js";
import type { ServerEvent } from "./OpenCodeServer.js";
import type { ProviderEvent } from "./HarnessAdapter.js";
import { setTimeout as delay } from "node:timers/promises";

test("parses streamed text parts", () => {
  const line = JSON.stringify({
    type: "text",
    timestamp: 1,
    sessionID: "ses_1",
    part: { type: "text", text: "pong" },
  });
  assert.deepEqual(parseRunLine(line), [{ kind: "assistant", text: "pong" }]);
});

test("parses tool calls with completed state", () => {
  const line = JSON.stringify({
    type: "tool",
    part: {
      type: "tool",
      tool: "bash",
      callID: "call_1",
      state: { status: "completed", input: { cmd: "ls" }, output: "file.ts" },
    },
  });
  const events = parseRunLine(line);
  assert.equal(events[0]?.kind, "tool");
  assert.equal(events[1]?.kind, "toolResult");
  assert.equal(events[1] && "result" in events[1] ? events[1].result : "", "file.ts");
});

test("ignores step lifecycle lines and non-json", () => {
  assert.deepEqual(parseRunLine(JSON.stringify({ type: "step_start", part: {} })), []);
  assert.deepEqual(parseRunLine(JSON.stringify({ type: "step_finish", part: {} })), []);
  assert.deepEqual(parseRunLine("not json"), []);
});

test("surfaces error lines", () => {
  const events = parseRunLine(JSON.stringify({ type: "error", error: { message: "boom" } }));
  assert.deepEqual(events, [{ kind: "error", message: "boom" }]);
});

function fixture() {
  const listeners = new Set<(event: ServerEvent) => void>();
  const server: ServerHandle = {
    url: async () => "http://127.0.0.1:0", createSession: async () => "session-test",
    sendMessage: async () => undefined, abort: async () => undefined, summarize: async () => true,
    subscribe: (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    providerLimits: async () => new Map([["opencode/test", 100_000]]), dispose: async () => undefined,
  };
  const adapter = new OpenCodeAdapter({
    pool: new OpenCodeServerPool(() => server, () => ({})),
    probe: async () => ({ code: 0, failed: false, stdout: "1.19.0", stderr: "" }),
    terminalEventTimeoutMs: 100,
  });
  const emit = (type: string, properties: Record<string, unknown> = {}): void => {
    for (const listener of listeners) listener({ type, properties: { sessionID: "session-test", ...properties } });
  };
  const collect = async (): Promise<ProviderEvent[]> => {
    const session = await adapter.startSession("/worktree");
    const events: ProviderEvent[] = [];
    for await (const event of adapter.sendTurn(session, "Task", "opencode/test")) events.push(event);
    return events;
  };
  return { adapter, server, emit, collect, listeners };
}

test("POST completion does not drop delayed SSE text, tool results, or usage", async (t) => {
  const { adapter, server, emit, collect, listeners } = fixture();
  t.after(() => adapter.stop());
  await adapter.start();
  server.sendMessage = async () => {
    setTimeout(() => {
      emit("message.part.updated", { part: { id: "text", type: "text", text: "Final answer", time: { end: 1 } } });
      emit("message.part.updated", { part: { id: "tool", type: "tool", callID: "call", tool: "read", state: { status: "completed", input: { path: "a.ts" }, output: "Tool output" } } });
      emit("message.updated", { info: { role: "assistant", modelID: "test", providerID: "opencode", tokens: { input: 12, output: 3 } } });
      emit("session.idle");
    }, 40);
  };
  let settled = false;
  const turn = collect().then((events) => { settled = true; return events; });
  await delay(10);
  assert.equal(settled, false);
  const events = await turn;
  assert.deepEqual(events.map((event) => event.kind), ["assistant", "tool", "toolResult", "usage", "done"]);
  assert.equal(events[0]?.kind === "assistant" && events[0].text, "Final answer");
  assert.equal(events[2]?.kind === "toolResult" && events[2].result, "Tool output");
  assert.equal(listeners.size, 0);
});

test("missing terminal SSE confirmation reports an error instead of premature success", async (t) => {
  const { adapter, collect } = fixture();
  t.after(() => adapter.stop());
  await adapter.start();
  const events = await collect();
  assert.deepEqual(events.map((event) => event.kind), ["error"]);
  assert.match(events[0]?.kind === "error" ? events[0].message : "", /did not confirm turn completion/);
});

test("an HTTP failure arriving after terminal SSE is not reported as a successful turn", async (t) => {
  const { adapter, server, emit, collect } = fixture();
  t.after(() => adapter.stop());
  await adapter.start();
  server.sendMessage = async () => {
    emit("session.status", { status: { type: "idle" } });
    await delay(10);
    throw new Error("POST failed");
  };
  const events = await collect();
  assert.deepEqual(events.map((event) => event.kind), ["error"]);
  assert.equal(events[0]?.kind === "error" && events[0].message, "POST failed");
});
