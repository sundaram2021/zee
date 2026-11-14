import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

test("the stdio HTTP proxy negotiates protocol headers and completes initialization before forwarding tools", async (t) => {
  let initialized = false;
  const versions: (string | string[] | undefined)[] = [];
  const server = http.createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += String(chunk);
    const message = JSON.parse(body) as { id?: number; method: string };
    if (message.method === "initialize") {
      versions.push(req.headers["mcp-protocol-version"]);
      res.writeHead(200, { "content-type": "text/event-stream", "mcp-session-id": "proxy-session" });
      res.end(`data: ${JSON.stringify({ jsonrpc: "2.0", id: message.id, result: { protocolVersion: "2025-06-18", capabilities: {} } })}\n\n`);
      return;
    }
    versions.push(req.headers["mcp-protocol-version"]);
    if (req.headers["mcp-protocol-version"] !== "2025-06-18" || req.headers["mcp-session-id"] !== "proxy-session") {
      res.writeHead(400).end("Incorrect negotiated MCP headers");
      return;
    }
    if (message.method === "notifications/initialized") {
      await delay(40);
      initialized = true;
      res.writeHead(202).end();
      return;
    }
    if (!initialized) { res.writeHead(400).end("Initialization is incomplete"); return; }
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ jsonrpc: "2.0", id: message.id, result: { tools: [{ name: "proxy_tool" }] } }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => { server.closeAllConnections(); server.close(); });
  const address = server.address();
  assert.ok(address && typeof address !== "string");
  const child = spawn(process.execPath, ["--import", import.meta.resolve("tsx"), fileURLToPath(new URL("./StdioProxy.ts", import.meta.url))], {
    env: { ...process.env, ZEE_MCP_URL: `http://127.0.0.1:${address.port}/mcp`, ZEE_MCP_HEADERS: "{}" },
    stdio: ["pipe", "pipe", "pipe"], windowsHide: true,
  });
  child.stderr.resume();
  const exited = once(child, "exit");
  t.after(async () => { child.kill(); await exited; });
  const pending = new Map<number, { resolve: (value: Record<string, unknown>) => void; reject: (error: Error) => void }>();
  createInterface({ input: child.stdout }).on("line", (line) => {
    const reply = JSON.parse(line) as { id: number; result?: Record<string, unknown>; error?: { message: string } };
    const request = pending.get(reply.id);
    if (!request) return;
    pending.delete(reply.id);
    if (reply.error) request.reject(new Error(reply.error.message)); else request.resolve(reply.result ?? {});
  });
  const request = (id: number, method: string, params = {}): Promise<Record<string, unknown>> => new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Proxy request timed out: ${method}`)), 5000);
    pending.set(id, { resolve: (value) => { clearTimeout(timer); resolve(value); }, reject: (error) => { clearTimeout(timer); reject(error); } });
    child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
  });
  const result = await request(1, "initialize", { protocolVersion: "2024-11-05" });
  assert.equal(result.protocolVersion, "2025-06-18");
  child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
  assert.deepEqual((await request(2, "tools/list")).tools, [{ name: "proxy_tool" }]);
  assert.deepEqual(versions, [undefined, "2025-06-18", "2025-06-18"]);
});
