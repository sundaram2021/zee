<div align="center">
  <img src="assets/128x128.png" width="80" alt="">
  <h1>Zee</h1>
  <p><strong>Switch coding agents without starting over.</strong></p>
  <p>A lightweight Rust IDE for OpenAI Codex, Claude Code, Google Antigravity and OpenCode.</p>
  <p>
    <a href="https://github.com/sundaram2021/zee/actions/workflows/ci.yml"><img src="https://github.com/sundaram2021/zee/actions/workflows/ci.yml/badge.svg?branch=main" alt="Native desktop builds"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-303238" alt="MIT license"></a>
    <a href="CONTRIBUTING.md#build-from-source"><img src="https://img.shields.io/badge/built_with-Rust-e66b24" alt="Built with Rust"></a>
  </p>
  <p>
    <a href="#install"><strong>Install</strong></a> ·
    <a href="https://github.com/sundaram2021/zee/raw/refs/heads/main/docs/zee.mp4"><strong>Download the 48-second tour</strong></a> ·
    <a href="docs/guide.md">User guide</a> ·
    <a href="CONTRIBUTING.md">Contribute</a>
  </p>
</div>

Ask Codex why a test fails. Switch to OpenCode and type **“Fix it and run the tests.”** Both agents work on the same branch, in the same chat. Your original checkout stays untouched until you merge.

<a href="https://github.com/sundaram2021/zee/raw/refs/heads/main/docs/zee.mp4">
  <img src="docs/activity.png" width="100%" alt="A Zee chat showing the steps Codex took to find the entry point, read files and run tests.">
</a>

<p align="center">
  <sub>Current desktop with a scripted Codex reply. The video shows the v0.5.0 interface with a real OpenCode process and scripted replies.</sub><br>
  <a href="https://github.com/sundaram2021/zee/raw/refs/heads/main/docs/zee.mp4">Full video with sound · MP4 · 1.8 MB</a> · <a href="docs/guide.md#walkthrough">Text walkthrough</a>
</p>

## Why Zee?

- **One Git worktree per chat.** Start a second task without stashing the first one. Zee removes clean worktrees after a local merge and keeps the conversation in Archive.
- **You control the handoff.** Confirm before sharing chat history and pinned notes with another provider. Your draft and files stay in place. [What transfers?](docs/guide.md#switch-agents)
- **See what the agent is doing.** Expand the row under each reply’s agent name to follow searches, file edits, commands and elapsed time. Stop a turn or write your next prompt while it runs.
- **Review and merge in one window.** Edit files, inspect diffs, open pull requests, manage issues and labels, comment and merge. [GitHub setup](docs/guide.md#github)

## Install

> The new chat interface, Codex streaming and Google sign-in are in the [latest main builds](https://github.com/sundaram2021/zee/actions/workflows/ci.yml?query=branch%3Amain+event%3Apush). The v0.5.0 packages below predate these changes.

Choose your download for [Zee v0.5.0](https://github.com/sundaram2021/zee/releases/tag/v0.5.0). No GitHub sign-in is required to download a release.

| Platform | Download | Getting started |
| --- | --- | --- |
| Windows x64 | [Portable ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-windows-x86_64.zip) | Extract the ZIP and run `Zee.exe` |
| macOS Apple silicon | [App ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-darwin-aarch64.zip) | Extract the ZIP and move `Zee.app` to Applications |
| macOS Intel | [App ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-darwin-x86_64.zip) | Extract the ZIP and move `Zee.app` to Applications |
| Linux x64 | [Debian package](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee_0.5.0_amd64.deb) · [Tarball](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-linux-x86_64.tar.gz) | Install the `.deb` or extract the tarball and run `./zee` |
| Linux ARM64 | [Debian package](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee_0.5.0_arm64.deb) · [Tarball](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-linux-aarch64.tar.gz) | Install the `.deb` or extract the tarball and run `./zee` |

[SHA-256 checksums](https://github.com/sundaram2021/zee/releases/download/v0.5.0/SHA256SUMS) · [Build from source](CONTRIBUTING.md#build-from-source) · [Development builds](https://github.com/sundaram2021/zee/actions/workflows/ci.yml?query=branch%3Amain+event%3Apush)

Windows packages are unsigned. macOS apps are ad hoc signed without notarization. Linux requires X11 or XWayland.

**Upgrading from a preview?** Install the native app manually. It leaves your older `~/.zee` data in place and starts with a new [local history](docs/guide.md#privacy-and-local-data).

## Your first chat

1. Install [Git](https://git-scm.com/downloads). For Antigravity, use **Sign in with Google** in Zee. For other agents, install [Codex](https://developers.openai.com/codex/cli/), [Claude Code](https://code.claude.com/docs/en/setup) or [OpenCode 2](https://opencode.ai/docs/).
2. Choose **New project**, **Open folder** or **Clone GitHub**. A clone opens automatically. Empty folders work too. Zee asks before initializing Git for your first chat.
3. Choose **Check** if you already signed in. **Connect** opens your agent’s sign-in flow. For OpenCode, select a provider in the terminal, finish signing in and return to Zee.
4. Choose **Open workspace**, type a message in **Chat** and press **Ctrl+Enter** to send. Use **Cmd+Enter** on macOS. Choose another agent below the message box to continue the same task.

> [!IMPORTANT]
> Agents can run commands with your local permissions. Use trusted projects and review changes before committing. A Git worktree isolates file changes but provides no security sandbox. [Local data and permissions](docs/guide.md#privacy-and-local-data)

## How lightweight?

Zee uses Rust and FLTK. It starts **zero AI processes at launch** and runs one agent turn at a time. File search runs on demand. OpenCode defaults to **Eco**, which closes its private server after each reply and resumes the session on the next turn.

In an [Ubuntu x64 desktop test](https://github.com/sundaram2021/zee/actions/runs/50610260221/job/156164796469), Zee peaked at **14.36 MiB of resident memory** during eight idle seconds. Active agents and their tools use additional memory. [How to reproduce the measurement](CONTRIBUTING.md#desktop-tests)

## Contributing

[Report a bug](https://github.com/sundaram2021/zee/issues/new), [browse open issues](https://github.com/sundaram2021/zee/issues) or [build and test a change](CONTRIBUTING.md). For a performance issue, include your OS, agent CLI version and whether the measurement covers Zee alone or the whole process tree.

Released under the [MIT license](LICENSE).
