import { build } from "esbuild";
import { mkdir, readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { copyIfChanged } from "./runtime.mjs";

const root = path.dirname(fileURLToPath(import.meta.url));
if (Number(process.versions.node.split(".")[0]) < 22) throw new Error("Packaging Zee requires Node.js 22 or newer.");
const resources = path.join(root, "src-tauri", "resources");
const { version } = JSON.parse(await readFile(path.join(root, "package.json"), "utf8"));
await mkdir(resources, { recursive: true });
await build({
  entryPoints: [path.join(root, "../../services/sidecar/src/index.ts")],
  outfile: path.join(resources, "sidecar.mjs"),
  bundle: true,
  platform: "node",
  mainFields: ["module", "main"],
  format: "esm",
  target: "node22",
  define: { "process.env.ZEE_BUILD_VERSION": JSON.stringify(version) },
  banner: { js: 'import { createRequire as zeeCreateRequire } from "node:module"; const require = zeeCreateRequire(import.meta.url);' },
});
await copyIfChanged(process.execPath, path.join(resources, process.platform === "win32" ? "node.exe" : "node"));
if (process.platform === "win32") await copyIfChanged(process.env.ZEE_NODE_LICENSE ?? path.join(path.dirname(process.execPath), "LICENSE"), path.join(resources, "node-LICENSE.txt"));
await build({
  entryPoints: [path.join(root, "../../services/sidecar/src/mcp/StdioProxy.ts")],
  outfile: path.join(resources, "mcp-proxy.mjs"),
  bundle: true, platform: "node", format: "esm", target: "node22",
  banner: { js: 'import { createRequire as zeeCreateRequire } from "node:module"; const require = zeeCreateRequire(import.meta.url);' },
});
