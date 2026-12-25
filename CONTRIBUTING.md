# Contributing to Zee

[README](README.md) · [User guide](docs/guide.md) · [Open issues](https://github.com/sundaram2021/zee/issues) · [Native desktop CI](https://github.com/sundaram2021/zee/actions/workflows/ci.yml)

For a bug report, include the smallest steps that reproduce it, what you expected, what happened and your OS. For an agent problem, add the CLI version, model, mode and any relevant power setting. Remove secrets, private paths and chat contents from logs and screenshots.

## Build from source

Install [Git](https://git-scm.com/downloads), [stable Rust](https://rustup.rs/), CMake 3.28 or newer and a C++ toolchain. Zee builds without a JavaScript toolchain. Individual agent CLIs can have their own requirements.

| Platform | Prerequisites |
| --- | --- |
| macOS, Apple silicon or Intel | Xcode command line tools and CMake |
| Windows x64 | Visual Studio Build Tools with **Desktop development with C++**, CMake and Rust MSVC |
| Debian, Ubuntu, Mint | `build-essential cmake libx11-dev libxext-dev libxinerama-dev libxcursor-dev libxft-dev libxfixes-dev libxrender-dev libfontconfig1-dev pkg-config libfreetype-dev` |
| Fedora | `gcc-c++ cmake make libX11-devel libXext-devel libXinerama-devel libXcursor-devel libXft-devel libXfixes-devel libXrender-devel fontconfig-devel pkgconf-pkg-config freetype-devel` |
| Arch | `base-devel cmake libx11 libxext libxinerama libxcursor libxft libxfixes libxrender fontconfig pkgconf freetype2` |

On Linux, use X11 or XWayland and a terminal emulator for interactive sign-in. Check `cmake --version` if your distribution ships an older release.

~~~sh
git clone https://github.com/sundaram2021/zee.git
cd zee
cargo build --release --locked
cargo run --release --locked
~~~

To open a project directly, run `cargo run --release --locked -- /path/to/project`.

### Package a build

After a release build, run `python3 scripts/package.py` on macOS or Linux, or `py -3 scripts/package.py` on Windows. The script creates native packages and SHA-256 checksums in `dist/`.

Windows gets a portable ZIP. macOS gets an ad hoc signed app ZIP. Linux packaging requires `dpkg-deb` and creates a tarball and a Debian package. Windows builds are unsigned and macOS builds are not notarized.

## Where to make a change

| Area | Start here |
| --- | --- |
| Desktop, editor and event loop | [src/ui](src/ui) |
| Git, worktrees and project files | [src/workspace.rs](src/workspace.rs) and [src/workspace](src/workspace) |
| Provider protocols and handoffs | [src/harness.rs](src/harness.rs) and [src/harness](src/harness) |
| Process supervision and resource limits | [src/process.rs](src/process.rs) and [OpenCode server lifecycle](src/process/lease.rs) |
| GitHub integration | [src/github.rs](src/github.rs) |
| Integration tests | [src/tests.rs](src/tests.rs), [tests](tests) and [scripts](scripts) |

Zee is one Rust application built with FLTK. Keep background tasks off the UI thread and return to it for widget updates. Validate the worktree and branch before a turn. An invalid checkout must fail safely. Keep prompts out of command lines, never log tokens and preserve user files and local history on failure. See [AGENTS.md](AGENTS.md) for repository conventions.

The [previous Tauri and Svelte implementation](https://github.com/sundaram2021/zee/tree/156bc2e2f97a2095e472f6c290bb591a04b54a7d) remains in Git history.

## Test a change

Run these checks from the repository root.

~~~sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
~~~

Use temporary repositories and controlled providers. Keep public issues, comments, labels and pull requests out of test runs.

### Desktop tests

The Linux tests use the release binary. Install Xvfb, xauth, xdotool, xwininfo, Git and Python 3. On Ubuntu the desktop test tools are available in `xvfb xauth xdotool x11-utils`.

~~~sh
xvfb-run -a -s "-screen 0 1600x1050x24" bash scripts/smoke.sh
~~~

The script covers startup, login profiles, four agent handoffs, draft continuity, live activity, permissions, file edits, commits, a local fast-forward and worktree removal. It also checks plain folders, the first commit, settings, unsafe cleanup, cancelling a clone and opening a completed clone. Set `ZEE_STRESS_SETTINGS=1` to add 150 Settings round trips and check memory growth, file descriptors, threads and children.

[The sampler](scripts/meter_linux.py) reports Zee and its process tree separately. It samples every 20 ms and measures CPU relative to one core. Short-lived children can fall between samples. Adding resident memory across processes can count shared pages twice. Compare like-for-like workloads, duration and build profiles. The macOS and Windows jobs launch the release build in a disposable project and check that it stays alive.

### Agent and GitHub checks

With a current Codex on PATH, compare the legacy execution path and the streaming app-server using a disposable profile and a one-second loopback Responses stream. The harness prints milliseconds to first text and completion. The check fails if the streamed reply arrives only at completion. The times exclude cloud inference and desktop painting.

~~~sh
python3 scripts/codex_check.py
~~~

With OpenCode 2 installed on PATH, run a real local server against a deterministic streaming model. The test isolates its CLI profile, checks a worktree write and follows the same session through five turns, a handoff and all three power modes. No paid provider is needed.

~~~sh
python3 scripts/opencode_check.py
~~~

Two other tests require explicit opt-in. The first reads the current GitHub repository through a signed-in `gh` CLI. CI also checks authenticated foreground refresh and clones Zee into a temporary folder on pushes to main.

~~~sh
cargo test --locked --bin zee live_github_read -- --ignored --nocapture
~~~

The next test uses **all four signed-in provider accounts and may incur charges**. It sends five prompts in a disposable repository. It checks a unique value and a pinned note across a reload and a round trip through all four agents.

~~~sh
cargo test --locked --bin zee live_provider_handoff -- --ignored --nocapture
~~~

## Performance notes

Zee runs a single foreground turn. A supported npm installation of Codex uses its bundled native executable. Other layouts keep their normal launcher. Codex starts an ephemeral app-server thread over private standard I/O, Claude session persistence is disabled, and Antigravity uses `--no-server`. Claude’s nonessential network traffic is disabled unless you override `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`.

For short-lived OpenCode Eco processes, Zee requests a smaller Bun heap growth target, uses up to three garbage collection markers and defers compilation of infrequently used code. There is no hard memory cap. These hints depend on the installed runtime and can be inherited by Bun programs launched by OpenCode. Set `ZEE_OPENCODE_STOCK=1` before launching Zee to skip them. Existing `BUN_JSC_*` overrides, Balanced and Performance also skip tuning.

Large replies spill to a temporary file before entering the local journal in UTF-8 chunks. The live text window is bounded. Streaming commands have a 64 MiB output limit and individual CLI events have a 4 MiB limit.

## Submit a pull request

Keep the change focused. Describe the problem and the fix, list the checks you ran and include a screenshot for a visible change. For a performance improvement, include a before-and-after measurement with the same workload.
