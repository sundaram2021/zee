# <img src="assets/128x128.png" width="42" alt=""> Zee

A native desktop IDE for **OpenAI Codex**, **Claude Code**, **Google Antigravity** and **OpenCode**. Open an empty folder, bring a local project or clone from GitHub. Change agents at the bottom of the conversation. The branch, code, pinned notes and shared conversation stay together.

Zee is written in Rust. The previous Tauri, Svelte and Node application remains in [Git history](https://github.com/sundaram2021/zee/tree/156bc2e2f97a2095e472f6c290bb591a04b54a7d). Zee uses FLTK and a sleeping event loop. Zee has no embedded browser, permanent server, continuous indexer or telemetry. The provider CLIs are separate programs and can use significantly more memory while running.

![Zee in light mode with a project open and all four agents in the composer](docs/workspace.png)

## Start here

Choose a project on the welcome screen. You can also click the project name in the sidebar to switch projects.

| Action | What happens |
| --- | --- |
| **New project** | Name your project, pick its parent directory and start editing in the new folder. |
| **Open folder** | Select a trusted empty folder, existing project or repository root. Plain folders open directly in Code. Existing Git repositories use isolated chat branches. |
| **Clone GitHub** | Enter `owner/repo`, an HTTPS GitHub URL or a GitHub SSH URL. Choose the parent folder. Zee downloads in the background and opens the completed repository automatically. |

Use **+ File** and **+ Folder** to start working. Opening a plain folder leaves it as it is. Before your first chat or change review, Zee offers to initialize Git locally. Review the proposed files before accepting the first commit. Cancel to adjust `.gitignore`. Git initialization remains local. New repositories also get local exclusions for common credentials and build directories. Names alone cannot identify every secret, so check the list. Existing staged files in repositories with no commits are left alone. Complete that first commit yourself and reopen the folder.

[Git](https://git-scm.com/downloads) is needed for isolated chats and cloning. A clone always uses a new destination. The existing directory survives if a name is already taken. **Cancel clone** stops the transfer. Use configured Git credentials for private projects or run [gh auth setup-git](https://cli.github.com/manual/gh_auth_setup-git) after signing in to the GitHub CLI. SSH requires a trusted host key and a ready SSH agent. Never put a password or token into the address.

~~~sh
zee /path/to/project
zee --new "My app" /path/to/projects
zee --clone owner/repo /path/to/projects
~~~

### Connect an agent

Choose **Check** beside an agent to use an existing CLI login. If prompted, choose **Connect**, finish the provider’s sign-in and choose **Check** again. **Install** opens the setup page. Open **Chat** and send a message to begin. Only the selected agent needs an account. GitHub is optional.

| Account | CLI | Sign in manually if necessary |
| --- | --- | --- |
| [OpenAI Codex](https://developers.openai.com/codex/cli/) | codex | codex login |
| [Claude Code](https://code.claude.com/docs/en/setup) | claude | claude auth login |
| [Antigravity](https://antigravity.google/docs/install/?tab=cli) | agy | agy login |
| [OpenCode 2](https://opencode.ai/docs/) | opencode | opencode auth login --standalone |
| [GitHub](https://cli.github.com/) | gh | gh auth login --hostname github.com --web |

Use current CLI releases with JSON streaming support. Zee starts Codex in ephemeral mode and disables Claude session persistence. Antigravity runs with --no-server to avoid starting a shared server. The selected agent executes in the worktree with its own credentials, settings, billing and permissions. Codex uses workspace-write, Claude uses acceptEdits, and Antigravity follows its configured headless policy. Some tools can be denied in noninteractive mode. Worktrees isolate files, **they are not security sandboxes**. Only open projects and run agents you trust. Git push needs working Git credentials for origin.

### Follow the current turn

The row above the composer shows what the selected agent reports, elapsed time and the number of tool calls. Click the row to see up to seven recent phases. Repeated actions are grouped. You can type your next draft while it runs or press **Stop**.

Zee shows **Thinking** when a provider reports a reasoning phase. A quiet provider shows **Waiting for model**. A tool call is an attempt, so check **Changes** before merging. Only fixed labels, counts and times enter the activity view. The row stays available after the reply and clears on the next turn or when you switch agents or chats. The history is kept in memory and excluded from prompts and chat logs.

![Expanded live activity during a scripted OpenCode turn in Zee’s dark theme](docs/activity.png)

### OpenCode 2

Install the [OpenCode 2 CLI](https://opencode.ai/docs/) and choose **OpenCode** in the chat composer. **Check** verifies that the v2 executable is available. **Connect** opens the provider picker in a terminal. Local models and existing OpenCode credentials work without a new login. Zee never asks for a provider key. Under **Settings → Agents → OpenCode**, keep the configured default or enter a specific `provider/model` and a supported effort variant. Plan uses the OpenCode plan agent. Work on files uses build.

| OpenCode power | When the private server closes |
| --- | --- |
| **Eco** (default) | After every reply. The next request starts a fresh process and resumes the saved session. |
| **Balanced** | After 30 seconds without a new turn. |
| **Performance** | When you switch agents, chats or projects, end the chat or quit Zee. |

Zee starts the installed binary only on demand, using the [native v2 API](https://opencode.ai/docs/build/api/). The server listens on an ephemeral IPv4 loopback port with a fresh credential for each launch. The client disables proxies and redirects, subscribes to session events and closes the server's control pipe to shut it down. Stop, failed requests and changes to the power setting also release the server. Zee leaves independently running OpenCode services alone.

Each chat keeps its own OpenCode session ID and journal position. When you return from another agent, Zee checks the session and worktree, then shares the intervening messages, current pinned notes and Git status. A missing session, failed turn or model or mode change starts a new session from the bounded chat history. OpenCode also stores its own local history and may capture [file snapshots](https://opencode.ai/docs/snapshots/). Removing a checkout does not erase that data. Review project plugins and tools before opening an unfamiliar repository. Zee prompts for individual permission requests. Interactive forms require a new prompt.

### Read-only Codex home

If the configured `CODEX_HOME` or the default `~/.codex` is read-only, Zee gives the CLI its own writable profile under the Zee data directory. Choose **Settings → OpenAI Codex → Check → Connect**, finish the new sign-in and click **Check** again. Login, status, logs and chat use the same profile. If no terminal is available, use the path shown in Settings as `CODEX_HOME` when running `codex login`.

Zee keeps the original profile intact. Credentials, custom configuration and project trust settings are never copied. Review your settings before using the new profile. The CLI manages its own login data. This fixes a read-only home directory, while sandbox and worktree permissions still apply.

## Settings

**General** covers appearance and accounts. **Editor** lets you toggle line numbers, word wrap, reopening the previous project and periodic GitHub refresh. **Agents** keeps independent profiles for each CLI. **Worktrees** lists Zee checkouts for the current project.

### Agent controls

| Setting | How to use it |
| --- | --- |
| Model | Enter a model ID or alias accepted by the signed-in CLI. Clear the field for the provider default. |
| Reasoning effort | Select the highest level your model supports for difficult tasks. High effort can take longer and use more quota. A rejected option fails visibly. Zee will not retry or silently change providers. |
| Mode | Work on files, or choose Plan. Plan requests analysis without edits using Codex read-only, Claude plan mode, Antigravity plan mode or the OpenCode plan agent. Keep the provider's security controls configured. |
| Shared history | Standard includes up to 96 KiB of recent messages. Extended allows 384 KiB. If a reply exceeds the available space, Zee keeps its most recent text and saves the full conversation locally. The provider's model context and input limits still apply. |
| Run time | Choose one hour, four hours or Until stopped. Use Stop to cancel. |

Profiles apply to the next request. Availability varies by account, CLI release and model. See [Codex configuration](https://developers.openai.com/codex/config-reference/), [Claude Code CLI](https://code.claude.com/docs/en/cli-reference), [Antigravity CLI](https://antigravity.google/docs/cli/reference/) and [OpenCode](https://opencode.ai/docs/). You can use **Reset agent** to restore defaults for one profile.

![Agent controls](docs/agents.png)

### Clean up worktrees

In **Settings → Worktrees**, use **Copy path** to locate a checkout. **Remove** asks for confirmation, checks the Git branch and directory, then removes the clean checkout and archives its chat. The Git branch and chat history remain available. Locked, modified, ignored, untracked and hidden index changes block cleanup. Move files you need or commit your changes first. **Refresh** also looks for leftover Zee checkouts after an interrupted session.

![Worktree manager](docs/worktrees.png)

### Appearance and shortcuts

**System** follows the desktop at launch and when Zee regains focus. Pick **Light** or **Dark** in **Settings** for a fixed appearance. The editor font size ranges from 12 to 22. Changes apply immediately and persist in `settings.json`. Linux reads GTK, the desktop portal, KDE or GNOME preferences when available and falls back to Light.

![Dark appearance and account settings in the Linux desktop test project](docs/settings.png)

Use Command in place of Ctrl on macOS.

| Shortcut | Action |
| --- | --- |
| Ctrl+K | Search commands, including agent switches |
| Ctrl+P | Open a file from the project or chat worktree |
| Ctrl+1 / 2 / 3 / 4 | Chat, Code, Changes or GitHub |
| Ctrl+, | Open or close Settings |
| Ctrl+N | New chat |
| Ctrl+Enter | Send |
| Ctrl+F / Ctrl+S | Find in file or save |

The file picker lists tracked and non-ignored untracked paths on demand. In plain folders it searches locally, skipping common build and credential names. Type parts of a path in any order, move with the arrow keys and press Enter. It shows up to 80 matches and drops its file list when closed. Use the directory browser for projects above 50,000 paths or 8 MiB of path data.

## Resource use

Zee starts **zero AI CLIs on launch**. It checks the agent you choose or send to, then reuses the account status in that window. Open Settings to recheck after an external login change. GitHub can sync separately for repositories with a GitHub origin. A supported npm installation of Codex uses the matching bundled native executable for account checks and turns. Unrecognized layouts keep the normal launcher. Claude runs with nonessential network traffic disabled unless you override `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`.

For short-lived OpenCode Eco servers, Zee requests a smaller heap growth target in Bun, uses up to three garbage collection markers and defers compilation of infrequently used code. There is no hard memory cap. The model, context, permissions, plugins and available tools stay the same. These runtime hints depend on the installed version and can be inherited by Bun programs that OpenCode launches. Set `ZEE_OPENCODE_STOCK=1` before starting Zee to skip them. Zee also skips these hints when you have custom `BUN_JSC_*` settings or choose Balanced or Performance.

Large replies spill to a temporary file before entering the local journal in UTF-8 chunks. The live text window is bounded. There are safety limits on individual CLI events (4 MiB) and total process output (64 MiB for streaming commands). Zee filters common provider and GitHub credential environment variables from unrelated child processes. This does not isolate shell configuration, filesystem credentials or provider tools.

A selected CLI can still consume substantial memory, even during a sign-in check. Zee runs one foreground turn at a time, streams its output and releases idle model processes by default. Runtime memory for each agent, its tools and any configured extensions depends on the installation and workload.

## Work on a change

- **Chat** starts a branch from local HEAD. Uncommitted changes in the source checkout stay there. Ctrl+Enter sends a turn. On macOS use Command for shortcuts. Stop cancels the current process group. Zee allows one active turn at a time to bound resource use.
- **Switch** by choosing a different agent in the composer. Before switching an existing conversation, Zee asks about sharing context with the next provider. Each fresh handoff gets the original request, up to 96 KiB of recent conversation (384 KiB with Extended), a separate 32 KiB budget for earlier user requests, pinned instructions, branch, base, current commit and a Git status excerpt. Interrupted agent output remains in the journal and is excluded from new prompts. Identical immediate retries are deduplicated. Switching to a signed-out agent keeps your current selection and draft. Full messages stay in the local JSONL journal. Older turns can fall outside the prompt. In that case the agent receives the journal path for optional lookup, subject to its permissions. Use **Pin notes** for long-running requirements. Provider-private state, reasoning and live tool calls do not transfer.
- **Code** opens one editable UTF-8 file up to 2 MiB, with line numbers, basic highlighting for smaller files, Find (Ctrl+F), Save (Ctrl+S) and external edit protection. The explorer lists up to 5,000 entries per directory. Symlinks are excluded.
- **Changes** shows tracked changes since branching and lists untracked paths. Inspect new files before **Commit all**, which stages all non-ignored changes. **Open pull request** pushes the chat branch and targets its original local base branch on GitHub. If creation fails after the push, you can open the PR on GitHub and retry in Zee. Zee links an existing open PR only when the repository, branches and pushed commit match. **Merge locally** requires a clean base checkout and a fast-forward.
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
git clone https://github.com/sundaram2021/zee.git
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

Set **ZEE_STRESS_SETTINGS=1** to add 150 Settings round trips to the desktop test. It checks memory growth after warm-up, open file descriptors, worker threads and child processes.

The Linux interaction tests need Xvfb, xauth, xdotool, xwininfo and Python 3. It uses disposable projects and controlled provider and GitHub commands. It verifies lazy startup, Codex profile selection and sign-in, theme and font changes, the command and file pickers, four agent handoffs with unsent drafts and an OpenCode permission prompt, edits, commits, 40 tab round trips, a real local fast-forward and worktree removal. The second desktop run creates a plain folder, saves a file, reviews the first commit, changes agent settings, refuses unsafe cleanup and tests clone cancellation and automatic opening with a local Git fixture. The screenshots above use a test repository and simulated account responses. The Linux sampler reports Zee and its process tree separately. CPU is measured against one core, with child CPU accounted for when each process exits. The 20 ms samples can miss short-lived processes, and summed resident memory can count shared pages twice.

Two live tests require explicit opt-in. Run them from the repository root.

~~~sh
cargo test --locked --bin zee live_github_read -- --ignored --nocapture
cargo test --locked --bin zee live_provider_handoff -- --ignored --nocapture
~~~

To test real OpenCode processes locally with a deterministic model, install OpenCode 2 on PATH and run `python3 scripts/opencode_check.py`. It starts a temporary loopback endpoint and isolates the CLI profile. It checks an actual tool write in a disposable worktree, verifies the editing activity and tests the native session across five turns, including a switch away and back. This check was exercised with OpenCode 2.6.6. It does not require a paid provider.

The GitHub test uses the signed-in gh CLI and reads the current repository. The main branch workflow also tests real foreground refresh against the public GitHub CLI inbox using a read-only job token. It also clones the public Zee repository in a temporary folder and checks that the desktop opened the completed checkout. Ordinary tests never publish issues, comments or PRs. The provider test requires all four agents configured, sends five short prompts in a disposable project and can incur charges. It verifies a unique value and pinned note after reloading a chat across Codex, Claude, Antigravity, OpenCode and Codex again. Account checks alone cannot confirm that an account can complete a turn.

The macOS and Windows jobs launch the release binary with a disposable project and check that it stays alive. These checks do not certify paid account access or live GitHub permissions. See the [Actions runs](https://github.com/sundaram2021/zee/actions) for native build status.

MIT licensed.
