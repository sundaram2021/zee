import type { Preflight, Precheck } from "@zee/contracts";
import type { GitService } from "../git/GitService.js";
import type { AntigravityHarness } from "../adapters/AntigravityHarness.js";
import type { ConfigService } from "../config/ConfigService.js";
import { runCapture } from "../util/process.js";

export type ProbeFn = typeof runCapture;

export class PreflightService {
  constructor(
    private readonly workspace: string,
    private readonly git: GitService,
    private readonly antigravity: AntigravityHarness,
    private readonly config: ConfigService,
    private readonly probe: ProbeFn = runCapture,
  ) {}

  async run(): Promise<Preflight> {
    const [git, repo, opencode, gh, antigravity] = await Promise.all([
      this.checkGit(),
      this.checkRepo(),
      this.checkOpenCode(),
      this.checkGh(),
      this.checkAntigravity(),
    ]);
    return {
      workspace: this.workspace,
      onboardingDone: this.config.onboardingDone,
      checks: [git, repo, opencode, gh, antigravity],
    };
  }

  async fix(fix: string): Promise<{ ok: boolean; output: string }> {
    if (fix !== "init-repo") return { ok: false, output: `Unknown fix: ${fix}` };
    return this.git.initRepo();
  }

  private async checkGit(): Promise<Precheck> {
    const res = await this.probe("git", ["--version"], { timeoutMs: 10_000 });
    const match = /\d+\.\d+[\d.]*/.exec(res.stdout || res.stderr);
    return {
      id: "git",
      label: "Git",
      ok: !res.failed && match !== null,
      detail: match ? `git ${match[0]}` : "Git CLI not found — install git first.",
      fixable: false,
    };
  }

  private async checkRepo(): Promise<Precheck> {
    const info = await this.git.repoInfo();
    if (!info.available) {
      return {
        id: "repo",
        label: "Git repository",
        ok: false,
        detail: "This folder is not a git repository yet.",
        fixable: true,
      };
    }
    if (!info.hasCommits) {
      return {
        id: "repo",
        label: "Git repository",
        ok: false,
        detail: "Repository exists but has no commits yet (agents need an initial commit to branch from).",
        fixable: true,
      };
    }
    return {
      id: "repo",
      label: "Git repository",
      ok: true,
      detail: info.branch ? `branch ${info.branch}` : "ready",
      fixable: false,
    };
  }

  private async checkOpenCode(): Promise<Precheck> {
    const res = await this.probe("opencode", ["--version"], { timeoutMs: 15_000 });
    const match = /\d+\.\d+/.test(res.stdout || res.stderr)
      ? /\d+\.\d+[\d.-]*/.exec(res.stdout || res.stderr)
      : null;
    return {
      id: "opencode",
      label: "OpenCode CLI",
      ok: !res.failed && match !== null,
      detail: match ? `opencode ${match[0]}` : "OpenCode CLI not found — install it to run agents.",
      fixable: false,
    };
  }

  private async checkGh(): Promise<Precheck> {
    const res = await this.probe("gh", ["--version"], { timeoutMs: 10_000 });
    const match = /\d+\.\d+[\d.]*/.exec(res.stdout || res.stderr);
    return {
      id: "gh",
      label: "GitHub CLI (optional)",
      ok: !res.failed && match !== null,
      detail: match ? `gh ${match[0]}` : "Optional — needed for “Commit & PR” landing.",
      fixable: false,
    };
  }

  private async checkAntigravity(): Promise<Precheck> {
    const status = this.antigravity.statusInfo();
    return {
      id: "antigravity",
      label: "Antigravity (optional)",
      ok: status.installed && status.signedIn,
      detail: status.detail,
      fixable: false,
    };
  }
}
