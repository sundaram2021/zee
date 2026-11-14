import test from "node:test";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { RpcClient } from "./rpc.js";

class FakeSocket {
  static readonly OPEN = 1;
  static readonly CLOSED = 3;
  static instances: FakeSocket[] = [];
  readyState = 0;
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(readonly url: string) { FakeSocket.instances.push(this); }
  open(): void { this.readyState = FakeSocket.OPEN; this.onopen?.(); }
  close(): void { this.readyState = FakeSocket.CLOSED; this.onclose?.(); }
}

function fakeSockets(t: test.TestContext): void {
  const original = globalThis.WebSocket;
  FakeSocket.instances = [];
  Object.defineProperty(globalThis, "WebSocket", { value: FakeSocket, configurable: true, writable: true });
  t.after(() => Object.defineProperty(globalThis, "WebSocket", { value: original, configurable: true, writable: true }));
}

test("malformed service addresses surface a recoverable error rather than throwing during startup", (t) => {
  fakeSockets(t);
  const client = new RpcClient("ws://127.0.0.1:57876)");
  t.after(() => client.dispose());
  const errors: string[] = [];
  client.onError((error) => errors.push(error.message));
  assert.doesNotThrow(() => client.connect());
  assert.equal(client.state, "closed");
  assert.match(errors[0]!, /address is invalid/);
  assert.equal(FakeSocket.instances.length, 0);
  client.setUrl("ws://127.0.0.1:4130");
  FakeSocket.instances[0]!.open();
  assert.equal(client.state, "open");
});

test("a WebSocket handshake that never opens has a bounded timeout", async (t) => {
  fakeSockets(t);
  const client = new RpcClient("ws://127.0.0.1:4130", 20);
  t.after(() => client.dispose());
  const errors: string[] = [];
  client.onError((error) => errors.push(error.message));
  client.connect();
  await delay(60);
  assert.equal(client.state, "closed");
  assert.equal(FakeSocket.instances[0]?.readyState, FakeSocket.CLOSED);
  assert.match(errors[0]!, /did not connect/);
});

test("network failures are reported and an old socket cannot close a replacement connection", (t) => {
  fakeSockets(t);
  const client = new RpcClient("ws://127.0.0.1:4130");
  t.after(() => client.dispose());
  const errors: string[] = [];
  client.onError((error) => errors.push(error.message));
  client.connect();
  const old = FakeSocket.instances[0]!;
  old.onerror?.();
  assert.ok(errors.some((error) => error.includes("Could not reach")));
  client.setUrl("ws://127.0.0.1:4131");
  FakeSocket.instances[1]!.open();
  old.onclose?.();
  assert.equal(client.state, "open");
});
