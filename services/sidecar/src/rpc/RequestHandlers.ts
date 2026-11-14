import { CommandSchema, type MethodName } from "@zee/contracts";
import type { Zee } from "../Zee.js";
import type { FilesService } from "../files/FilesService.js";
import type { GitService } from "../git/GitService.js";
import type { AdapterManager } from "../adapters/AdapterManager.js";
import type { AntigravityHarness } from "../adapters/AntigravityHarness.js";
import type { McpManager } from "../mcp/McpManager.js";
import type { PreflightService } from "../preflight/PreflightService.js";
import { asRecord, asString } from "../util/coerce.js";

export interface HandlerDeps {
  zee: Zee;
  files: FilesService;
  git: GitService;
  adapters: AdapterManager;
  mcp: McpManager;
  antigravity: AntigravityHarness;
  preflight: PreflightService;
}

export class RequestHandlers {
  constructor(private readonly deps: HandlerDeps) {}

  async handle(method: MethodName, params: unknown): Promise<unknown> {
    const p = asRecord(params);
    switch (method) {
      case "ping":
        return { pong: true, ts: Date.now() };
      case "getConfig":
        return this.deps.zee.config;
      case "getSnapshot":
        return this.deps.zee.snapshot();
      case "replayEvents":
        return this.deps.zee.replay(typeof p.fromSeq === "number" ? p.fromSeq : 0);
      case "dispatchCommand": {
        const command = CommandSchema.parse(params);
        if (command.kind === "SetOnboardingDone" && command.done) {
          const preflight = await this.deps.preflight.run();
          if (["git", "repo"].some((id) => !preflight.checks.find((check) => check.id === id)?.ok) || !this.deps.zee.config?.model.id) {
            throw new Error("Complete repository setup and select a ready harness model first.");
          }
        }
        await this.deps.zee.handle(command);
        return { accepted: true };
      }
      case "listTree":
        return this.deps.files.listTree(
          asString(p.path),
          typeof p.depth === "number" ? p.depth : undefined,
        );
      case "readFile":
        return this.deps.files.readFile(asString(p.path));
      case "writeFile":
        await this.deps.files.writeFile(asString(p.path), asString(p.content));
        return { ok: true };
      case "createPath": {
        await this.deps.files.createPath(asString(p.path), p.type === "dir" ? "dir" : "file");
        return { ok: true };
      }
      case "renamePath":
        await this.deps.files.rename(asString(p.from), asString(p.to));
        return { ok: true };
      case "deletePath":
        await this.deps.files.remove(asString(p.path));
        return { ok: true };
      case "gitStatus":
        return this.deps.git.status();
      case "gitDiff":
        return {
          diff: await this.deps.git.diff({
            path: typeof p.path === "string" ? p.path : undefined,
            staged: p.staged === true,
          }),
        };
      case "gitStage":
        await this.deps.git.stage(typeof p.path === "string" ? p.path : undefined);
        return { ok: true };
      case "gitCommit":
        return this.deps.git.commit(asString(p.message));
      case "gitPush":
        return this.deps.git.push();
      case "gitBranches":
        return this.deps.git.branches();
      case "gitCheckout":
        return this.deps.git.checkout(asString(p.branch), p.force === true);
      case "gitCreatePr":
        return this.deps.git.createPullRequest({
          title: asString(p.title),
          body: typeof p.body === "string" ? p.body : undefined,
          base: typeof p.base === "string" ? p.base : undefined,
        });
      case "gitClone":
        return this.deps.git.clone(asString(p.url), asString(p.parent));
      case "listCheckpoints":
        return this.deps.zee.listCheckpoints(asString(p.threadId));
      case "createCheckpoint":
        return this.deps.zee.createCheckpoint(
          asString(p.threadId),
          typeof p.label === "string" ? p.label : undefined,
        );
      case "restoreCheckpoint":
        return this.deps.zee.restoreCheckpoint(asString(p.threadId), asString(p.sha));
      case "landThread":
        return this.deps.zee.landThread(asString(p.threadId), {
          title: typeof p.title === "string" ? p.title : undefined,
          body: typeof p.body === "string" ? p.body : undefined,
          base: typeof p.base === "string" ? p.base : undefined,
        });
      case "antigravityStatus":
        { const known = this.deps.zee.config?.harnesses.find((harness) => harness.id === "antigravity");
          const status = this.deps.antigravity.statusInfo();
          if (known?.status !== this.deps.antigravity.status || (status.signedIn && !known?.models.length)) await this.deps.zee.refreshConfig();
          return status; }
      case "refreshEnvironment":
        await this.deps.adapters.startAll();
        await this.deps.zee.refreshConfig();
        return { ok: true };
      case "mcpRescan":
        await this.deps.mcp.rescan();
        await this.deps.zee.refreshConfig();
        return { ok: true };
      case "installAntigravity": {
        const status = await this.deps.antigravity.install();
        await this.deps.zee.refreshConfig();
        return status;
      }
      case "antigravitySignIn":
        return this.deps.antigravity.signIn(() => undefined);
      case "antigravitySignInComplete": {
        const ok = await this.deps.antigravity.completeSignIn(asString(p.callbackUrl));
        if (ok) await this.deps.zee.refreshConfig();
        return { ok };
      }
      case "antigravitySignInCancel":
        this.deps.antigravity.cancelSignIn();
        return { ok: true };
      case "preflight":
        return this.deps.preflight.run();
      case "preflightFix":
        return this.deps.preflight.fix(asString(p.fix));
      case "mcpCallTool": {
        const result = await this.deps.mcp.callTool(asString(p.server), asString(p.tool), asRecord(p.args));
        return { ok: true, result };
      }
    }
  }
}
