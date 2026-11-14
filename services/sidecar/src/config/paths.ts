import os from "node:os";
import path from "node:path";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, renameSync } from "node:fs";

export const homeDir = os.homedir();
const workspaceArg = process.argv.indexOf("--workspace");
export const workspacePath = path.resolve(process.env.ZEE_WORKSPACE ?? (workspaceArg >= 0 ? process.argv[workspaceArg + 1] : undefined) ?? process.cwd());

export const configPaths = {
  opencode: path.join(homeDir, ".config", "opencode", "opencode.json"),
  opencodeJsonc: path.join(homeDir, ".config", "opencode", "opencode.jsonc"),
  antigravityMcp: path.join(homeDir, ".gemini", "antigravity", "mcp_config.json"),
  antigravityIdeMcp: path.join(homeDir, ".gemini", "antigravity-ide", "mcp_config.json"),
};

export const skillDirs = [
  path.join(homeDir, ".agents", "skills"),
  path.join(homeDir, ".config", "opencode", "skills"),
  path.join(homeDir, ".claude", "skills"),
];

export const legacyRuntimeDir = path.join(homeDir, ".orchestrator");
export const runtimeDir = path.join(homeDir, ".zee");

const ensureRuntimeDir = (): void => {
  if (existsSync(runtimeDir)) return;
  try {
    if (existsSync(legacyRuntimeDir)) {
      renameSync(legacyRuntimeDir, runtimeDir);
      return;
    }
  } catch {
    /* fall back to a fresh directory if the legacy one cannot be moved */
  }
  mkdirSync(runtimeDir, { recursive: true });
};

ensureRuntimeDir();

export const openCodeBridgeConfig = path.join(runtimeDir, "opencode.merged.json");
const profileDir = path.join(runtimeDir, "profiles", workspaceKey(workspacePath));
export const openCodeAgentConfig = path.join(profileDir, "opencode.agents.json");
export const openCodeZeeConfig = path.join(profileDir, "opencode.zee.json");
export const openCodeBridgeConfigs = {
  agents: openCodeAgentConfig,
  zee: openCodeZeeConfig,
} as const;

export const eventsDir = path.join(runtimeDir, "events");

export const userConfigPath = path.join(runtimeDir, "config.json");

export const worktreesDir = path.join(runtimeDir, "worktrees");

export const memoryDir = path.join(runtimeDir, "memory");

export function workspaceKey(workspace: string): string {
  const normalized = path.resolve(workspace).replace(/\\/g, "/");
  return createHash("sha1").update(process.platform === "win32" ? normalized.toLowerCase() : normalized).digest("hex").slice(0, 16);
}

export function journalPath(workspace: string): string {
  return workspaceDataPath(eventsDir, workspace, ".jsonl");
}

export function memoryPath(workspace: string): string {
  return workspaceDataPath(memoryDir, workspace, ".json");
}

export function workspaceDataPath(dir: string, workspace: string, extension: string): string {
  const canonical = path.join(dir, `${workspaceKey(workspace)}${extension}`);
  const legacy = path.join(dir, `${createHash("sha1").update(workspace).digest("hex").slice(0, 16)}${extension}`);
  return !existsSync(canonical) && existsSync(legacy) ? legacy : canonical;
}
