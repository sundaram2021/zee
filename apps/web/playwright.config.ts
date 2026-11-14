import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  use: { baseURL: "http://127.0.0.1:5178", viewport: { width: 1280, height: 900 } },
  webServer: { command: `${process.env.ZEE_E2E_PREBUILT === "1" ? "" : "pnpm build && "}pnpm preview --host 127.0.0.1 --port 5178 --strictPort`, url: "http://127.0.0.1:5178", reuseExistingServer: !process.env.CI, timeout: 120_000 },
});
