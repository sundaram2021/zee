import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { workspaceDataPath, workspaceKey } from "./paths.js";

test("canonical workspace keys preserve existing legacy journals and memory", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "zee-paths-"));
  const workspace = `${dir}${path.sep}project${path.sep}..`;
  try {
    const legacy = path.join(dir, `${createHash("sha1").update(workspace).digest("hex").slice(0, 16)}.jsonl`);
    writeFileSync(legacy, "history");
    assert.equal(workspaceDataPath(dir, workspace, ".jsonl"), legacy);
    const canonical = path.join(dir, `${workspaceKey(workspace)}.jsonl`);
    writeFileSync(canonical, "new history");
    assert.equal(workspaceDataPath(dir, workspace, ".jsonl"), canonical);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
