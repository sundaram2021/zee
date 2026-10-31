import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  UpdateService,
  compareVersions,
  parseVersion,
  selectRelease,
  type GitHubRelease,
  type UpdateCandidate,
} from "./UpdateService.js";

const release = (
  tag: string,
  options: { prerelease?: boolean; draft?: boolean; asset?: string } = {},
): GitHubRelease => ({
  tag_name: tag,
  name: `Zee ${tag}`,
  draft: options.draft ?? false,
  prerelease: options.prerelease ?? false,
  published_at: "2026-01-01T00:00:00Z",
  assets: [
    {
      name: options.asset ?? `Zee_${tag.replace(/^v/, "")}_x64-setup.exe`,
      browser_download_url: `https://example.com/${tag}/setup.exe`,
      digest: null,
    },
  ],
});

test("semver comparison handles prerelease ordering", () => {
  const stable = parseVersion("1.2.3");
  const prerelease = parseVersion("1.2.3-dev.2");
  const older = parseVersion("1.2.2");
  assert.ok(stable && prerelease && older);
  assert.equal(compareVersions(stable, prerelease), 1);
  assert.equal(compareVersions(prerelease, stable), -1);
  assert.equal(compareVersions(older, prerelease), -1);
});

test("stable channel ignores prerelease, nightly, and dev builds", () => {
  const releases = [
    release("v0.5.0-dev.3", { prerelease: true }),
    release("v0.5.1"),
    release("v0.6.0-nightly.1", { prerelease: true }),
    release("v0.7.0", { prerelease: true }),
  ];
  assert.equal(selectRelease(releases, "0.4.0", false)?.tag, "v0.5.1");
});

test("developer settings include prerelease and dev builds", () => {
  const releases = [
    release("v0.5.1"),
    release("v0.6.0-dev.1", { prerelease: true }),
    release("v0.6.0-dev.2", { prerelease: true }),
  ];
  assert.equal(selectRelease(releases, "0.5.0", true)?.tag, "v0.6.0-dev.2");
});

test("no update is returned when the current version is newest", () => {
  const releases = [release("v0.5.0"), release("v0.5.0-dev.1", { prerelease: true })];
  assert.equal(selectRelease(releases, "0.5.0", true), null);
});

test("draft releases are never installed", () => {
  assert.equal(selectRelease([release("v0.5.0", { draft: true })], "0.4.0", true), null);
});

test("download verifies the sha256 digest and launches the installer", async () => {
  const bytes = Buffer.from("fake-installer");
  const digest = `sha256:${createHash("sha256").update(bytes).digest("hex")}`;
  const dir = mkdtempSync(path.join(tmpdir(), "zee-updates-"));
  let launched = "";
  const candidate: UpdateCandidate = {
    version: "0.5.1",
    tag: "v0.5.1",
    name: "Zee v0.5.1",
    assetName: "Zee_0.5.1_x64-setup.exe",
    url: "https://example.com/Zee_0.5.1_x64-setup.exe",
    digest,
    prerelease: false,
  };
  const service = new UpdateService({
    currentVersion: "0.5.0",
    settings: () => ({ autoUpdate: true, developerSettings: false }),
    enabled: true,
    downloadDir: dir,
    launch: (file) => {
      launched = file;
    },
    fetchImpl: (async () => new Response(bytes, { status: 200 })) as typeof fetch,
  });

  await service.downloadAndInstall(candidate);
  const file = path.join(dir, "v0.5.1-Zee_0.5.1_x64-setup.exe");
  assert.equal(existsSync(file), true);
  assert.deepEqual(readFileSync(file), bytes);
  assert.equal(launched, file);
});

test("download rejects a digest mismatch without launching", async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "zee-updates-"));
  let launched = false;
  const candidate: UpdateCandidate = {
    version: "0.5.1",
    tag: "v0.5.1",
    name: "Zee v0.5.1",
    assetName: "Zee_0.5.1_x64-setup.exe",
    url: "https://example.com/Zee_0.5.1_x64-setup.exe",
    digest: `sha256:${"0".repeat(64)}`,
    prerelease: false,
  };
  const service = new UpdateService({
    currentVersion: "0.5.0",
    settings: () => ({ autoUpdate: true, developerSettings: false }),
    enabled: true,
    downloadDir: dir,
    launch: () => {
      launched = true;
    },
    fetchImpl: (async () => new Response("tampered", { status: 200 })) as typeof fetch,
  });

  await assert.rejects(() => service.downloadAndInstall(candidate), /digest mismatch/);
  assert.equal(launched, false);
});

test("releases without a digest are not installed", async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "zee-updates-"));
  let launched = false;
  const service = new UpdateService({
    currentVersion: "0.5.0",
    settings: () => ({ autoUpdate: true, developerSettings: false }),
    enabled: true,
    downloadDir: dir,
    launch: () => {
      launched = true;
    },
    fetchImpl: (async () => new Response("installer", { status: 200 })) as typeof fetch,
  });

  await service.downloadAndInstall({
    version: "0.5.1",
    tag: "v0.5.1",
    name: "Zee v0.5.1",
    assetName: "Zee_0.5.1_x64-setup.exe",
    url: "https://example.com/Zee_0.5.1_x64-setup.exe",
    digest: null,
    prerelease: false,
  });
  assert.equal(launched, false);
});
