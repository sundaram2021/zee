<p align="center">
  <img src="zee.svg" width="76" alt="Zee logo" />
</p>

<h1 align="center">Zee</h1>

<p align="center">
  <strong>A local-first desktop IDE for orchestrating coding agents.</strong><br />
  Run agents in isolated git worktrees. Bring your own models, MCP servers, and skills.
</p>

<p align="center">
  <a href="https://github.com/sundaram2021/zee/releases"><img src="https://img.shields.io/github/v/release/sundaram2021/zee?include_prereleases&sort=semver&color=f97316" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-f97316.svg" alt="MIT license" /></a>
  <a href="https://www.typescriptlang.org/"><img src="https://img.shields.io/badge/TypeScript-strict-3178c6?logo=typescript&logoColor=white" alt="TypeScript strict" /></a>
  <a href="https://tauri.app/"><img src="https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&logoColor=white" alt="Tauri 2" /></a>
  <a href="#contributing"><img src="https://img.shields.io/badge/PRs-welcome-f43f5e.svg" alt="PRs welcome" /></a>
</p>

<p align="center">
  <img src="docs/welcome.png" alt="Zee welcome screen" width="920" />
</p>

Zee is an open-source, local-first desktop IDE that puts a real code editor, a multi-agent workspace, and your local coding harnesses in one window. It does not resell tokens or proxy your subscriptions. It orchestrates the tools you already use: **OpenCode** for agent execution and **Antigravity** as a model and MCP source.

Every message can become an independent agent thread with its own git worktree. Parallel agents can work on the same repository without stepping on each other. When a thread is done, commit and open a PR, merge it locally, or discard it.

## Why Zee

- **Local-first by design.** The UI, the event store, and the agent runtime live on your machine. Zee has no hosted backend and no telemetry.
- **Parallel without collisions.** Each thread gets its own git worktree and branch, so agents can run side by side.
- **Your subscriptions, your models.** Use the harnesses and providers you already pay for. Zee does not resell inference.
- **Inspectable state.** Every change is a domain event. Reconnecting clients replay events and rebuild the exact UI.
- **Built to extend.** Harnesses implement one lean adapter interface. A new harness is a new adapter, not a rewrite.
- **Open source.** MIT licensed. Read the code, fork it, shape it.

## Features

### Workspace and editor
- Open a folder, clone a repository, or jump back into a recent workspace.
- Monaco editor with tabs, syntax highlighting, and in-file search.
- File tree with create, rename, and delete actions.
- Git diff view and Markdown preview.

### Multi-agent workspace
- Each prompt runs as its own agent column with an independent transcript.
- Live streaming output, tool-call cards, status, stop, retry, and fork controls.
- History sidebar with search and running/history grouping.
- Per-thread model and harness selection.

### Isolated execution
- Each thread runs in `~/.zee/worktrees/<threadId>` on branch `orch/<shortId>`.
- Agents never share a working directory, so parallel edits do not collide.
- Checkpoints are git commits in the thread worktree and can be restored.
- Land work with **Commit & PR**, merge locally, or discard the worktree.

### Harnesses and models
- **OpenCode** is the full agent runtime: sessions, turns, streaming, tools, and interrupts.
- **Antigravity** contributes models and MCP configuration.
- Two-level model picker with search and recent models.
- Harness enable/disable and per-harness model lists.

### MCP
- Discovers servers from OpenCode, Antigravity, and Engram.
- Connects only when enabled and exposes tools, resources, and status.
- Third-party MCP routing is **opt-in** per server.
- Shows serialized tool-schema size so a 100k-token server does not silently consume every request.
- Test panel for calling a tool with JSON arguments.

### Skills
- Discovers `SKILL.md` files from `~/.agents/skills`, `~/.config/opencode/skills`, and `~/.claude/skills`.
- Parses YAML frontmatter and lets you enable skills per workspace.
- Injects enabled skills into the agent system prompt.
- Invoke a skill from chat with `/skill-name`.

### Git
- Status, staged/unstaged diffs, per-file staging, and branch switching.
- Commit and open a PR from a thread branch.
- Local merge and worktree discard flows.
- Graceful fallback when `gh` or a remote is not configured.

### Updates
- Auto-update is on by default and installs **stable** releases only.
- **Developer Settings** opts into prerelease, nightly, and dev builds.
- Downloads are verified against the GitHub asset SHA-256 digest.
- Packaged builds launch the NSIS/MSI installer; development runs do not auto-install.

## Quick start

### Install a release

Download the latest build from [GitHub Releases](https://github.com/sundaram2021/zee/releases/latest). Current installers target **Windows x64**. The Tauri shell is cross-platform, but other platforms are not packaged yet.

### Build from source

```bash
git clone https://github.com/sundaram2021/zee.git
cd zee
pnpm install

# sidecar + web UI with hot reload
pnpm dev

# or launch the desktop shell
pnpm tauri
```

### Prerequisites

| Requirement | Needed for |
| --- | --- |
| Node.js 20+ | Sidecar and web UI |
| pnpm 11+ | Workspace install and scripts |
| Git | Worktrees, checkpoints, and PR landing |
| Rust stable + platform toolchain | Tauri desktop shell |
| [OpenCode CLI](https://opencode.ai) | Agent runtime |
| GitHub CLI (`gh`) | Optional: Commit & PR |
| Antigravity | Optional: model and MCP source |

On Windows, install the MSVC Build Tools when setting up Rust. If `opencode` is not on `PATH`, install it before starting Zee.

## Development

```bash
pnpm dev        # sidecar + web, hot reload
pnpm tauri      # desktop shell (builds contracts and sidecar first)
pnpm sidecar    # sidecar only
pnpm web        # web UI only
pnpm build      # contracts, sidecar, and web production build
pnpm test       # unit tests
pnpm typecheck  # build contracts, then typecheck every package
pnpm lint       # lint every package that defines a lint script
```

The Rust shell lives in `apps/desktop/src-tauri`. Use `cargo check` and `cargo fmt` there when changing desktop code.

## Architecture

```text
┌────────────────────────────────────────────────────┐
│ Tauri 2 shell (Rust)                               │
│  └─ Svelte 5 webview (Monaco, typed WS client)     │
│       request/response RPC + event replay           │
└─────────────────────────┬──────────────────────────┘
                          │ ws://127.0.0.1
┌─────────────────────────▼──────────────────────────┐
│ Node sidecar — the single authority                │
│  EventStore → ReadModel → connected clients        │
│  AdapterManager · McpManager · SkillsLoader        │
│  GitService · WorktreeService · FilesService       │
└───────┬───────────────────────┬────────────────────┘
        │                       │
  opencode serve           MCP clients
  (JSON-RPC / SSE)         stdio · SSE · HTTP
```

Zee is built around a few deliberate constraints:

- **The sidecar is the single authority.** The UI is intentionally dumb and depends only on `@zee/contracts`, never on concrete adapters.
- **Event sourcing.** Every state change is appended to the store and projected into a read model. Reconnecting clients call `replayEvents(fromSeq)` and recover without duplicate state.
- **Adapters at the boundary.** Harnesses satisfy one lean `HarnessAdapter` interface. Adding a provider means adding an adapter, not editing orchestration code.
- **Worktrees for isolation.** Parallel agents get separate directories and branches. The workspace stays clean until you land a thread.
- **Schemas first.** RPC, domain events, read models, and config are defined with zod. TypeScript types are inferred; there is no `any`.

## Project layout

```text
apps/desktop        Tauri 2 shell (Rust)
apps/web            Svelte 5 + Vite UI (lazy Monaco)
services/sidecar    Node authority: WS/HTTP, events, adapters, MCP, git, files
packages/contracts  zod schemas for RPC, domain events, read model, config
docs                Screenshots and documentation assets
```

## Runtime flow

1. Tauri starts the Node sidecar and waits for its loopback port.
2. The webview connects over WebSocket and bootstraps config and snapshot state.
3. A prompt dispatches `StartThread`; the sidecar creates a worktree and an OpenCode session.
4. Provider events stream into the event store, through the read model, and out to clients.
5. Tool calls route to MCP clients or local git/files services and appear as event-backed cards.
6. Enabled skills are injected as the system prompt before the turn starts.
7. On exit, the Rust shell kills the sidecar and its entire process tree, including `opencode serve` and stdio MCP servers.

## Configuration

| Path | Purpose |
| --- | --- |
| `~/.zee/config.json` | User settings: model, harness/MCP/skill toggles, update channel |
| `~/.zee/events/<hash>.jsonl` | Per-workspace event journal |
| `~/.zee/worktrees/<threadId>` | Isolated agent worktrees |
| `~/.zee/memory/<hash>.json` | Workspace memory store |
| `~/.zee/opencode.agents.json` | Generated OpenCode profile for subagents |
| `~/.zee/opencode.zee.json` | Generated OpenCode profile for the Zee session |
| `~/.zee/updates/` | Downloaded update installers |

Zee reads existing configuration instead of copying it into the repository:

- OpenCode: `~/.config/opencode/opencode.json`
- Antigravity MCP: `~/.gemini/antigravity/mcp_config.json` and `~/.gemini/antigravity-ide/mcp_config.json`
- Skills: `~/.agents/skills`, `~/.config/opencode/skills`, `~/.claude/skills`

Generated OpenCode profiles can contain tokens. They are written outside the repository with mode `0600`. Never commit them.

## Security

- The sidecar listens on loopback only.
- MCP configuration and credentials are read at runtime from your home directory.
- Third-party MCP tools are not exposed to agents unless you explicitly route them.
- Zee runs agents with your local user permissions. Review diffs and checkpoints before landing work.
- There is no hosted Zee backend and no telemetry.

## Contributing

Contributions are welcome. Good first steps:

1. Open an issue describing the bug or proposal.
2. Fork the repository and create a focused branch.
3. Make the change, add tests for behavior changes, and keep the architecture rules intact.
4. Run the gates:

```bash
pnpm typecheck
pnpm test
pnpm build
```

5. Open a pull request with a clear description and screenshots for UI changes.

Use conventional commit messages (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`). Keep the sidecar as the source of truth, put orchestration logic in the sidecar, and keep the UI dependent on contracts. Read [`AGENTS.md`](AGENTS.md) before larger changes.

## Status

Zee is under active development. The event schemas and internal APIs may change before a stable `1.0`. Current release: `v0.5.0-dev.1`.

Planned work:

- SQLite-backed persistence alongside the JSONL journal
- Signed update channels and broader platform packaging
- More harness adapters
- Performance and memory profiling for long-running sessions

## License

[MIT](LICENSE) © 2026 Sundaram Kumar Jha

## Acknowledgements

Zee stands on the shoulders of [OpenCode](https://opencode.ai), Antigravity, [Tauri](https://tauri.app/), [Svelte](https://svelte.dev/), [Monaco Editor](https://microsoft.github.io/monaco-editor/), [zod](https://zod.dev/), [ws](https://github.com/websockets/ws), [cross-spawn](https://github.com/moxystudio/node-cross-spawn), and [Lucide](https://lucide.dev/).

Built for people who want to own their agent stack.
