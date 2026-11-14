import spawn from "cross-spawn";
import { PROTOCOL_VERSION } from "./protocol.js";
import type { ChildProcessByStdio } from "node:child_process";
import type { Readable, Writable } from "node:stream";
import { killTree } from "../util/process.js";

const REQUEST_TIMEOUT_MS = 20000;

type StdioChild = ChildProcessByStdio<Writable, Readable, Readable>;

interface JsonRpcMessage {
  jsonrpc: "2.0";
  id?: number | string;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code?: number; message?: string; data?: unknown };
}

export interface McpToolInfo {
  name: string;
  schemaChars: number;
}

export interface McpConnection {
  initialize(): Promise<void>;
  listTools(): Promise<McpToolInfo[]>;
  callTool(name: string, args: Record<string, unknown>): Promise<string>;
  close(): void;
}

const toToolInfos = (result: unknown): McpToolInfo[] => {
  const tools = (result as { tools?: Array<{ name?: string }> } | undefined)?.tools ?? [];
  return tools
    .filter((tool): tool is { name: string } => typeof tool.name === "string" && tool.name.length > 0)
    .map((tool) => ({ name: tool.name, schemaChars: JSON.stringify(tool).length }));
};

const parseSse = (text: string): JsonRpcMessage[] => {
  const events: JsonRpcMessage[] = [];
  let data: string[] = [];
  const flush = (): void => {
    if (data.length === 0) return;
    const joined = data.join("\n");
    data = [];
    try {
      events.push(JSON.parse(joined) as JsonRpcMessage);
    } catch {
      /* ignore malformed event */
    }
  };
  for (const line of text.split(/\r?\n/)) {
    if (line.startsWith("data:")) data.push(line.slice(5).trim());
    else if (line.trim() === "") flush();
  }
  flush();
  return events;
};

const readMessage = async (res: Response, id: number | string): Promise<JsonRpcMessage | null> => {
  const contentType = res.headers.get("content-type") ?? "";
  if (contentType.includes("text/event-stream")) {
    const reader = res.body?.getReader();
    if (!reader) return null;
    const decoder = new TextDecoder();
    let buffer = "";
    try {
      for (;;) {
        const { value, done } = await reader.read();
        buffer += decoder.decode(value, { stream: !done });
        let match: RegExpExecArray | null;
        while ((match = /\r?\n\r?\n/.exec(buffer))) {
          const block = buffer.slice(0, match.index);
          buffer = buffer.slice(match.index + match[0].length);
          const reply = parseSse(block).find((event) => event.id === id);
          if (reply) return reply;
        }
        if (done) return parseSse(buffer).find((event) => event.id === id) ?? null;
      }
    } finally { await reader.cancel().catch(() => undefined); }
  }
  const text = await res.text();
  if (!text.trim()) return null;
  try {
    const message = JSON.parse(text) as JsonRpcMessage;
    return message.id === id ? message : null;
  } catch {
    return null;
  }
};

export class HttpConnection implements McpConnection {
  private sessionId: string | null = null;
  private protocolVersion: string | null = null;
  private nextId = 1;

  constructor(
    private readonly url: string,
    private readonly headers: Record<string, string> = {},
  ) {}

  private baseHeaders(): Headers {
    const headers = new Headers(this.headers);
    headers.set("content-type", "application/json");
    headers.set("accept", "application/json, text/event-stream");
    if (this.sessionId) headers.set("mcp-session-id", this.sessionId);
    else headers.delete("mcp-session-id");
    if (this.protocolVersion) headers.set("mcp-protocol-version", this.protocolVersion);
    else headers.delete("mcp-protocol-version");
    return headers;
  }

  async post(message: JsonRpcMessage, expectReply: boolean): Promise<JsonRpcMessage | null> {
    if (message.method === "initialize") this.close();
    const res = await fetch(this.url, {
      method: "POST",
      headers: this.baseHeaders(),
      body: JSON.stringify(message),
      signal: AbortSignal.timeout(message.method === "tools/call" ? 650_000 : REQUEST_TIMEOUT_MS),
    });
    const session = res.headers.get("mcp-session-id");
    if (session) this.sessionId = session;
    if (!expectReply) {
      if (!res.ok) throw new Error(`HTTP ${res.status}: ${(await res.text()).slice(0, 200)}`);
      await res.text();
      return null;
    }
    if (!res.ok) throw new Error(`HTTP ${res.status}: ${(await res.text()).slice(0, 200)}`);
    const reply = await readMessage(res, message.id ?? "");
    if (message.method === "initialize" && reply && !reply.error) {
      const result = reply.result as { protocolVersion?: unknown } | undefined;
      if (typeof result?.protocolVersion !== "string" || !result.protocolVersion) throw new Error("MCP initialize response did not negotiate a protocol version");
      this.protocolVersion = result.protocolVersion;
    }
    return reply;
  }

  private async request(method: string, params: unknown): Promise<unknown> {
    const id = this.nextId++;
    const reply = await this.post({ jsonrpc: "2.0", id, method, params }, true);
    if (!reply) throw new Error(`MCP did not return a matching reply for ${method}`);
    if (reply?.error) throw new Error(reply.error.message ?? "mcp error");
    return reply?.result;
  }

  async initialize(): Promise<void> {
    await this.request("initialize", {
      protocolVersion: PROTOCOL_VERSION,
      capabilities: {},
      clientInfo: { name: "zee", version: "0.1.0" },
    });
    await this.post({ jsonrpc: "2.0", method: "notifications/initialized" }, false);
  }

  async listTools(): Promise<McpToolInfo[]> {
    return toToolInfos(await this.request("tools/list", {}));
  }

  async callTool(name: string, args: Record<string, unknown>): Promise<string> {
    const result = await this.request("tools/call", { name, arguments: args });
    const content = (result as { content?: Array<{ text?: string }> } | undefined)?.content ?? [];
    const text = content.map((c) => c.text ?? "").filter(Boolean).join("\n");
    return text || JSON.stringify(result ?? null);
  }

  close(): void {
    this.sessionId = null;
    this.protocolVersion = null;
  }
}

class StdioConnection implements McpConnection {
  private readonly child: StdioChild;
  private buffer = "";
  private nextId = 1;
  private readonly pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();

  constructor(command: string, args: string[], env: Record<string, string> = {}) {
    this.child = spawn(command, args, {
      env: { ...process.env, ...env },
      windowsHide: true,
      stdio: ["pipe", "pipe", "pipe"],
    }) as StdioChild;

    this.child.stdout.on("data", (chunk: Buffer) => this.onData(chunk.toString()));
    this.child.stderr.resume();
    this.child.on("error", (err) => this.failAll(err instanceof Error ? err : new Error(String(err))));
    this.child.on("close", () => this.failAll(new Error("mcp stdio process closed")));
  }

  private onData(text: string): void {
    this.buffer += text;
    let idx: number;
    while ((idx = this.buffer.indexOf("\n")) !== -1) {
      const line = this.buffer.slice(0, idx).trim();
      this.buffer = this.buffer.slice(idx + 1);
      if (!line) continue;
      let message: JsonRpcMessage;
      try {
        message = JSON.parse(line) as JsonRpcMessage;
      } catch {
        continue;
      }
      if (typeof message.id !== "number") continue;
      const pending = this.pending.get(message.id);
      if (!pending) continue;
      this.pending.delete(message.id);
      if (message.error) pending.reject(new Error(message.error.message ?? "mcp error"));
      else pending.resolve(message.result);
    }
  }

  private failAll(err: Error): void {
    for (const pending of this.pending.values()) pending.reject(err);
    this.pending.clear();
  }

  private request(method: string, params: unknown): Promise<unknown> {
    const id = this.nextId++;
    return new Promise<unknown>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.delete(id)) reject(new Error(`mcp stdio timeout: ${method}`));
      }, method === "tools/call" ? 650_000 : REQUEST_TIMEOUT_MS);
      this.pending.set(id, {
        resolve: (v) => {
          clearTimeout(timer);
          resolve(v);
        },
        reject: (e) => {
          clearTimeout(timer);
          reject(e);
        },
      });
      this.write({ jsonrpc: "2.0", id, method, params });
    });
  }

  private write(message: JsonRpcMessage): void {
    this.child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  async initialize(): Promise<void> {
    await this.request("initialize", {
      protocolVersion: PROTOCOL_VERSION,
      capabilities: {},
      clientInfo: { name: "zee", version: "0.1.0" },
    });
    this.write({ jsonrpc: "2.0", method: "notifications/initialized" });
  }

  async listTools(): Promise<McpToolInfo[]> {
    return toToolInfos(await this.request("tools/list", {}));
  }

  async callTool(name: string, args: Record<string, unknown>): Promise<string> {
    const result = await this.request("tools/call", { name, arguments: args });
    const content = (result as { content?: Array<{ text?: string }> } | undefined)?.content ?? [];
    const text = content.map((c) => c.text ?? "").filter(Boolean).join("\n");
    return text || JSON.stringify(result ?? null);
  }

  close(): void {
    this.failAll(new Error("mcp stdio connection closed"));
    this.child.stdin.end();
    killTree(this.child);
  }
}

const withInit = async (connection: McpConnection): Promise<McpConnection> => {
  try {
    await connection.initialize();
    return connection;
  } catch (error) {
    connection.close();
    throw error;
  }
};

export const connectHttp = (url: string, headers: Record<string, string> = {}): Promise<McpConnection> =>
  withInit(new HttpConnection(url, headers));

export const connectStdio = (
  command: string,
  args: string[] = [],
  env: Record<string, string> = {},
): Promise<McpConnection> => withInit(new StdioConnection(command, args, env));
