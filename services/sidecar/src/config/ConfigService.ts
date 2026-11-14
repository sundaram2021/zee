import type { AppConfig, HarnessConfig, ModelRef } from "@zee/contracts";
import type { AdapterManager } from "../adapters/AdapterManager.js";
import type { McpManager } from "../mcp/McpManager.js";
import type { SkillsLoader } from "../skills/SkillsLoader.js";
import { SettingsStore } from "./SettingsStore.js";
import { parseOpenCodeModels, buildOpenCodeModels, type CatalogModel } from "../models/catalog.js";
import { runCapture } from "../util/process.js";
import { appVersion } from "../version.js";
import { logger } from "../util/logger.js";

const log = logger("config");

export class ConfigService {
  private catalog: CatalogModel[] = [];
  private catalogAt = 0;
  private config: AppConfig | null = null;

  constructor(
    private readonly workspace: string,
    private readonly adapters: AdapterManager,
    private readonly mcp: McpManager,
    private readonly skills: SkillsLoader,
    private readonly settings: SettingsStore = new SettingsStore(),
  ) {}

  private async loadCatalog(): Promise<void> {
    if (this.catalog.length > 0 && Date.now() - this.catalogAt < 60_000) return;
    const res = await runCapture("opencode", ["models"], { timeoutMs: 30000 });
    this.catalog = res.failed ? [] : parseOpenCodeModels(res.stdout);
    this.catalogAt = Date.now();
  }

  private async harnessConfigs(): Promise<HarnessConfig[]> {
    const opencode = this.adapters.get("opencode");
    const antigravity = this.adapters.get("antigravity");
    const ocModels = buildOpenCodeModels(this.catalog);
    const agModels = (await antigravity?.models()) ?? [];

    const make = (
      id: string,
      name: string,
      color: string,
      detail: string,
      models: HarnessConfig["models"],
    ): HarnessConfig => {
      const adapter = this.adapters.get(id);
      const fallbackEnabled = id === "antigravity" ? adapter?.status === "connected" : true;
      return {
        id,
        name,
        color,
        status: adapter?.status ?? "disabled",
        detail: adapter?.describe?.() ?? detail,
        enabled: this.settings.harnessEnabled(id, fallbackEnabled),
        models,
      };
    };

    return [
      make(
        "opencode",
        opencode?.name ?? "OpenCode",
        opencode?.color ?? "#5b8def",
        "opencode serve · full agent runtime",
        ocModels,
      ),
      make(
        "antigravity",
        antigravity?.name ?? "Antigravity",
        antigravity?.color ?? "#c792ea",
        "Google Antigravity agent (ACP)",
        agModels,
      ),
    ];
  }

  private defaultModel(harnesses: HarnessConfig[]): ModelRef {
    for (const h of harnesses) {
      if (!h.enabled || h.status !== "connected") continue;
      const model = h.models[0];
      if (model) return { harness: h.id, id: model.id, name: model.name };
    }
    return { harness: "opencode", id: "", name: "Select a model" };
  }

  async assemble(): Promise<AppConfig> {
    await this.loadCatalog();
    const harnesses = await this.harnessConfigs();
    const selected = this.config?.model ?? this.settings.model;
    const valid = selected && harnesses.some((h) => h.enabled && h.status === "connected" && h.id === selected.harness && h.models.some((m) => m.id === selected.id));
    const config: AppConfig = {
      workspace: this.workspace,
      model: valid ? selected : this.defaultModel(harnesses),
      harnesses,
      mcp: this.mcp.list(),
      skills: this.skills.list(),
      updates: {
        autoUpdate: this.settings.autoUpdate,
        developerSettings: this.settings.developerSettings,
      },
      version: appVersion,
    };
    this.config = config;
    log.info(`config: ${harnesses.length} harnesses, ${this.mcp.list().length} mcp, ${this.skills.list().length} skills`);
    return config;
  }

  setModel(model: ModelRef): void {
    if (this.config) this.config.model = model;
    this.settings.setModel(model);
  }

  setHarnessEnabled(id: string, enabled: boolean): void {
    this.settings.setHarness(id, enabled);
    const harness = this.config?.harnesses.find((h) => h.id === id);
    if (harness) harness.enabled = enabled;
  }

  setUpdateSettings(settings: { autoUpdate?: boolean; developerSettings?: boolean }): void {
    if (settings.autoUpdate !== undefined) {
      this.settings.setAutoUpdate(settings.autoUpdate);
      if (this.config) this.config.updates.autoUpdate = settings.autoUpdate;
    }
    if (settings.developerSettings !== undefined) {
      this.settings.setDeveloperSettings(settings.developerSettings);
      if (this.config) this.config.updates.developerSettings = settings.developerSettings;
    }
  }

  get onboardingDone(): boolean {
    return this.settings.onboardingDone;
  }

  setOnboardingDone(done: boolean): void {
    this.settings.setOnboardingDone(done);
  }
}
