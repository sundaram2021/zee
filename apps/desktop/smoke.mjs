import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { createInterface } from "node:readline";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import os from "node:os";
import path from "node:path";

const resources = fileURLToPath(new URL("src-tauri/resources/", import.meta.url));
const temp = await mkdtemp(path.join(process.env.ZEE_SMOKE_ROOT ?? os.tmpdir(), "zee-packaged-"));
const workspace = path.join(temp, "workspace");
await mkdir(workspace);
const child = spawn(path.join(resources, process.platform === "win32" ? "node.exe" : "node"), [path.join(resources, "sidecar.mjs")], {
  cwd: workspace,
  env: {
    ...process.env, PATH: "", HOME: temp, USERPROFILE: temp,
    APPDATA: path.join(temp, "AppData"), LOCALAPPDATA: path.join(temp, "LocalAppData"),
    XDG_CONFIG_HOME: path.join(temp, ".config"), XDG_DATA_HOME: path.join(temp, ".local", "share"),
    ZEE_WORKSPACE: workspace, ZEE_PORT: "0", ZEE_UPDATER: "0", OPENCODE_CONFIG: "",
  },
  stdio: ["pipe", "pipe", "pipe"], windowsHide: true,
});
let diagnostics = "";
child.stderr.on("data", (chunk) => { diagnostics += String(chunk); });
const exit = once(child, "exit");
try {
  const wsUrl = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Packaged startup timed out: ${diagnostics}`)), 20_000);
    const lines = createInterface({ input: child.stdout });
    lines.on("line", (line) => { if (line.startsWith("ZEE_WS=")) { clearTimeout(timer); resolve(line.slice(7)); } });
    child.once("error", (error) => { clearTimeout(timer); reject(error); });
    child.once("exit", (code) => { clearTimeout(timer); reject(new Error(`Packaged sidecar exited ${code}: ${diagnostics}`)); });
  });
  const socket = new WebSocket(wsUrl);
  await once(socket, "open");
  const snapshot = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("Snapshot timed out")), 5000);
    socket.onmessage = (event) => {
      const reply = JSON.parse(String(event.data));
      if (reply.id !== "snapshot") return;
      clearTimeout(timer);
      if (reply.ok) resolve(reply.result); else reject(new Error(reply.error));
    };
    socket.send(JSON.stringify({ id: "snapshot", method: "getSnapshot" }));
  });
  assert.equal(snapshot.config.workspace, workspace);
  assert.equal(snapshot.config.harnesses.length, 2);
  assert.equal(snapshot.config.model.id, "");
  assert.equal(snapshot.threads[0].kind, "zee");
  const mcpUrl = wsUrl.replace("ws:", "http:") + "/mcp";
  const response = await fetch(mcpUrl, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }) });
  const tools = await response.json();
  assert.ok(tools.result.tools.some((tool) => tool.name === "delegate_task"));
  socket.close();
  child.stdin.write("ZEE_SHUTDOWN\n");
  const result = await Promise.race([exit, new Promise((_, reject) => { const timer = setTimeout(() => reject(new Error("Packaged service did not shut down cleanly")), 10_000); timer.unref(); })]);
  assert.equal(result[0], 0);
  console.log("Packaged startup, snapshot, orchestration MCP, and graceful shutdown passed from an unrelated directory with an empty PATH.");
} finally {
  if (child.exitCode === null) child.kill();
  await rm(temp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
