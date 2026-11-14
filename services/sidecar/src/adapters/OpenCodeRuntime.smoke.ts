import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { OpenCodeServer } from "./OpenCodeServer.js";
import { buildBridgeConfig } from "../mcp/OpenCodeMcpBridge.js";

const temp = await mkdtemp(path.join(os.tmpdir(), "zee-opencode-runtime-"));
const profile = path.join(temp, "opencode.json");
const env = {
  ...process.env,
  HOME: temp, USERPROFILE: temp,
  XDG_CONFIG_HOME: path.join(temp, "config"), XDG_DATA_HOME: path.join(temp, "data"),
  XDG_CACHE_HOME: path.join(temp, "cache"), XDG_STATE_HOME: path.join(temp, "state"),
  OPENCODE_CONFIG: profile, OPENCODE_CONFIG_CONTENT: "{}", OPENCODE_CONFIG_DIR: path.join(temp, "config"),
};
const server = new OpenCodeServer(env);
try {
  await writeFile(profile, JSON.stringify(buildBridgeConfig([])), { mode: 0o600 });
  const url = await server.url(temp);
  const response = await fetch(`${url}/config`);
  assert.equal(response.ok, true);
  const config = await response.json() as { snapshot?: boolean };
  assert.equal(config.snapshot, false);
  const session = await server.createSession({ providerID: "opencode", modelID: "test" }, "Zee runtime smoke", temp);
  assert.ok(session);
  assert.equal((await fetch(`${url}/session/${session}`)).ok, true);
  await server.abort(session);
  const cancelled = new OpenCodeServer(env);
  const starting = cancelled.url(temp);
  const stopped = assert.rejects(starting, /startup cancelled/);
  await cancelled.dispose();
  await stopped;
  await assert.rejects(cancelled.url(temp), /disposed/);
  console.log("Real OpenCode startup, profile validation, SSE, session creation, abort, and disposal during startup passed without inference.");
} finally {
  await server.dispose();
  await rm(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
