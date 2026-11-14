import { createInterface } from "node:readline";
import { HttpConnection } from "./McpClient.js";

const connection = new HttpConnection(process.env.ZEE_MCP_URL ?? "", JSON.parse(process.env.ZEE_MCP_HEADERS ?? "{}") as Record<string, string>);
const lines = createInterface({ input: process.stdin });
let handshake = Promise.resolve();
lines.on("line", (line) => {
  let message: Parameters<HttpConnection["post"]>[0];
  try { message = JSON.parse(line) as typeof message; }
  catch (error) { process.stderr.write(`${String(error)}\n`); return; }
  const forward = async (): Promise<void> => {
    try {
      const reply = await connection.post(message, message.id !== undefined);
      if (reply) process.stdout.write(`${JSON.stringify(reply)}\n`);
    } catch (error) {
      if (message.id !== undefined) process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id: message.id, error: { code: -32603, message: error instanceof Error ? error.message : String(error) } })}\n`);
    }
  };
  const pending = handshake.then(forward).catch((error: unknown) => { process.stderr.write(`${String(error)}\n`); });
  if (message.method === "initialize" || message.method === "notifications/initialized") handshake = pending;
});
lines.on("close", () => process.exit(0));
