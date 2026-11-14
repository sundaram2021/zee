import { readFileSync } from "node:fs";
import { parse, type ParseError } from "jsonc-parser";
import type { McpServerConfig } from "@zee/contracts";
import { configPaths } from "../config/paths.js";
import { asStringRecord } from "../util/coerce.js";
import { logger } from "../util/logger.js";

const log = logger("mcp:config");

const expand = (value: string): string => value.replace(/\$\{(?:env:)?([^}]+)\}|\{env:([^}]+)\}/g, (placeholder: string, first: string | undefined, second: string | undefined) => process.env[first ?? second ?? ""] ?? placeholder);
const expandRecord = (value: unknown): Record<string, string> => Object.fromEntries(Object.entries(asStringRecord(value)).map(([key, value]) => [key, expand(value)]));

const readJson = (file: string): Record<string, unknown> | null => {
  try {
    const errors: ParseError[] = [];
    const value: unknown = parse(readFileSync(file, "utf8"), errors, { allowTrailingComma: true });
    if (errors.length || !value || typeof value !== "object" || Array.isArray(value)) return null;
    return value as Record<string, unknown>;
  } catch {
    return null;
  }
};

export type McpTransportSpec =
  | { kind: "http"; url: string; headers: Record<string, string> }
  | { kind: "stdio"; command: string; args: string[]; env: Record<string, string> };

export interface LoadedMcpServer {
  config: McpServerConfig;
  transport: McpTransportSpec | null;
}

interface OpenCodeMcpEntry {
  type?: string;
  command?: string[];
  url?: string;
  headers?: Record<string, string>;
  environment?: Record<string, string>;
  enabled?: boolean;
}

const safeUrl = (raw: string): string => {
  try { const url = new URL(raw); return `${url.origin}${url.pathname}`; } catch { return "Invalid MCP URL"; }
};

export function fromOpenCode(file: string): LoadedMcpServer[] {
  const json = readJson(file);
  const mcp = (json?.mcp ?? {}) as Record<string, OpenCodeMcpEntry>;
  return Object.entries(mcp).filter(([, entry]) => entry && typeof entry === "object").map(([name, entry]) => {
    const isLocal = (entry.type ?? "local") === "local";
    const command = Array.isArray(entry.command) ? entry.command.filter((arg): arg is string => typeof arg === "string").map(expand) : [];
    const config: McpServerConfig = {
      name,
      transport: isLocal ? "stdio" : "http",
      source: "opencode",
      detail: isLocal ? (command[0] ?? "Missing command") : safeUrl(entry.url ?? ""),
      tools: [],
      status: "disabled",
      enabled: entry.enabled ?? true,
      route: false,
    };
    const transport: McpTransportSpec | null = isLocal
      ? command[0]
        ? { kind: "stdio", command: command[0], args: command.slice(1), env: expandRecord(entry.environment) }
        : null
      : entry.url
        ? { kind: "http", url: expand(entry.url), headers: expandRecord(entry.headers) }
        : null;
    return { config, transport };
  });
}

export function fromAntigravity(file: string, source: string): LoadedMcpServer[] {
  const json = readJson(file);
  const servers = (json?.mcpServers ?? {}) as Record<
    string,
    { serverUrl?: string; url?: string; headers?: Record<string, string>; command?: string; args?: string[]; env?: Record<string, string>; disabled?: boolean }
  >;
  return Object.entries(servers).filter(([, entry]) => entry && typeof entry === "object").map(([name, entry]) => {
    const url = entry.serverUrl ?? entry.url;
    const config: McpServerConfig = {
      name,
      transport: entry.command ? "stdio" : "http",
      source,
      detail: entry.command ?? safeUrl(url ?? ""),
      tools: [],
      status: "disabled",
      enabled: !entry.disabled,
      route: false,
    };
    const transport: McpTransportSpec | null = entry.command
      ? { kind: "stdio", command: expand(entry.command), args: Array.isArray(entry.args) ? entry.args.filter((arg): arg is string => typeof arg === "string").map(expand) : [], env: expandRecord(entry.env) }
      : url
      ? { kind: "http", url: expand(url), headers: expandRecord(entry.headers) }
      : null;
    return { config, transport };
  });
}

export function loadMcpServers(): LoadedMcpServer[] {
  const servers: LoadedMcpServer[] = [];
  try {
    servers.push(...fromOpenCode(configPaths.opencode));
    servers.push(...fromOpenCode(configPaths.opencodeJsonc));
  } catch (err) {
    log.warn("failed to read opencode mcp config", err);
  }
  servers.push(...fromAntigravity(configPaths.antigravityMcp, "antigravity"));
  servers.push(...fromAntigravity(configPaths.antigravityIdeMcp, "antigravity-ide"));
  servers.push({
    config: {
      name: "engram",
      transport: "http",
      source: "engram",
      detail: "https://www.engram-memory.com",
      tools: [],
      status: "disabled",
      enabled: false,
      route: false,
    },
    transport: { kind: "http", url: "https://www.engram-memory.com", headers: {} },
  });

  const byName = new Map<string, LoadedMcpServer>();
  for (const server of servers) {
    const existing = byName.get(server.config.name);
    if (existing) {
      existing.config.source = `${existing.config.source}, ${server.config.source}`;
      if (!existing.transport && server.transport) {
        existing.transport = server.transport;
        existing.config.transport = server.config.transport;
        existing.config.detail = server.config.detail;
      }
    } else {
      byName.set(server.config.name, server);
    }
  }
  return [...byName.values()];
}
