import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import spawn from "cross-spawn";
import { runtimeDir } from "../config/paths.js";
import { logger } from "../util/logger.js";

const RELEASES_URL = "https://api.github.com/repos/sundaram2021/zee/releases?per_page=30";
const USER_AGENT = "zee-updater";
const log = logger("updates");

export interface ReleaseAsset {
  name: string;
  browser_download_url: string;
  digest?: string | null;
}

export interface GitHubRelease {
  tag_name: string;
  name: string;
  draft: boolean;
  prerelease: boolean;
  published_at: string;
  assets: ReleaseAsset[];
}

export interface UpdateCandidate {
  version: string;
  tag: string;
  name: string;
  assetName: string;
  url: string;
  digest: string | null;
  prerelease: boolean;
}

export interface UpdateSettingsSnapshot {
  autoUpdate: boolean;
  developerSettings: boolean;
}

export interface UpdateServiceOptions {
  currentVersion: string;
  settings: () => UpdateSettingsSnapshot;
  enabled?: boolean;
  fetchImpl?: typeof fetch;
  launch?: (file: string) => void;
  downloadDir?: string;
}

interface ParsedVersion {
  major: number;
  minor: number;
  patch: number;
  prerelease: string[];
}

export function parseVersion(value: string): ParsedVersion | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(
    value.trim(),
  );
  if (!match) return null;
  const [, major, minor, patch, prerelease] = match;
  if (major === undefined || minor === undefined || patch === undefined) return null;
  return {
    major: Number(major),
    minor: Number(minor),
    patch: Number(patch),
    prerelease: prerelease ? prerelease.split(".") : [],
  };
}

function compareIdentifiers(a: string, b: string): number {
  const aNumeric = /^\d+$/.test(a);
  const bNumeric = /^\d+$/.test(b);
  if (aNumeric && bNumeric) return Number(a) - Number(b);
  if (aNumeric) return -1;
  if (bNumeric) return 1;
  return a.localeCompare(b);
}

export function compareVersions(a: ParsedVersion, b: ParsedVersion): number {
  for (const key of ["major", "minor", "patch"] as const) {
    if (a[key] !== b[key]) return a[key] - b[key];
  }
  if (a.prerelease.length === 0 && b.prerelease.length === 0) return 0;
  if (a.prerelease.length === 0) return 1;
  if (b.prerelease.length === 0) return -1;
  const length = Math.max(a.prerelease.length, b.prerelease.length);
  for (let i = 0; i < length; i += 1) {
    const left = a.prerelease[i];
    const right = b.prerelease[i];
    if (left === undefined) return -1;
    if (right === undefined) return 1;
    const compared = compareIdentifiers(left, right);
    if (compared !== 0) return compared;
  }
  return 0;
}

function isStableRelease(release: GitHubRelease): boolean {
  if (release.prerelease || release.draft) return false;
  const parsed = parseVersion(release.tag_name);
  return parsed !== null && parsed.prerelease.length === 0;
}

function pickAsset(assets: ReleaseAsset[]): ReleaseAsset | null {
  const usable = assets.filter(
    (asset) => !/\.(sig|json|sha256|txt)$/i.test(asset.name) && asset.browser_download_url,
  );
  return (
    usable.find((asset) => /setup\.exe$/i.test(asset.name)) ??
    usable.find((asset) => /\.msi$/i.test(asset.name)) ??
    usable.find((asset) => /\.exe$/i.test(asset.name)) ??
    null
  );
}

export function selectRelease(
  releases: GitHubRelease[],
  currentVersion: string,
  developerSettings: boolean,
): UpdateCandidate | null {
  const current = parseVersion(currentVersion);
  if (!current) return null;

  const candidates = releases
    .filter((release) => !release.draft)
    .filter((release) => developerSettings || isStableRelease(release))
    .flatMap((release) => {
      const parsed = parseVersion(release.tag_name);
      if (!parsed || compareVersions(parsed, current) <= 0) return [];
      return [{ release, parsed }];
    })
    .sort((a, b) => compareVersions(b.parsed, a.parsed));

  for (const { release, parsed } of candidates) {
    const asset = pickAsset(release.assets);
    if (!asset) continue;
    return {
      version: release.tag_name.replace(/^v/i, ""),
      tag: release.tag_name,
      name: release.name || release.tag_name,
      assetName: asset.name,
      url: asset.browser_download_url,
      digest: asset.digest ?? null,
      prerelease: release.prerelease || parsed.prerelease.length > 0,
    };
  }
  return null;
}

export class UpdateService {
  private readonly currentVersion: string;
  private readonly settings: () => UpdateSettingsSnapshot;
  private readonly enabled: boolean;
  private readonly fetchImpl: typeof fetch;
  private readonly launchImpl?: (file: string) => void;
  private readonly downloadDir: string;

  constructor(options: UpdateServiceOptions) {
    this.currentVersion = options.currentVersion;
    this.settings = options.settings;
    this.enabled = options.enabled ?? process.env.ZEE_UPDATER === "1";
    this.fetchImpl = options.fetchImpl ?? fetch;
    this.launchImpl = options.launch;
    this.downloadDir = options.downloadDir ?? path.join(runtimeDir, "updates");
  }

  async check(): Promise<UpdateCandidate | null> {
    const response = await this.fetchImpl(RELEASES_URL, {
      headers: { Accept: "application/vnd.github+json", "User-Agent": USER_AGENT },
    });
    if (!response.ok) {
      throw new Error(`GitHub releases request failed: HTTP ${response.status}`);
    }
    const releases = (await response.json()) as GitHubRelease[];
    return selectRelease(releases, this.currentVersion, this.settings().developerSettings);
  }

  async maybeCheckAndInstall(): Promise<void> {
    if (!this.enabled) return;
    if (!this.settings().autoUpdate) return;
    const candidate = await this.check();
    if (!candidate) {
      log.info("no update available");
      return;
    }
    log.info(`installing ${candidate.version} (${candidate.assetName})`);
    await this.downloadAndInstall(candidate);
  }

  async downloadAndInstall(candidate: UpdateCandidate): Promise<void> {
    if (!candidate.digest?.startsWith("sha256:")) {
      log.warn(`release ${candidate.tag} has no sha256 digest; skipping automatic install`);
      return;
    }
    const response = await this.fetchImpl(candidate.url, {
      headers: { "User-Agent": USER_AGENT },
    });
    if (!response.ok) {
      throw new Error(`update download failed: HTTP ${response.status}`);
    }
    const bytes = Buffer.from(await response.arrayBuffer());
    const actual = createHash("sha256").update(bytes).digest("hex");
    if (actual !== candidate.digest.slice("sha256:".length).toLowerCase()) {
      throw new Error(`update digest mismatch for ${candidate.assetName}`);
    }

    const dir = this.downloadDir;
    mkdirSync(dir, { recursive: true });
    const file = path.join(dir, `${candidate.tag.replace(/[^0-9A-Za-z.-]/g, "_")}-${candidate.assetName}`);
    writeFileSync(file, bytes);
    this.launch(file);
  }

  private launch(file: string): void {
    if (this.launchImpl) {
      this.launchImpl(file);
      return;
    }
    if (process.platform !== "win32") {
      log.warn(`automatic install is not supported on ${process.platform}; downloaded ${file}`);
      return;
    }
    const child = /\.msi$/i.test(file)
      ? spawn("msiexec", ["/i", file, "/qn", "/norestart"], {
          detached: true,
          stdio: "ignore",
          windowsHide: true,
        })
      : spawn(file, ["/S"], { detached: true, stdio: "ignore", windowsHide: true });
    child.unref();
  }
}
