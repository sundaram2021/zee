import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { connectHttp } from "./McpClient.js";

test("HTTP MCP echoes session/auth headers and reads the matching SSE reply without waiting for EOF", async (t) => {
  let initialized = false;
  const server = http.createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += String(chunk);
    const message = JSON.parse(body) as { id?: number; method: string };
    assert.equal(req.headers.authorization, "Bearer test");
    if (message.method !== "initialize") {
      assert.equal(req.headers["mcp-session-id"], "test-session");
      assert.equal(req.headers["mcp-protocol-version"], "2025-03-26");
    } else assert.equal(req.headers["mcp-protocol-version"], undefined);
    if (message.method === "notifications/initialized") { initialized = true; res.writeHead(202).end(); return; }
    if (message.method === "initialize") {
      res.writeHead(200, { "content-type": "application/json", "mcp-session-id": "test-session" });
      res.end(JSON.stringify({ jsonrpc: "2.0", id: message.id, result: { protocolVersion: "2025-03-26", capabilities: {} } }));
      return;
    }
    assert.equal(initialized, true);
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write(`data: ${JSON.stringify({ jsonrpc: "2.0", id: 999, result: { tools: [{ name: "wrong" }] } })}\r\n\r\n`);
    res.write(`data: ${JSON.stringify({ jsonrpc: "2.0", id: message.id, result: { tools: [{ name: "correct", inputSchema: { type: "object" } }] } })}\r\n\r\n`);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => { server.closeAllConnections(); server.close(); });
  const address = server.address();
  assert.ok(address && typeof address !== "string");
  const connection = await connectHttp(`http://127.0.0.1:${address.port}/mcp`, { Authorization: "Bearer test", "MCP-Protocol-Version": "stale-version" });
  t.after(() => connection.close());
  const tools = await connection.listTools();
  assert.deepEqual(tools.map((tool) => tool.name), ["correct"]);
  assert.ok(tools[0]!.schemaChars > 0);
});
