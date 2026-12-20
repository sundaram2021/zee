# Zee

A native desktop IDE for **OpenAI Codex**, **Claude Code** and **Google Antigravity**. Pick a repository, start a chat and edit its files. Change agents at the bottom of the conversation. The branch, code, pinned notes and shared conversation stay together.

This branch is a Rust rewrite. The previous Tauri, Svelte and Node application remains in [Git history](https://github.com/sundaram2021/zee/tree/156bc2e2f97a2095e472f6c290bb591a04b54a7d). Zee uses FLTK and a sleeping event loop. There is no embedded web browser, server, continuous indexer or telemetry. The provider CLIs are separate programs and can use significantly more memory while running.

## Start here

1. Install [Git](https://git-scm.com/downloads) and at least one CLI below. Open Zee and choose a **trusted local Git repository** with a checked-out branch and an initial commit.
2. Click **Connect** for your agent, finish its official sign-in in the terminal or browser and click **Check again**. Existing CLI logins are detected. **Install** opens the provider’s setup page. Connect GitHub if you want remote features.
3. Open the workspace and send a message. **New chat** also creates an empty isolated checkout so you can edit manually. Use **Code** for the editor and **Changes** for the diff, commits, push, PRs and local merge.

| Account | CLI | Sign in manually if necessary |
| --- | --- | --- |
| [OpenAI Codex](https://developers.openai.com/codex/cli/) | codex | codex login |
| [Claude Code](https://code.claude.com/docs/en/setup) | claude | claude auth login |
| [Antigravity](https://antigravity.google/docs/install/?tab=cli) | agy | agy login |
| [GitHub](https://cli.github.com/) | gh | gh auth login --hostname github.com --web |

Use current CLI releases with JSON streaming support. Zee starts Codex in ephemeral mode and disables Claude session persistence. Antigravity runs with --no-server to avoid starting a shared server. The selected agent executes in the worktree with its own credentials, settings, billing and permissions. Codex uses workspace-write, Claude uses acceptEdits, and Antigravity follows its configured headless policy. Some tools can be denied in noninteractive mode. Worktrees isolate files, **they are not security sandboxes**. Only open projects and run agents you trust. Git push needs working Git credentials for origin.

## Work on a change

- **Chat** starts a branch from local HEAD. Uncommitted changes in the source checkout stay there. Ctrl+Enter sends a turn. On macOS use Command for shortcuts. Stop cancels the current process group. Zee allows one active turn at a time to bound resource use.
- **Switch** by choosing a different agent in the composer. Before switching an existing conversation, Zee asks about sharing context with the next provider. Each turn gets the original request, up to 96 KiB of recent message text, pinned instructions, branch, base and a Git status excerpt. Full messages stay in the local JSONL journal. Older turns can fall outside the prompt. In that case the agent receives the journal path for optional lookup, subject to its permissions. Use **Pin notes** for long-running requirements. Provider-private state, reasoning and live tool calls do not transfer.
- **Code** opens one editable UTF-8 file up to 2 MiB, with line numbers, basic highlighting for smaller files, Find (Ctrl+F), Save (Ctrl+S) and external edit protection. The explorer lists up to 5,000 entries per directory. Symlinks are excluded.
- **Changes** shows tracked changes since branching and lists untracked paths. Inspect new files before **Commit all**, which stages all non-ignored changes. **Open pull request** pushes the chat branch and targets its original local base branch on GitHub. **Merge locally** requires a clean base checkout and a fast-forward.
- **GitHub** reads the 60 most recently updated open issues and PRs from a github.com origin. View descriptions and the last page of comments, create issues, post comments, apply labels or squash merge against the displayed PR head. Branch protections still apply. Refresh runs on demand, on writes and approximately every 12–16 seconds in the foreground. Unfocused checks slow down and errors back off. No webhook server is needed.
- **Finish** archives a clean chat and removes its worktree, keeping the branch and messages. Successful local merges do this automatically. Background sync rotates through linked PRs and checks repository, branch, base and exact merged head before cleanup. Dirty, untracked, ignored and unsaved files prevent automatic removal. An agent finishing a single reply does not imply the task is finished.

## Build

Use stable Rust, CMake 3.28 or newer and a C++ toolchain. No JavaScript toolchain is required by Zee. Some CLI distributions have their own dependencies.

| Platform | Build prerequisites |
| --- | --- |
| macOS, Apple silicon or Intel | Xcode command line tools and CMake |
| Windows x64 | Visual Studio Build Tools with Desktop development with C++, CMake, Rust MSVC |
| Debian, Ubuntu, Mint | build-essential cmake libx11-dev libxext-dev libxinerama-dev libxcursor-dev libxft-dev libxfixes-dev libxrender-dev libfontconfig1-dev |
| Fedora | gcc-c++ cmake make libX11-devel libXext-devel libXinerama-devel libXcursor-devel libXft-devel libXfixes-devel libXrender-devel fontconfig-devel |
| Arch | base-devel cmake libx11 libxext libxinerama libxcursor libxft libxfixes libxrender fontconfig |

Linux uses X11 or XWayland. A terminal emulator is needed for interactive sign-in. Launch from a terminal if your desktop session cannot find your CLI installations.

~~~sh
git clone --branch rebuild/native-rust https://github.com/sundaram2021/zee.git
cd zee
cargo build --locked --release
cargo run --locked --release -- /path/to/project
~~~

Run **python scripts/package.py** after building for a local package in **dist/**. The packaging workflow targets a Windows portable ZIP, macOS app ZIPs, Linux tarballs and Debian packages. The macOS app is ad hoc signed. No notarization or Windows signing certificate is included.

## Local data and recovery

Zee stores plain-text chat metadata, messages and linked checkouts under **zee-native** in the platform local data directory. This is normally ~/.local/share on Linux, ~/Library/Application Support on macOS or %LOCALAPPDATA% on Windows. Override with ZEE_DATA outside your repository. Treat chat history as sensitive. Zee leaves older ~/.zee data alone and does not import legacy OpenCode sessions. There is one application instance per data directory.

If a checkout has been moved or its branch changed, Zee refuses to run an agent in it. Use **git worktree list** to locate worktrees, and **git branch --list 'zee/*'** to locate retained branches. Recover the branch with Git before removing any data directories.

## Verification

~~~sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
xvfb-run -a -s "-screen 0 1600x1050x24" bash scripts/smoke.sh
~~~

The Linux interaction test needs Xvfb, xauth, xdotool and Python 3. It uses disposable projects and controlled provider and GitHub commands. It exercises chat and editor tab switching, checks for excessive memory growth and prints process-only memory and CPU samples. The macOS and Windows jobs launch the release binary with a disposable project and check that it stays alive. These checks do not certify paid account access or live GitHub permissions. See the [Actions runs](https://github.com/sundaram2021/zee/actions) for native build status.

MIT licensed.
