import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { McpTransportSpec } from "../mcp/mcpConfig.js";

export interface RoutedMcpServer { name: string; transport: McpTransportSpec }

export function acpMcpServers(servers: RoutedMcpServer[], supportsHttp: boolean): Record<string, unknown>[] {
  return servers.map(({ name, transport }) => {
    if (transport.kind === "stdio") {
      return { name, command: transport.command, args: transport.args, env: Object.entries(transport.env).map(([name, value]) => ({ name, value })) };
    }
    if (supportsHttp) {
      return { name, type: "http", url: transport.url, headers: Object.entries(transport.headers).map(([name, value]) => ({ name, value })) };
    }
    const bundled = fileURLToPath(new URL("./mcp-proxy.mjs", import.meta.url));
    const compiled = fileURLToPath(new URL("../mcp/StdioProxy.js", import.meta.url));
    const source = fileURLToPath(new URL("../mcp/StdioProxy.ts", import.meta.url));
    const args = existsSync(bundled) ? [bundled] : existsSync(compiled) ? [compiled] : ["--import", import.meta.resolve("tsx"), source];
    return { name, command: process.execPath, args, env: [
      { name: "ZEE_MCP_URL", value: transport.url },
      { name: "ZEE_MCP_HEADERS", value: JSON.stringify(transport.headers) },
    ] };
  });
}
