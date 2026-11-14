import test from "node:test";
import assert from "node:assert/strict";
import { acpMcpServers, type RoutedMcpServer } from "./McpRouting.js";

const servers: RoutedMcpServer[] = [
  { name: "zee", transport: { kind: "http", url: "http://127.0.0.1:4123/mcp", headers: { Authorization: "Bearer test" } } },
  { name: "local", transport: { kind: "stdio", command: "tool", args: ["mcp"], env: { MODE: "test" } } },
];

test("ACP gets HTTP and stdio MCP servers with the protocol's named value arrays", () => {
  assert.deepEqual(acpMcpServers(servers, true), [
    { name: "zee", type: "http", url: "http://127.0.0.1:4123/mcp", headers: [{ name: "Authorization", value: "Bearer test" }] },
    { name: "local", command: "tool", args: ["mcp"], env: [{ name: "MODE", value: "test" }] },
  ]);
});

test("ACP runtimes without HTTP MCP capability receive a stdio proxy, with credentials in environment", () => {
  const [proxy] = acpMcpServers(servers, false);
  assert.equal(proxy?.command, process.execPath);
  assert.equal(JSON.stringify(proxy?.args).includes("Bearer test"), false);
  assert.deepEqual(proxy?.env, [{ name: "ZEE_MCP_URL", value: "http://127.0.0.1:4123/mcp" }, { name: "ZEE_MCP_HEADERS", value: '{"Authorization":"Bearer test"}' }]);
});
