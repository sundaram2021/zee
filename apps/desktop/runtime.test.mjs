import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import os from "node:os";
import { copyIfChanged } from "./runtime.mjs";

test("an identical bundled Node runtime can be prepared while it is running", async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "zee-runtime-copy-"));
  const runtime = path.join(dir, process.platform === "win32" ? "node.exe" : "node");
  let child;
  try {
    assert.equal(await copyIfChanged(process.execPath, runtime), true);
    child = spawn(runtime, ["-e", "process.stdin.resume(); process.stdin.on('end',()=>process.exit(0)); process.stdout.write('ready\\n')"], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    const exited = once(child, "exit");
    await once(child.stdout, "data");
    assert.equal(await copyIfChanged(process.execPath, runtime), false);
    assert.equal(child.exitCode, null);
    child.stdin.end();
    await exited;
  } finally {
    if (child?.exitCode === null) { const exited = once(child, "exit"); child.kill(); await exited; }
    await rm(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  }
});

test("different content of the same size still replaces a stale resource", async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "zee-runtime-content-"));
  try {
    const source = path.join(dir, "source");
    const destination = path.join(dir, "destination");
    await writeFile(source, "new");
    await writeFile(destination, "old");
    assert.equal(await copyIfChanged(source, destination), true);
    assert.equal(await readFile(destination, "utf8"), "new");
  } finally { await rm(dir, { recursive: true, force: true }); }
});
