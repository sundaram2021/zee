# Using Zee

[Back to Zee](../README.md) · [Projects](#projects) · [Sign in](#connect-an-agent) · [Switch agents](#switch-agents) · [GitHub](#github) · [Settings](#settings) · [Shortcuts](#shortcuts) · [Recovery](#recovery)

## Walkthrough

[Download the 48-second video](https://github.com/sundaram2021/zee/raw/refs/heads/main/docs/zee.mp4) or follow the same task below. The recording uses the Linux desktop build, a simulated Codex CLI and OpenCode 2.6.6 connected to a scripted local model. File changes, tests, commits and the local merge are real.

| Time | In the video |
| --- | --- |
| 00:03 | Open the `word-counter` project and check the Codex login. |
| 00:07 | Ask why extra spaces break the word count. Zee creates a branch and a separate checkout for the chat. |
| 00:13 | Codex identifies the bug. Splitting on each space counts empty strings as words. |
| 00:16 | Type “Fix it and run the tests.” Choose OpenCode, approve the handoff and send the draft. |
| 00:22 | Expand the activity row. OpenCode reads and edits `counter.py`, then runs the checks in the chat worktree. |
| 00:28 | All three checks pass. The private OpenCode process exits in Eco mode. |
| 00:32 | Review the diff. The fix changes `text.split(" ")` to `text.split()` so repeated whitespace acts as one separator. |
| 00:35 | Commit the change and choose **Merge locally**. Zee fast-forwards `main` and removes the clean checkout. |
| 00:43 | The conversation remains available in **Archive**. |

## Projects

Open Zee or click the project name in the sidebar to change projects.

| Choose | When to use it |
| --- | --- |
| **New project** | Create a folder by entering its name and choosing its parent. |
| **Open folder** | Open an empty folder, an existing project or a Git repository root. |
| **Clone GitHub** | Enter `owner/repo`, a GitHub HTTPS URL or an SSH URL. Choose the parent folder. Zee opens the repository when the background clone finishes. |

Git projects open directly in Chat. Zee keeps the five most recent project paths locally. Click the project name to reopen one.

A plain folder opens in **Code**. Use **+ File** and **+ Folder** to start editing. Zee offers to initialize Git locally when you start a chat or review changes. Review the first commit carefully. Cancel and adjust `.gitignore` if needed. Zee excludes some common credential and build paths, but a filename cannot identify every secret. If you already have staged files in a repository with no commits, finish the first commit yourself and reopen it.

Cloning and chat worktrees require [Git](https://git-scm.com/downloads). A clone needs a new destination. Use **Cancel clone** to stop a transfer. For private repositories, configure Git credentials or run [gh auth setup-git](https://cli.github.com/manual/gh_auth_setup-git) after signing in. SSH needs a trusted host key and a working SSH agent. Keep tokens out of repository URLs.

### Launch from a terminal

If `zee` is on your PATH, use any one of these commands.

~~~sh
zee /path/to/project
zee --new "My app" /path/to/projects
zee --clone owner/repo /path/to/projects
~~~

## Connect an agent

Choose **Sign in with Google** for Antigravity. For an installed agent, choose it in New chat, then **Check sign-in**, or use **Check** in **Settings**. A check never changes your agent. A failed check can be retried without sending. If you edit a message while Send checks the account, review and send it again. Choose **Connect** if you need to sign in, then **Check** again. **Install** opens the setup page. If your desktop cannot find a CLI, launch Zee from a terminal where the command works.

| Agent or service | Command | Manual sign-in |
| --- | --- | --- |
| [OpenAI Codex](https://developers.openai.com/codex/cli/) | `codex` | `codex login` |
| [Claude Code](https://code.claude.com/docs/en/setup) | `claude` | `claude auth login` |
| [Google Antigravity](https://antigravity.google/docs/ide/extensions/acp/) | Managed by Zee or existing `agy` | **Sign in with Google** |
| [OpenCode 2](https://opencode.ai/docs/) | `opencode` | `opencode auth login --standalone` |
| [GitHub](https://cli.github.com/) | `gh` | `gh auth login --hostname github.com --web` |

Use current CLI versions with JSON streaming support. Your provider controls credentials, billing, model availability and permissions. A successful account check cannot guarantee quota or access to a particular model. GitHub is optional for local work.

### Sign in with Google

Select **Sign in with Google** beside Antigravity. On the first connection, Zee asks before downloading Google’s official runtime. It verifies the [pinned SHA-256 checksum](../src/harness/google.rs), then requests Google’s browser sign-in over the Agent Client Protocol. Complete the browser flow and return to Zee. **Cancel** stops the attempt. After sign-in, select Antigravity to use it.

You do not need to install a CLI or enter a Google password in Zee. Google’s executable runs locally and manages its own credentials. Zee stores the runtime under its data directory. The download needs `curl` and, on Linux and macOS, `tar`. If you already have a signed-in `agy`, use **Check** to reuse it.

### Codex streaming

Zee starts [Codex app-server](https://developers.openai.com/codex/app-server/) over local standard input and output for one turn, displays text as it arrives and releases the process after the turn. This keeps the selected model, effort and workspace permissions. If a CLI version cannot start app-server, upgrade Codex or launch Zee with `ZEE_CODEX_EXEC=1` for the older execution path. Failed turns never automatically run twice.

### Read-only Codex home

If `CODEX_HOME` or the default `~/.codex` is read-only, Zee gives Codex a writable profile inside Zee’s data directory. Open **Settings**, click **Check** beside Codex and complete **Connect**. Check again after signing in. Without a terminal launcher, set `CODEX_HOME` to the path shown in Settings and run `codex login` yourself.

Sign-in, status, logs and turns use that same profile. Zee leaves your original credentials, configuration and project trust settings in place. Review the new profile before using it. Sandbox and worktree permissions still apply.

## Switch agents

Open the agent menu below the draft and search by name, connection state or remembered model. Switching in Chat is local: review what will be shared, then confirm or cancel. Nothing is sent until you send a message. Zee checks an unverified account on send and keeps the draft if setup is needed.

Use **Model** beside the agent menu or **Choose model** in Commands. Type to filter, then press Enter. Each agent remembers its own choice across chats. Choose the provider default, a recent ID or a custom ID (`provider/model` for OpenCode).

Zee checks local files only when you open the picker. Suggestions come from the active Codex profile’s visible cached models, Claude settings and aliases, or OpenCode user and project `opencode.json` files. Local lists may be stale and don’t confirm account access. If a list is missing or unreadable, or for Antigravity, use the default or enter an ID supported by your CLI.

The new agent works in the same checkout. A fresh handoff includes the original request, recent conversation, earlier user requests, pinned instructions, branch, base commit, current commit and a Git status excerpt. Use **Pin notes** for constraints that should survive a long chat.

| Data | What the next agent receives |
| --- | --- |
| Recent messages | Up to 96 KiB with Standard history, or 384 KiB with Extended. Long replies retain their most recent text. |
| Earlier user requests | A separate 32 KiB budget. If older messages fall outside the prompt, the agent receives the local journal path for optional lookup with its own permissions. |
| Interrupted output | Saved in the local journal and excluded from handoff prompts. Immediate duplicate retries are filtered. |
| Private provider state | Hidden reasoning, live tool calls and provider-private session state stay with that provider. |

### Follow a turn

**Thinking** appears beside the agent only when it reports a reasoning phase. While the agent works, the same control shows its current action and elapsed time. Click it to see up to seven recent phases. Repeated actions are grouped. Zee shows action categories, not private reasoning, command lines or tool output. A tool call records an attempt, not a successful result. Expand or collapse the activity with **Enter** when the transcript is focused. Your choice stays in place when the reply finishes.

Scroll up to pause following a stream. **Jump to latest** or **End** resumes following. **Stop** cancels the running reply, not the next draft. Check **Changes** after stopping: the agent may already have edited files. **Retry…** asks before repeating an interrupted request with current settings and never overwrites a different draft.

While a reply runs, you can draft for another agent and choose a recent or custom model. Access stays locked. Nothing queues automatically: press **Send** and review the handoff before sharing the draft.

### Read usage

Click the numbers below an answer (or press **U** with the transcript focused for the latest measurement) to see the reported context window, token counts and selected model when available. Context is occupancy, not the cost of the turn. Codex reports the last model call, not cumulative billing totals. Claude context includes cached input from the most recent assistant call; input and output counts come from the turn result. Missing measurements are omitted, not zero. Saved measurements survive restart and stay out of handoff prompts.

The bottom bar follows the **draft agent**. Select its limits to see reported account windows and reset times. Percentages mean **used**, not remaining. This is a session snapshot, not a live balance. **Limits unavailable** means no usable account signal. Account limits and activity are not restored.

![Expanded activity for a scripted Codex reply](activity.png)

### Agent access

Choose **Access** beside **Model** or in **Settings → Agents**. This choice applies across chats and agents. Switching agents does not change it. **Full Access** asks for confirmation on every send, including retries. Cancel keeps your draft. Restarting with Full Access, upgrading from any Plan profile or loading damaged settings selects **Restricted**. New installations start on **Default**.

Zee adds a short instruction to every turn and separately sets native controls:

| Mode | What Zee asks the agent to do |
| --- | --- |
| Restricted | Inspect and explain. Propose changes without editing, running mutating commands or requesting more access. |
| Default | Make focused changes, run relevant checks and report blocked steps. |
| Full Access | Use permitted tools to complete and verify this request. Respect approvals and stop before destructive or external actions. |

| Agent | Restricted | Default | Full Access |
| --- | --- | --- | --- |
| [Codex](https://developers.openai.com/codex/app-server/) | Read-only sandbox. App-server must confirm it. | Workspace writes, no escalation. | Same sandbox, plus individual command approval requests. Only accept a command if you trust it outside the sandbox. Not available with `ZEE_CODEX_EXEC`. |
| [Claude Code](https://code.claude.com/docs/en/cli-reference) | Plan mode with Read, Glob and Grep built-ins and MCP tools denied. | Native default permission checks instead of automatic edits. | [acceptEdits](https://code.claude.com/docs/en/permission-modes) permits edits and common filesystem commands without prompting. |
| [Antigravity](https://antigravity.google/docs/cli/modes/) | Unavailable: the CLI adds a planning instruction, not an enforceable read-only policy. Switch agents to inspect. | Configured CLI mode, which may already allow edits and commands. | Explicit accept-edits mode. [Command rules](https://antigravity.google/docs/permissions/) still apply. |
| [OpenCode 2](https://opencode.ai/docs/permissions/) | Plan agent plus verified [session denials](https://opencode.ai/docs/server/) for edits, shell, code execution, subagents, skills, web tools and underscore-named actions including MCP. | Build agent. Zee rejects extra permission requests. | Build with one-time approval dialogs for extra permissions. |

**Full Access is not a policy bypass.** There is no blanket approval. Headless CLIs may refuse interactive steps. OpenCode Build can already access paths outside the checkout under its own defaults. Restricted limits native tools, not all local processes, hooks or third-party plugins. It does not prevent the agent from receiving chat history or sending project data to its provider. Review your CLI configuration and only use trusted projects.

### OpenCode 2

**Connect** opens the provider picker in a terminal using the installed executable. Choose an integration, finish signing in, then return to Zee. Use **Check** if the account status hasn’t refreshed. Zee checks for a saved integration separately from the CLI installation. A locally configured model can work without a saved login.

Zee searches PATH and common user install folders, including `~/.opencode/bin`, npm, pnpm, Bun, Scoop and WinGet. On Windows, restart Zee if you just installed OpenCode. If Zee reports OpenCode 1, you can still sign in, but the native chat API needs OpenCode 2.

In **Settings → Agents → OpenCode**, keep the default or enter a `provider/model` and a supported effort variant. Changing [access](#agent-access) releases the warm server and prevents reusing a session from a different mode.

| Power setting | When the private server closes |
| --- | --- |
| **Eco** (default) | After every reply. The next request starts a new process and resumes the saved session. |
| **Balanced** | After 30 seconds without another turn. |
| **Performance** | When you switch agents, chats or projects, finish the chat or quit Zee. |

Zee starts the installed binary on demand using the [native v2 API](https://opencode.ai/docs/build/api/). The server listens on an ephemeral IPv4 loopback port with a fresh credential. The client disables proxies and redirects and closes the control pipe to shut down. Stop, failed requests and power changes also release the private server. Independently started services are unaffected.

Each chat has its own OpenCode session ID and journal offset. On return, Zee checks the session and checkout, then supplies intervening messages, pinned notes and Git status. A missing session, failed turn or change of model, effort or mode starts a fresh session from bounded history.

Interactive forms require a new prompt. OpenCode maintains its own history and may keep [file snapshots](https://opencode.ai/docs/snapshots/) after worktree removal.

## Edit and review

- **Chat** starts a branch from local `HEAD`. Commit any source changes the agent needs first. Uncommitted work in your original checkout stays there.
- **Code** opens one editable UTF-8 file up to 2 MiB. It supports line numbers, basic highlighting for smaller files, Find, Save and checks for external edits. The explorer lists up to 5,000 entries per directory and skips symlinks.
- **Changes** shows the tracked diff since branching and lists new paths. Inspect new files before **Commit all**, which stages all non-ignored changes.
- **Merge locally** requires a clean base checkout and a fast-forward. Successful merges archive the chat and remove its clean worktree.

## GitHub

Install [GitHub CLI](https://cli.github.com/) and sign in to `github.com`. Open a repository with a GitHub `origin` and check GitHub in **Settings**. Git also needs working credentials to push.

**GitHub** lists the 60 most recently updated open issues and pull requests. Read descriptions and the latest page of comments, create issues, post comments, add labels or squash merge a PR. Zee uses the displayed PR head for a merge. Repository permissions and branch protections still apply.

**Changes → Open pull request** pushes the chat branch and targets its original local base branch on GitHub. If creation fails after a push, open the PR on GitHub and retry in Zee. Zee links an existing open PR only if the repository, branches and pushed commit match.

Refresh runs after writes, on request and about every 12–16 seconds in the foreground. Unfocused windows refresh less often. Errors increase the interval. You can disable periodic refresh under **Settings → Editor**.

## Settings

**General** covers appearance and accounts. **System** follows the desktop at startup and when Zee regains focus. Choose **Light** or **Dark** for a fixed theme. Linux checks GTK, the desktop portal, KDE or GNOME preferences and falls back to Light.

**Editor** controls line numbers, word wrap, restoring the last project and periodic GitHub refresh. Font size ranges from 12 to 22. Settings persist in `settings.json`.

<details>
<summary>Appearance and accounts</summary>

![Appearance and account settings in the Linux demo project](settings.png)

</details>

### Agent profiles

Choose a profile under **Settings → Agents**. Changes apply on the next request. **Reset agent** restores the defaults for one profile.

| Setting | Effect |
| --- | --- |
| Model | Choose a CLI-supported ID or alias, or select Provider default to reset. |
| Reasoning effort | Higher settings can take longer and consume more quota. Zee reports unsupported options and never silently changes providers. |
| Access | [Restricted, Default or Full Access](#agent-access). Shared across profiles and unaffected by Reset agent. |
| Shared history | Standard or Extended sets the [handoff budget](#switch-agents). The model’s own limits still apply. |
| Run time | One hour, four hours or Until stopped. |

Consult [Codex configuration](https://developers.openai.com/codex/config-reference/), [Claude Code CLI](https://code.claude.com/docs/en/cli-reference), [Antigravity CLI](https://antigravity.google/docs/cli/reference/) or [OpenCode](https://opencode.ai/docs/) for provider-specific options.

![Agent settings](agents.png)

### Worktree cleanup

**Finish** archives a clean chat and removes its checkout. Git branches and messages remain available. An agent replying does not finish the chat. For linked pull requests, background sync checks the repository, branch, base and exact merged head before automatic cleanup.

In **Settings → Worktrees**, use **Copy path** to locate a checkout and **Refresh** to find leftovers after an interruption. **Remove** confirms the request and checks the directory and branch. Locked worktrees, modifications, ignored or untracked files, hidden index changes and unsaved edits can block cleanup. Save, commit or move needed work first.

![Worktree manager](worktrees.png)

## Shortcuts

Use Command in place of Ctrl on macOS.

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` | Search commands, including agent switches |
| `Ctrl+J` | Find active and archived chats by title, agent or short ID |
| `Ctrl+P` | Find a file in the current checkout |
| `Ctrl+1` through `Ctrl+4` | Chat, Code, Changes or GitHub |
| `Ctrl+,` | Toggle Settings |
| `Ctrl+N` | New chat |
| `Ctrl+Shift+A` | Choose the draft agent |
| `Ctrl+.` | Stop the current reply |
| `Ctrl+Enter` | Send |
| `Ctrl+F` / `Ctrl+S` | Find in file / save |

The file picker searches tracked and non-ignored untracked paths on demand. In plain folders it skips common build and credential names. Type parts of a path in any order, use the arrows and press Enter. It shows up to 80 matches and drops its file list on close. Above 50,000 paths or 8 MiB of path data, use the directory browser.

## Privacy and local data

Zee has no built-in telemetry. The selected agent can read files, run commands and send data to its provider. Check the CLI configuration, plugins, permissions and project trust settings before starting. Worktrees separate checkouts. They provide no security sandbox.

Review [agent access](#agent-access) before sending a request. Zee filters common provider and GitHub credential variables from unrelated children. Shell profiles, credentials on disk and provider tools remain accessible according to OS permissions.

Plain-text messages, metadata and linked checkouts live under `zee-native` in your local data directory. Protect this directory and its backups.

Reopening a project returns to its last active chat. PR titles and descriptions are saved locally in plain text per chat when you leave each field, even on Cancel. Cancel does not publish. Resume the draft in Changes; Zee removes it after saving the PR link.

| Platform | Default location |
| --- | --- |
| Linux | `~/.local/share/zee-native` |
| macOS | `~/Library/Application Support/zee-native` |
| Windows | `%LOCALAPPDATA%\zee-native` |

Set `ZEE_DATA` outside your repository to override the location. Each data directory supports one instance. Zee leaves the older `~/.zee` directory alone and does not import legacy OpenCode sessions.

### Recovery

If a checkout moves or its branch changes, Zee refuses to run an agent there. Inspect the retained branches and worktrees from the original repository before removing any data.

~~~sh
git worktree list
git branch --list 'zee/*'
~~~

Recover any needed work from the branch first. For development and performance details, see [Contributing](../CONTRIBUTING.md).
