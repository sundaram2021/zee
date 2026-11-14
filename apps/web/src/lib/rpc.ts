import type {
  DomainEvent,
  MethodName,
  MethodParams,
  MethodResult,
  ServerReply,
  ServerPush,
} from "@zee/contracts";

export type ConnState = "connecting" | "open" | "closed";

interface Pending {
  resolve: (value: unknown) => void;
  reject: (reason: unknown) => void;
}

export class RpcClient {
  private ws: WebSocket | null = null;
  private readonly pending = new Map<string, Pending>();
  private readonly eventListeners = new Set<(event: DomainEvent) => void>();
  private readonly stateListeners = new Set<(state: ConnState) => void>();
  private readonly errorListeners = new Set<(error: Error) => void>();
  private buffer: DomainEvent[] = [];
  private paused = true;
  private counter = 0;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private connectionTimer: ReturnType<typeof setTimeout> | undefined;

  state: ConnState = "connecting";

  constructor(private url: string, private readonly connectTimeoutMs = 10_000) {}

  get address(): string { return this.url; }

  setUrl(url: string): void {
    clearTimeout(this.connectionTimer);
    this.url = url;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.attempt = 0;
    const previous = this.ws;
    this.ws = null;
    previous?.close();
    this.rejectPending("workspace connection changed");
    this.buffer = [];
    this.connect();
  }

  onEvent(listener: (event: DomainEvent) => void): () => void {
    this.eventListeners.add(listener);
    return () => this.eventListeners.delete(listener);
  }

  onState(listener: (state: ConnState) => void): () => void {
    this.stateListeners.add(listener);
    listener(this.state);
    return () => this.stateListeners.delete(listener);
  }

  onError(listener: (error: Error) => void): () => void {
    this.errorListeners.add(listener);
    return () => this.errorListeners.delete(listener);
  }

  private reportError(message: string): void {
    for (const listener of this.errorListeners) listener(new Error(message));
  }

  private setState(state: ConnState): void {
    this.state = state;
    for (const listener of this.stateListeners) listener(state);
  }

  connect(): void {
    if (this.ws && this.ws.readyState !== WebSocket.CLOSED) return;
    this.setState("connecting");
    this.paused = true;
    this.buffer = [];
    let ws: WebSocket;
    try {
      const url = new URL(this.url);
      if (url.protocol !== "ws:" && url.protocol !== "wss:") throw new Error("Invalid WebSocket protocol");
      ws = new WebSocket(url.href);
    } catch {
      this.reportError("The local service address is invalid. Enter a valid ws:// or wss:// address without trailing punctuation.");
      this.setState("closed");
      return;
    }
    this.ws = ws;
    this.connectionTimer = setTimeout(() => {
      if (this.ws !== ws || ws.readyState === WebSocket.OPEN) return;
      this.reportError("The local service did not connect within 10 seconds. Check that it is running and that the address is correct.");
      this.ws = null;
      ws.close();
      this.rejectPending("connection timed out");
      this.setState("closed");
      this.scheduleReconnect();
    }, this.connectTimeoutMs);

    ws.onopen = () => {
      if (this.ws !== ws) return;
      clearTimeout(this.connectionTimer);
      this.attempt = 0;
      this.setState("open");
    };

    ws.onmessage = (ev) => {
      if (this.ws !== ws) return;
      let payload: ServerReply | ServerPush;
      try {
        payload = JSON.parse(String(ev.data)) as ServerReply | ServerPush;
      } catch {
        return;
      }
      if ("push" in payload) {
        this.deliver(payload.event);
        return;
      }
      const pending = this.pending.get(payload.id);
      if (!pending) return;
      this.pending.delete(payload.id);
      if (payload.ok) pending.resolve(payload.result);
      else pending.reject(new Error(payload.error ?? "rpc error"));
    };

    ws.onclose = () => {
      if (this.ws !== ws) return;
      clearTimeout(this.connectionTimer);
      this.ws = null;
      this.rejectPending("connection closed");
      this.reportError("The connection to Zee's local service closed. Check the service address or retry the connection.");
      this.setState("closed");
      this.scheduleReconnect();
    };

    ws.onerror = () => {
      if (this.ws !== ws) return;
      this.reportError("Could not reach Zee's local service. Check that it is running and that the address is correct.");
      ws.close();
    };
  }

  dispose(): void {
    clearTimeout(this.connectionTimer);
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    this.reconnectTimer = null;
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.rejectPending("client disconnected");
    this.buffer = [];
    this.setState("closed");
  }

  private rejectPending(reason: string): void {
    const pending = [...this.pending.values()];
    this.pending.clear();
    for (const p of pending) p.reject(new Error(reason));
  }

  private scheduleReconnect(): void {
    if (this.reconnectTimer) return;
    const delay = Math.min(1000 * 2 ** this.attempt, 8000);
    this.attempt++;
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connect();
    }, delay);
  }

  private deliver(event: DomainEvent): void {
    if (this.paused) {
      this.buffer.push(event);
      return;
    }
    for (const listener of this.eventListeners) listener(event);
  }

  resume(): void {
    const buffered = this.buffer;
    this.buffer = [];
    this.paused = false;
    for (const event of buffered) {
      for (const listener of this.eventListeners) listener(event);
    }
  }

  pause(): void {
    this.paused = true;
  }

  request<M extends MethodName>(method: M, params?: MethodParams<M>): Promise<MethodResult<M>> {
    return new Promise((resolve, reject) => {
      if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
        reject(new Error("not connected"));
        return;
      }
      const id = `r${this.counter++}`;
      const timeoutMs = method === "getSnapshot" || method === "replayEvents" || method === "ping" ? 10_000 : method === "installAntigravity" ? 900_000 : method === "antigravitySignIn" ? 90_000 : method === "gitClone" ? 200_000 : 120_000;
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`${method} timed out. Check the local service and retry.`));
      }, timeoutMs);
      this.pending.set(id, {
        resolve: (value) => { clearTimeout(timer); resolve(value as MethodResult<M>); },
        reject: (error) => { clearTimeout(timer); reject(error); },
      });
      try { this.ws.send(JSON.stringify({ id, method, params })); }
      catch (error) { this.pending.get(id)?.reject(error); this.pending.delete(id); }
    });
  }
}
