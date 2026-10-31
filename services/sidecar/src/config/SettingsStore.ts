import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import type { ModelRef } from "@zee/contracts";
import { asBoolRecord } from "../util/coerce.js";

type Overrides = Record<string, boolean>;

interface SettingsData {
  model?: ModelRef;
  harnesses: Overrides;
  mcp: Overrides;
  mcpRoute: Overrides;
  skills: Overrides;
  updates: { autoUpdate?: boolean; developerSettings?: boolean };
  onboarding: { done?: boolean };
}

export class SettingsStore {
  private data: SettingsData;

  constructor(private readonly file?: string) {
    this.data = this.load();
  }

  private load(): SettingsData {
    const empty: SettingsData = { harnesses: {}, mcp: {}, mcpRoute: {}, skills: {}, updates: {}, onboarding: {} };
    if (!this.file) return empty;
    try {
      const parsed = JSON.parse(readFileSync(this.file, "utf8")) as Record<string, unknown>;
      const updates = (parsed.updates ?? {}) as Record<string, unknown>;
      const onboarding = (parsed.onboarding ?? {}) as Record<string, unknown>;
      return {
        model: parsed.model as ModelRef | undefined,
        harnesses: asBoolRecord(parsed.harnesses),
        mcp: asBoolRecord(parsed.mcp),
        mcpRoute: asBoolRecord(parsed.mcpRoute),
        skills: asBoolRecord(parsed.skills),
        updates: {
          autoUpdate: typeof updates.autoUpdate === "boolean" ? updates.autoUpdate : undefined,
          developerSettings:
            typeof updates.developerSettings === "boolean" ? updates.developerSettings : undefined,
        },
        onboarding: {
          done: typeof onboarding.done === "boolean" ? onboarding.done : undefined,
        },
      };
    } catch {
      return empty;
    }
  }

  private write(): void {
    if (!this.file) return;
    try {
      mkdirSync(dirname(this.file), { recursive: true });
      writeFileSync(this.file, `${JSON.stringify(this.data, null, 2)}\n`, "utf8");
    } catch {
      /* best-effort; settings are non-critical */
    }
  }

  get model(): ModelRef | undefined {
    return this.data.model;
  }

  setModel(model: ModelRef): void {
    this.data.model = model;
    this.write();
  }

  harnessEnabled(id: string, fallback: boolean): boolean {
    return this.data.harnesses[id] ?? fallback;
  }

  setHarness(id: string, enabled: boolean): void {
    this.data.harnesses[id] = enabled;
    this.write();
  }

  mcpEnabled(name: string, fallback: boolean): boolean {
    return this.data.mcp[name] ?? fallback;
  }

  setMcp(name: string, enabled: boolean): void {
    this.data.mcp[name] = enabled;
    this.write();
  }

  mcpRouted(name: string, fallback: boolean): boolean {
    return this.data.mcpRoute[name] ?? fallback;
  }

  setMcpRoute(name: string, route: boolean): void {
    this.data.mcpRoute[name] = route;
    this.write();
  }

  skillEnabled(name: string, fallback: boolean): boolean {
    return this.data.skills[name] ?? fallback;
  }

  setSkill(name: string, enabled: boolean): void {
    this.data.skills[name] = enabled;
    this.write();
  }

  get autoUpdate(): boolean {
    return this.data.updates.autoUpdate ?? true;
  }

  get developerSettings(): boolean {
    return this.data.updates.developerSettings ?? false;
  }

  setAutoUpdate(enabled: boolean): void {
    this.data.updates.autoUpdate = enabled;
    this.write();
  }

  setDeveloperSettings(enabled: boolean): void {
    this.data.updates.developerSettings = enabled;
    this.write();
  }

  get onboardingDone(): boolean {
    return this.data.onboarding.done ?? false;
  }

  setOnboardingDone(done: boolean): void {
    this.data.onboarding.done = done;
    this.write();
  }
}
