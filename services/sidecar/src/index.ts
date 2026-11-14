import { EventStore } from "./event/EventStore.js";
import { ReadModel } from "./event/ReadModel.js";
import { Broadcaster } from "./Broadcaster.js";
import { AdapterManager } from "./adapters/AdapterManager.js";
import { OpenCodeAdapter } from "./adapters/OpenCodeAdapter.js";
import { AntigravityHarness } from "./adapters/AntigravityHarness.js";
import { McpManager } from "./mcp/McpManager.js";
import { SkillsLoader } from "./skills/SkillsLoader.js";
import { ConfigService } from "./config/ConfigService.js";
import { SettingsStore } from "./config/SettingsStore.js";
import { FilesService } from "./files/FilesService.js";
import { GitService } from "./git/GitService.js";
import { WorktreeService } from "./git/WorktreeService.js";
import { RequestHandlers } from "./rpc/RequestHandlers.js";
import { Zee } from "./Zee.js";
import { PreflightService } from "./preflight/PreflightService.js";
import { startServer } from "./server.js";
import { journalPath, memoryPath, userConfigPath, workspacePath } from "./config/paths.js";
import { MemoryStore } from "./memory/MemoryStore.js";
import { UpdateService } from "./updates/UpdateService.js";
import { appVersion } from "./version.js";
import { logger } from "./util/logger.js";

const log = logger("main");

async function main(): Promise<void> {
  const workspace = workspacePath;
  const envPort = process.env.ZEE_PORT;
  const parsedPort = envPort === undefined || envPort === "" ? 4123 : Number(envPort);
  const preferredPort = Number.isFinite(parsedPort) ? parsedPort : 4123;

  const bus = new Broadcaster();
  const store = new EventStore(journalPath(workspace));
  const readModel = new ReadModel({
    workspace,
    model: { harness: "opencode", id: "", name: "" },
    harnesses: [],
    mcp: [],
    skills: [],
    updates: { autoUpdate: true, developerSettings: false },
    version: appVersion,
  });

  const replayed = store.load();
  for (const event of replayed) readModel.apply(event);
  if (replayed.length > 0) log.info(`replayed ${replayed.length} events from the journal`);

  const adapters = new AdapterManager();
  const settings = new SettingsStore(userConfigPath);
  const mcp = new McpManager(undefined, settings);
  const antigravity = new AntigravityHarness((profile) => mcp.agentServers(profile));
  adapters.register(new OpenCodeAdapter(), { fallback: true });
  adapters.register(antigravity);

  const updates = new UpdateService({
    currentVersion: appVersion,
    settings: () => ({
      autoUpdate: settings.autoUpdate,
      developerSettings: settings.developerSettings,
    }),
  });
  const skills = new SkillsLoader(settings);
  const config = new ConfigService(workspace, adapters, mcp, skills, settings);

  const worktrees = new WorktreeService(workspace);
  const memory = new MemoryStore(memoryPath(workspace));
  const zee = new Zee({
    workspace,
    store,
    readModel,
    adapters,
    config,
    mcp,
    skills,
    worktrees,
    memory,
    bus,
    updates,
  });
  const files = new FilesService(workspace);
  const git = new GitService(workspace);
  const handlers = new RequestHandlers({
    zee,
    files,
    git,
    adapters,
    mcp,
    antigravity,
    preflight: new PreflightService(workspace, git, antigravity, config),
  });

  await zee.init();
  for (const thread of zee.listThreadViews()) if (thread.worktree) files.allowRoot(thread.worktree);
  files.allowRoot(worktrees.rootDirectory);
  const activeWorktrees = zee
    .listThreadViews()
    .filter((thread) => thread.worktree)
    .map((thread) => thread.id);
  const swept = await worktrees.sweep(activeWorktrees);
  if (swept.length > 0) log.info(`removed ${swept.length} orphan worktree(s)`);
  const server = await startServer(zee, handlers, bus, preferredPort);

  mcp.setBuiltin("zee", {
    type: "remote",
    url: `http://127.0.0.1:${server.port}/mcp`,
    enabled: true,
    timeout: 650_000,
  });

  process.stdout.write(`ZEE_PORT=${server.port}\n`);
  process.stdout.write(`ZEE_WS=ws://127.0.0.1:${server.port}\n`);
  log.info(`workspace ${workspace}`);

  void updates.maybeCheckAndInstall().catch((err) => log.warn("update check failed", err));

  let shuttingDown = false;
  const shutdown = async (): Promise<void> => {
    if (shuttingDown) return;
    shuttingDown = true;
    log.info("shutting down");
    store.flush();
    await zee.shutdown();
    await adapters.stopAll();
    await mcp.stopAll();
    store.close();
    await server.close();
    process.exit(0);
  };

  process.on("SIGINT", () => void shutdown());
  process.on("SIGTERM", () => void shutdown());
  process.stdin.setEncoding("utf8");
  process.stdin.on("data", (data: string) => {
    if (data.includes("ZEE_SHUTDOWN")) void shutdown();
  });
}

main().catch((err) => {
  log.error("fatal", err);
  process.exit(1);
});
