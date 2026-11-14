import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fromAntigravity, fromOpenCode } from "./mcpConfig.js";

test("imports Antigravity stdio MCP commands, arguments, environment and disabled state", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "zee-mcp-"));
  try {
    const file = path.join(dir, "mcp.json");
    writeFileSync(file, JSON.stringify({ mcpServers: { local: { command: "npx", args: ["-y", "example"], env: { MODE: "test" }, disabled: true }, remote: { serverUrl: "https://example.test/mcp?token=secret", headers: { Authorization: "Bearer test" } } } }));
    const servers = fromAntigravity(file, "antigravity");
    assert.deepEqual(servers[0]?.transport, { kind: "stdio", command: "npx", args: ["-y", "example"], env: { MODE: "test" } });
    assert.equal(servers[0]?.config.enabled, false);
    assert.equal(servers[1]?.config.detail, "https://example.test/mcp");
    assert.equal(servers[1]?.config.route, false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test("reads OpenCode JSONC and normalizes remote transport to the contract", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "zee-mcp-"));
  try {
    const file = path.join(dir, "opencode.jsonc");
    writeFileSync(file, '{ // user config\n "mcp": { "remote": {"type":"remote", "url":"https://example.test/mcp",},}, }');
    const servers = fromOpenCode(file);
    assert.equal(servers[0]?.config.transport, "http");
    assert.equal(servers[0]?.transport?.kind, "http");
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
