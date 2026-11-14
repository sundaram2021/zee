import { expect, test, type Page, type WebSocketRoute } from "@playwright/test";
import type { AppConfig } from "@zee/contracts";

async function service(page: Page, options: { repo?: boolean; rejectSend?: boolean; ws?: string; endpoint?: string; workspace?: string; done?: boolean; files?: Record<string, string>; navigate?: boolean; onSocket?: (socket: WebSocketRoute) => void } = {}) {
  const config: AppConfig = {
    workspace: "C:\\projects\\demo",
    model: { harness: "antigravity", id: "gemini-test", name: "Gemini Test" },
    harnesses: [
      { id: "opencode", name: "OpenCode", color: "#888", enabled: true, status: "error", detail: "OpenCode is not installed", models: [] },
      { id: "antigravity", name: "Antigravity", color: "#888", enabled: true, status: "connected", detail: "Antigravity ready", models: [{ id: "gemini-test", name: "Gemini Test" }] },
    ],
    mcp: [], skills: [], updates: { autoUpdate: false, developerSettings: false }, version: "test",
  };
  let done = options.done ?? false;
  let repo = options.repo ?? true;
  const calls: Array<{ method: string; params: Record<string, unknown> }> = [];
  await page.routeWebSocket(options.endpoint ?? "ws://127.0.0.1:49999", (socket) => {
    options.onSocket?.(socket);
    socket.onMessage((raw) => {
      const { id, method, params = {} } = JSON.parse(String(raw)) as { id: string; method: string; params?: Record<string, unknown> };
      calls.push({ method, params });
      if (method === "dispatchCommand" && params.kind === "SendMessage" && options.rejectSend) {
        socket.send(JSON.stringify({ id, ok: false, error: "Provider is temporarily unavailable" }));
        return;
      }
      let result: unknown = {};
      if (method === "getSnapshot") result = {
        config: { ...config, workspace: options.workspace ?? config.workspace }, lastSeq: 0, status: { totalThreads: 1, agentsRunning: 0 },
        threads: [{ id: "th_zee", kind: "zee", title: "Zee", harness: "antigravity", model: "gemini-test", status: "idle", messages: [], createdAt: 1, updatedAt: 1 }],
      };
      if (method === "preflight") result = { workspace: config.workspace, onboardingDone: done, checks: [
        { id: "git", label: "Git", ok: true, detail: "Git ready", fixable: false },
        { id: "repo", label: "Git repository", ok: repo, detail: repo ? "Repository ready" : "No initial commit", fixable: !repo },
        { id: "opencode", label: "OpenCode", ok: false, detail: "Not installed", fixable: false },
      ] };
      if (method === "antigravityStatus") result = { installed: true, signedIn: true, version: "test", executablePath: "test", detail: "Ready" };
      if (method === "listTree") result = Object.keys(options.files ?? {}).map((path) => ({ path, name: path, type: "file" }));
      if (method === "readFile") result = { path: params.path, content: options.files?.[String(params.path)] ?? "" };
      if (method === "writeFile") result = { ok: true };
      if (method === "replayEvents") result = [];
      if (method === "gitStatus") result = { available: true, branch: "main", changed: 0, staged: 0, unstaged: 0, files: [] };
      if (method === "gitBranches") result = { current: "main", local: ["main"] };
      if (method === "preflightFix") { repo = params.fix === "init-repo"; result = { ok: repo, output: "Initialized" }; }
      if (method === "dispatchCommand") { if (params.kind === "SetOnboardingDone") done = true; result = { accepted: true }; }
      socket.send(JSON.stringify({ id, ok: true, result }));
    });
  });
  if (options.navigate !== false) {
    page.on("pageerror", (error) => console.error(error));
    await page.goto(`/?ws=${encodeURIComponent(options.ws ?? options.endpoint ?? "ws://127.0.0.1:49999")}`, { waitUntil: "domcontentloaded" });
  }
  return calls;
}

test("browser onboarding completes with Antigravity alone and stays complete after reload", async ({ page }) => {
  await service(page);
  await expect(page.getByRole("button", { name: "Use current workspace" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Clone Repository", exact: true })).toBeDisabled();
  await page.getByRole("button", { name: "Use current workspace" }).click();
  await expect(page.getByRole("heading", { name: "Set up your workspace" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Start building", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Start building", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Set up your workspace" })).not.toBeVisible();
  await page.reload();
  await expect(page.getByPlaceholder("Give an instruction…", { exact: false })).toBeVisible();
  await expect(page.getByRole("button", { name: "Use current workspace" })).not.toBeVisible();
});

test("repository repair uses the correct fix and enables completion only when ready", async ({ page }) => {
  const calls = await service(page, { repo: false });
  await page.getByRole("button", { name: "Use current workspace" }).click();
  await expect(page.getByRole("button", { name: "Start building", exact: true })).toBeDisabled();
  await page.getByRole("button", { name: "Initialize repository" }).click();
  await expect(page.getByRole("button", { name: "Start building", exact: true })).toBeEnabled();
  expect(calls.some((call) => call.method === "preflightFix" && call.params.fix === "init-repo")).toBeTruthy();
  await page.getByRole("button", { name: "Configure MCP servers" }).click();
  await page.getByRole("button", { name: "Setup", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Setup", exact: true })).toBeVisible();
});

test("failed chat submission preserves the user's draft and displays the error", async ({ page }) => {
  await service(page, { rejectSend: true });
  await page.getByRole("button", { name: "Use current workspace" }).click();
  await page.getByRole("button", { name: "Start building", exact: true }).click();
  const composer = page.getByPlaceholder("Give an instruction…", { exact: false });
  await composer.fill("Build the login page");
  await composer.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Provider is temporarily unavailable");
  await expect(composer).toHaveValue("Build the login page");
});

test("a malformed connection link shows an error and can be repaired without reloading", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await service(page, { ws: "ws://127.0.0.1:49999)" });
  await expect(page.getByRole("heading", { name: "Could not connect to Zee" })).toBeVisible();
  await expect(page.getByText("The local service address is invalid.", { exact: false })).toBeVisible();
  await page.getByRole("textbox", { name: "Local service address" }).fill("ws://127.0.0.1:49999");
  await page.getByRole("button", { name: "Retry connection", exact: true }).click();
  await expect(page.getByRole("button", { name: "Use current workspace" })).toBeVisible();
  await expect(page.locator(".crumbbar .ws")).toHaveText("demo");
  await expect(page.getByRole("heading", { name: "Starting Zee…" })).not.toBeVisible();
  expect(errors).toEqual([]);
  await page.reload();
  await expect(page.getByRole("button", { name: "Use current workspace" })).toBeVisible();
});

async function editSource(page: Page, text: string): Promise<void> {
  const input = page.locator(".monaco-editor textarea");
  await input.press("ControlOrMeta+A");
  await page.keyboard.type(text);
  await expect(page.locator(".ctab .dirty")).toBeVisible();
}

test("switching service workspaces discards only confirmed edits and never saves old contents into the new repository", async ({ page }) => {
  let socketA: WebSocketRoute | undefined;
  const writesB = await service(page, { endpoint: "ws://127.0.0.1:49998", workspace: "C:\\projects\\B", done: true, files: { "source.ts": "const originalB = true;" }, navigate: false });
  await service(page, { workspace: "C:\\projects\\A", done: true, files: { "source.ts": "const originalA = true;" }, onSocket: (socket) => { socketA = socket; } });
  await page.locator('.node[data-path="source.ts"]').click();
  await editSource(page, "const unsavedA = true;");
  socketA!.close();
  await page.getByRole("textbox", { name: "Local service address" }).fill("ws://127.0.0.1:49998");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Retry connection", exact: true }).click();
  await expect(page.locator(".crumbbar .ws")).toHaveText("B");
  await expect(page.locator(".editor-pane")).toHaveCount(0);
  await expect(page.locator(".ctab .dirty")).toHaveCount(0);
  expect(writesB.filter((call) => call.method === "writeFile")).toEqual([]);
  await page.locator('.node[data-path="source.ts"]').click();
  await expect(page.locator(".monaco-editor .view-lines")).toContainText("originalB");
  await editSource(page, "const editedB = true;");
  await page.getByTitle("Save (⌘S)", { exact: true }).click();
  await expect.poll(() => writesB.filter((call) => call.method === "writeFile")).toHaveLength(1);
  expect(writesB.find((call) => call.method === "writeFile")?.params.content).toBe("const editedB = true;");
});

test("declining a workspace change preserves edits for saving back to the original service", async ({ page }) => {
  let socketA: WebSocketRoute | undefined;
  const callsB = await service(page, { endpoint: "ws://127.0.0.1:49998", workspace: "C:\\projects\\B", done: true, navigate: false });
  const callsA = await service(page, { workspace: "C:\\projects\\A", done: true, files: { "source.ts": "const originalA = true;" }, onSocket: (socket) => { socketA = socket; } });
  await page.locator('.node[data-path="source.ts"]').click();
  await editSource(page, "const preservedA = true;");
  socketA!.close();
  await page.getByRole("textbox", { name: "Local service address" }).fill("ws://127.0.0.1:49998");
  page.once("dialog", (dialog) => dialog.dismiss());
  await page.getByRole("button", { name: "Retry connection", exact: true }).click();
  await expect(page.getByText("Workspace change cancelled.", { exact: false })).toBeVisible();
  await expect(page.locator(".crumbbar .ws")).toHaveText("A");
  await page.getByRole("button", { name: "Retry connection", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Could not connect to Zee" })).not.toBeVisible();
  await expect(page.locator(".ctab .dirty")).toBeVisible();
  await page.getByTitle("Save (⌘S)", { exact: true }).click();
  await expect.poll(() => callsA.filter((call) => call.method === "writeFile")).toHaveLength(1);
  expect(callsA.find((call) => call.method === "writeFile")?.params.content).toBe("const preservedA = true;");
  expect(callsB.filter((call) => call.method === "writeFile")).toEqual([]);
});

test("automatic reconnect verifies workspace identity even when the service URL is unchanged", async ({ page }) => {
  let socket: WebSocketRoute | undefined;
  const options = { workspace: "C:\\projects\\A", done: true, files: { "source.ts": "const original = true;" }, onSocket: (connection: WebSocketRoute) => { socket = connection; } };
  const calls = await service(page, options);
  await page.locator('.node[data-path="source.ts"]').click();
  await editSource(page, "const unsavedA = true;");
  options.workspace = "C:\\projects\\B";
  page.once("dialog", (dialog) => dialog.accept());
  socket!.close();
  await expect(page.locator(".crumbbar .ws")).toHaveText("B");
  await expect(page.locator(".editor-pane")).toHaveCount(0);
  expect(calls.filter((call) => call.method === "writeFile")).toEqual([]);
});
