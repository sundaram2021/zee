<div align="center">
  <img src="assets/128x128.png" width="80" alt="">
  <h1>Zee</h1>
  <p><strong>An open source desktop IDE for working with multiple coding agents.</strong></p>
  <p>One chat, one Git worktree. Switch between Codex, Claude Code, Antigravity and OpenCode.</p>
  <p>
    <a href="https://github.com/sundaram2021/zee/actions/workflows/ci.yml"><img src="https://github.com/sundaram2021/zee/actions/workflows/ci.yml/badge.svg?branch=main" alt="Native desktop builds"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-303238" alt="MIT license"></a>
    <a href="CONTRIBUTING.md#build-from-source"><img src="https://img.shields.io/badge/built_with-Rust-e66b24" alt="Built with Rust"></a>
  </p>
  <p>
    <a href="#install"><strong>Download</strong></a> ·
    <a href="#quickstart">Quickstart</a> ·
    <a href="https://open-source-7e599657.mintlify.app/">Documentation</a> ·
    <a href="#coding-agents">Coding agents</a> ·
    <a href="docs/guide.md">User guide</a> ·
    <a href="#contributing">Contribute</a>
  </p>
</div>

![While OpenCode explains Python’s sum(), the user opens cart.py, toggles the sidebar, then returns to Chat and sends the follow-up draft.](docs/opencode.webp)

<p align="center">
  <sub>Recorded on Linux with OpenCode v2.6.6 and Qwen3 0.6B running locally via Ollama. Waits shortened, playback sped up.</sub><br>
  <a href="docs/zee-chat.png">View the chat and token counts</a> ·
  <a href="https://github.com/sundaram2021/zee/raw/refs/heads/main/docs/opencode.mp4">Watch the demo (MP4)</a> · <a href="docs/guide.md#walkthrough">Full workflow guide</a>
</p>

## Why Zee?

Ask Codex why a test fails. Switch to OpenCode and send **“Fix it and run the tests.”** OpenCode picks up the same files and branch. You can inspect the patch, edit it yourself and merge without leaving Zee.

- **Keep tasks separate.** Each chat gets its own Git worktree. Start another fix without stashing the first one.
- **Choose what carries over.** Pin instructions and review the [handoff](docs/guide.md#switch-agents) before switching. Your draft stays local until you send it.
- **Follow the work.** Expand a reply to see searches, edits and commands. Write the next prompt while the agent works, or stop the turn.
- **Review before merging.** Inspect diffs in **Changes**, then merge locally or [open a GitHub pull request](docs/guide.md#github). A local merge removes the clean worktree and keeps the chat in **Archive**.

## Install

**Release · [v0.5.0](https://github.com/sundaram2021/zee/releases/tag/v0.5.0)** — Download a package below. No GitHub account required. [Release guide](https://github.com/sundaram2021/zee/blob/v0.5.0/docs/guide.md) · [SHA-256 checksums](https://github.com/sundaram2021/zee/releases/download/v0.5.0/SHA256SUMS)

| Platform | Download | Getting started |
| --- | --- | --- |
| Windows x64 | [Portable ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-windows-x86_64.zip) | Extract the ZIP and run `Zee.exe` |
| macOS Apple silicon | [App ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-darwin-aarch64.zip) | Extract the ZIP and move `Zee.app` to Applications |
| macOS Intel | [App ZIP](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-darwin-x86_64.zip) | Extract the ZIP and move `Zee.app` to Applications |
| Linux x64 | [Debian package](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee_0.5.0_amd64.deb) · [Tarball](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-linux-x86_64.tar.gz) | Install the `.deb` or extract the tarball and run `./zee` |
| Linux ARM64 | [Debian package](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee_0.5.0_arm64.deb) · [Tarball](https://github.com/sundaram2021/zee/releases/download/v0.5.0/zee-linux-aarch64.tar.gz) | Install the `.deb` or extract the tarball and run `./zee` |

Windows packages are unsigned. macOS apps are ad hoc signed without notarization. Linux requires X11 or XWayland.

**Upgrading from a preview?** Install the native app manually. It leaves your older `~/.zee` data in place and starts with a new [local history](docs/guide.md#privacy-and-local-data).

**Development · `main`** — For the desktop shown above, [build from source](#contributing) or download an artifact from a [successful main build](https://github.com/sundaram2021/zee/actions/workflows/ci.yml?query=branch%3Amain+event%3Apush). The redesigned chat, per-agent model picker, reply usage indicators, Codex app-server streaming and built-in Google sign-in are newer than v0.5.0.

Linux tarballs contain the same binary as the matching Debian package but skip dependency checks. In [main build 51701960571](https://github.com/sundaram2021/zee/actions/runs/51701960571), x86_64 (amd64) needs **glibc 2.34+** and aarch64 (arm64) needs **glibc 2.39+**. Check your system with `getconf GNU_LIBC_VERSION`. Requirements can change by build; newer packages list the minimum as `libc6` in `dpkg-deb -f ./zee_*.deb Depends`. On older systems, build from source.

## Quickstart

You need [Git](https://git-scm.com/downloads) and **one** [coding agent](#coding-agents). GitHub is optional for local projects.

1. **Open a project.** Choose **Open folder** and select a trusted Git repository. You can also [create a project or clone a repository](docs/guide.md#projects).
2. **Check your agent.** In New chat, choose one agent and **Check sign-in**. If you need to sign in, choose **Connect**, finish authentication and check again.
3. **Send a first prompt.** Choose an editable starter or type a message. Try “Find the entry point and explain how to run this project.” Press **Ctrl+Enter** (**Cmd+Enter** on macOS).
4. **Try a handoff.** If you have another agent set up, choose it below the draft, review the context and confirm. Send “Which tests cover that entry point?” to continue in the same worktree.

> [!IMPORTANT]
> A worktree separates files, not permissions. Agents can run commands as you and send project data to their providers. Review [permissions and local storage](docs/guide.md#privacy-and-local-data) before starting.

On `main`, choose **Access** beside **Model** to inspect with **Restricted**, work with **Default**, or confirm **Full Access** for each request. [Compare the four agents’ controls and limits](docs/guide.md#agent-access).

## Coding agents

| Agent | Setup | How Zee runs it on `main` |
| --- | --- | --- |
| [OpenAI Codex](https://developers.openai.com/codex/cli/) | `codex login` | Streams replies through a local [app-server](docs/guide.md#codex-streaming) that exits after each turn. |
| [Claude Code](https://code.claude.com/docs/en/setup) | `claude auth login` | Runs the CLI with Claude session persistence off. Zee keeps the chat locally. |
| [Google Antigravity](https://antigravity.google/docs/install/?tab=cli) | v0.5.0: install `agy` and run `agy login`. On `main`: [Sign in with Google](docs/guide.md#sign-in-with-google). | Uses an existing `agy` or downloads Google's runtime with your approval. |
| [OpenCode 2](https://opencode.ai/docs/) | `opencode auth login --standalone` | Uses a private server. **Eco** closes it after each reply and resumes the session on the next turn. |

Your provider controls model access, quotas and billing. On `main`, **Model** remembers your selection for each agent. Usage appears beside the reply when the provider reports it. [Connection help](docs/guide.md#connect-an-agent)

## Resource use

Zee is a native Rust and FLTK application. It starts no AI processes at launch, searches files on demand and runs one agent turn at a time.

In an [Ubuntu x64 desktop test](https://github.com/sundaram2021/zee/actions/runs/50610260221/job/156164796469), Zee peaked at **14.36 MiB of resident memory** during eight idle seconds. Active agents and their tools use additional memory. [How to reproduce the measurement](CONTRIBUTING.md#desktop-tests)

## Contributing

Install stable Rust, CMake 3.28+ and the [build dependencies for your platform](CONTRIBUTING.md#build-from-source). Then run the development version:

```sh
git clone https://github.com/sundaram2021/zee.git
cd zee
cargo run --release --locked
```

- **Find a task:** [browse issues](https://github.com/sundaram2021/zee/issues) and use the [source map](CONTRIBUTING.md#where-to-make-a-change) to locate the relevant module.
- **Submit a change:** run the [format, lint, test and build checks](CONTRIBUTING.md#test-a-change). Include the results and a screenshot for UI changes.
- **Report a bug:** [open an issue](https://github.com/sundaram2021/zee/issues/new) with your OS, agent version and reproduction steps. Remove credentials and private chat content.

## License

Zee is released under the [MIT license](LICENSE).
