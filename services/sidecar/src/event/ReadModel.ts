import {
  isZeeKind,
  isActiveStatus,
  type AppConfig,
  type DomainEvent,
  type MessageView,
  type ReadModel as ReadModelData,
  type ThreadView,
} from "@zee/contracts";
import { uid } from "../util/ids.js";

export class ReadModel {
  private threads = new Map<string, ThreadView>();
  private config: AppConfig;
  private lastSeq = -1;

  constructor(initialConfig: AppConfig) {
    this.config = initialConfig;
  }

  setConfig(config: AppConfig): void {
    this.config = structuredClone(config);
  }

  private touch(thread: ThreadView, ts: number): void {
    thread.updatedAt = ts;
  }

  apply(event: DomainEvent): void {
    if (event.seq <= this.lastSeq) return;
    this.lastSeq = event.seq;
    const e = event.event;

    switch (e.type) {
      case "thread.started": {
        const now = event.ts;
        this.threads.set(e.threadId, {
          id: e.threadId,
          title: e.title,
          harness: e.harness,
          model: e.model,
          status: isZeeKind(e.kind) ? "idle" : "running",
          createdAt: now,
          updatedAt: now,
          messages: [],
          ...(e.kind ? { kind: e.kind } : {}),
          ...(e.prompt ? { prompt: e.prompt } : {}),
          ...(e.branch ? { branch: e.branch } : {}),
          ...(e.worktree ? { worktree: e.worktree } : {}),
          ...(e.parentId ? { parentId: e.parentId } : {}),
          ...(e.attachments ? { attachments: e.attachments } : {}),
        });
        break;
      }
      case "agent.status": {
        const t = this.threads.get(e.threadId);
        if (t) {
          t.status = e.status;
          this.touch(t, event.ts);
        }
        break;
      }
      case "thread.model.changed": {
        const t = this.threads.get(e.threadId);
        if (t) { t.harness = e.harness; t.model = e.model; }
        break;
      }
      case "turn.queued": {
        const t = this.threads.get(e.threadId);
        if (t) (t.pendingTurns ??= []).push({ id: e.turnId, text: e.text });
        break;
      }
      case "turn.dequeued": {
        const t = this.threads.get(e.threadId);
        if (t) t.pendingTurns = t.pendingTurns?.filter((turn) => turn.id !== e.turnId);
        break;
      }
      case "thread.unread": {
        const t = this.threads.get(e.threadId);
        if (t) t.unread = true;
        break;
      }
      case "thread.read": {
        const t = this.threads.get(e.threadId);
        if (t) t.unread = false;
        break;
      }
      case "message.appended": {
        const t = this.threads.get(e.threadId);
        if (t) {
          t.messages.push({
            id: e.messageId,
            role: e.role,
            text: e.text,
            tools: [],
            ...(e.source ? { source: e.source } : {}),
            ...(e.level ? { level: e.level } : {}),
            ...(e.details ? { details: e.details } : {}),
          });
          this.touch(t, event.ts);
        }
        break;
      }
      case "message.delta": {
        const t = this.threads.get(e.threadId);
        const msg = t?.messages.find((m) => m.id === e.messageId);
        if (t && msg) {
          msg.text += e.delta;
          this.touch(t, event.ts);
        }
        break;
      }
      case "message.reasoning": {
        const t = this.threads.get(e.threadId);
        const msg = t?.messages.find((m) => m.id === e.messageId);
        if (t && msg) {
          msg.reasoning = (msg.reasoning ?? "") + e.delta;
          this.touch(t, event.ts);
        }
        break;
      }
      case "tool.called": {
        const t = this.threads.get(e.threadId);
        if (t) {
          const last = e.messageId ? t.messages.find((m) => m.id === e.messageId) : t.messages[t.messages.length - 1];
          const target: MessageView | undefined =
            last && last.role === "assistant"
              ? last
              : { id: uid("m"), role: "assistant", text: "", tools: [] };
          if (target !== last) t.messages.push(target);
          target.tools.push({ callId: e.callId, tool: e.tool, args: e.args, startedAt: event.ts });
          this.touch(t, event.ts);
        }
        break;
      }
      case "tool.result": {
        const t = this.threads.get(e.threadId);
        if (t) {
          for (const m of t.messages) {
            const tool = m.tools.find((x) => x.callId === e.callId);
            if (tool) {
              tool.ok = e.ok;
              tool.result = e.result;
              tool.endedAt = event.ts;
              if (e.truncated) tool.truncated = true;
              break;
            }
          }
          this.touch(t, event.ts);
        }
        break;
      }
      case "agent.error": {
        const t = this.threads.get(e.threadId);
        if (t) {
          t.status = "error";
          t.messages.push({ id: uid("m"), role: "system", text: e.message, level: "error", tools: [] });
          this.touch(t, event.ts);
        }
        break;
      }
      case "thread.removed": {
        this.threads.delete(e.threadId);
        break;
      }
      case "usage.updated": {
        const t = this.threads.get(e.threadId);
        if (t) {
          t.usage = e.usage;
          this.touch(t, event.ts);
        }
        break;
      }
      case "config.changed": {
        this.config = structuredClone(e.config);
        break;
      }
      case "harness.status": {
        const harness = this.config.harnesses.find((h) => h.id === e.harnessId);
        if (harness) harness.status = e.status;
        break;
      }
      case "mcp.status": {
        const server = this.config.mcp.find((s) => s.name === e.name);
        if (server) {
          server.status = e.status; server.tools = e.tools; server.schemaChars = e.schemaChars;
          server.error = e.error;
        }
        break;
      }
      case "turn.completed":
        break;
    }
  }

  find(threadId: string): ThreadView | undefined {
    return this.threads.get(threadId);
  }

  snapshot(): ReadModelData {
    const threads = [...this.threads.values()].sort((a, b) => a.createdAt - b.createdAt);
    return {
      threads: threads.map((t) => ({ ...t, messages: [...t.messages] })),
      status: {
        agentsRunning: threads.filter((t) => isActiveStatus(t.status)).length,
        totalThreads: threads.length,
      },
      config: this.config,
      lastSeq: this.lastSeq,
    };
  }
}
