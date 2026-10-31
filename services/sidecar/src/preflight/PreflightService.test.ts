import assert from "node:assert/strict";
import test from "node:test";
import { PreflightService } from "./PreflightService.js";
import type { ProbeFn } from "./PreflightService.js";
import type { GitService } from "../git/GitService.js";
import type { AntigravityHarness } from "../adapters/AntigravityHarness.js";
import type { ConfigService } from "../config/ConfigService.js";
import type { CaptureResult } from "../util/process.js";

const capture = (stdout: string, failed = false): CaptureResult => ({ code: failed ? 1 : 0, stdout, stderr: "", failed });

const probeFor = (results: Record<string, CaptureResult>): ProbeFn =>
  ((command: string) => results[command] ?? capture("")) as unknown as ProbeFn;

const git = (overrides: Partial<Record<"available" | "hasCommits" | "branch", unknown>> = {}): GitService =>
  ({
    repoInfo: () => ({
      available: (overrides.available as boolean) ?? true,
      hasCommits: (overrides.hasCommits as boolean) ?? true,
      branch: (overrides.branch as string) ?? "main",
    }),
  }) as unknown as GitService;

const antigravity = (installed: boolean, signedIn: boolean): AntigravityHarness =>
  ({ statusInfo: () => ({ installed, signedIn, version: null, executablePath: null, detail: "" }) }) as unknown as AntigravityHarness;

const config = (done: boolean): ConfigService => ({ onboardingDone: done }) as unknown as ConfigService;

const check = (preflight: { checks: { id: string; ok: boolean; fixable: boolean }[] }, id: string) =>
  preflight.checks.find((c) => c.id === id)!;

test("preflight reports a ready environment", async () => {
  const probe = probeFor({
    git: capture("git version 2.50.0"),
    opencode: capture("opencode 1.19.0"),
    gh: capture("gh version 2.71.0"),
  });
  const service = new PreflightService("/ws", git(), antigravity(true, true), config(true), probe);
  const result = await service.run();
  assert.equal(result.workspace, "/ws");
  assert.equal(result.onboardingDone, true);
  assert.ok(result.checks.every((c) => c.ok));
});

test("preflight flags a missing repo as fixable", async () => {
  const service = new PreflightService(
    "/ws",
    git({ available: false }),
    antigravity(false, false),
    config(false),
    probeFor({ git: capture("git version 2.50.0") }),
  );
  const result = await service.run();
  assert.equal(check(result, "repo").ok, false);
  assert.equal(check(result, "repo").fixable, true);
  assert.equal(check(result, "git").ok, true);
  assert.equal(check(result, "opencode").ok, false);
  assert.equal(check(result, "antigravity").ok, false);
  assert.equal(result.onboardingDone, false);
});

test("preflight flags a repo without commits as fixable", async () => {
  const service = new PreflightService(
    "/ws",
    git({ hasCommits: false, branch: "" }),
    antigravity(true, true),
    config(true),
    probeFor({ git: capture("git version 2.50.0"), opencode: capture("opencode 1.19.0") }),
  );
  const result = await service.run();
  assert.equal(check(result, "repo").ok, false);
  assert.equal(check(result, "repo").fixable, true);
});

test("fix delegates init-repo and rejects unknown fixes", async () => {
  const calls: string[][] = [];
  const fakeGit = {
    initRepo: async () => {
      calls.push(["init"]);
      return { ok: true, output: "initialized" };
    },
  } as unknown as GitService;
  const service = new PreflightService("/ws", fakeGit, antigravity(false, false), config(false));
  const known = await service.fix("init-repo");
  assert.equal(known.ok, true);
  assert.deepEqual(calls, [["init"]]);
  const unknown = await service.fix("something-else");
  assert.equal(unknown.ok, false);
});
