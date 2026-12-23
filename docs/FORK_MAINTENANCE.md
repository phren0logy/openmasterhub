# Checking the fork against upstream

Run from the repository root with Bash, Git 2.38 or newer and a configured
`upstream` remote. Check the fetch URL with `git remote get-url upstream`.
The remote must be readable without a Git password prompt.

```sh
tools/check-upstream                      # current committed HEAD
tools/check-upstream --base main          # local main, even on a feature branch
tools/check-upstream --base HEAD --full   # also validate a clean merge
```

Each run fetches the selected local commit and the remote's live
`refs/heads/main` into a fresh repository under `/tmp`. It prints both commit
IDs, the count and subjects of upstream commits missing from the base, and
the result of Git's three-way merge. A conflict report includes affected
paths. The list repeats until the base contains those commits. There is no
last-run marker. Local remote-tracking refs, including `upstream/main`, stay
unchanged. Use a complete clone so Git can find the common history.

The report uses `git merge-tree --write-tree`. It ignores staged, unstaged
and untracked changes. It creates no linked worktree, merge commit or stash,
and never pushes. Exit zero means all requested steps passed. A merge
conflict prints `Merge conflicts detected` and exits 2 before validation.
Other failures are nonzero and may propagate a tool's own exit code.
Scratch files are removed on exit. A hard kill can leave an
`/tmp/openmasterhub-check.*` directory behind.

## Optional validation on Linux

Review the reported changes before running `--full`. It fetches again, so
the upstream tip can move between runs. It materializes the merged tree
even when there are no incoming commits. In `app/` it runs `npm ci`,
`npm run check`, `npm test` and `npm run build` in order. Tauri embeds
that build. From the workspace root it then runs

```sh
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Validation stops on the first failure. Install Bubblewrap, Node/npm, Rust
with Clippy and the Linux CI build dependencies in
[`ci.yml`](../.github/workflows/ci.yml). Allow enough executable space in
`/tmp` for a cold build and dependency downloads. Use absolute PATH entries
with standalone tools available to a fresh home directory. For Arch system
packages, try `PATH=/usr/bin:/bin tools/check-upstream --full` if your usual
PATH uses home-dependent tool shims.

Bubblewrap gives the checks a private minimal `/dev`, hides host `/sys`
and `/run` (except DNS resolver configuration), and makes the host filesystem
read-only outside scratch. It clears the session environment and uses a
temporary home. There is no fallback to unsandboxed checks. No device probes,
daemon launches, deployments or hardware commands are part of this workflow.
**Only validate trusted code.** Build scripts and tests can still read
user-accessible files and use the network.

## Optional daily user timer

Installation is manual. The service only reports changes. By default it
checks the committed `feat/adaptive-board` branch. To follow another branch,
change the base argument (e.g. `--base main`) to the installed service's `ExecStart`. Adjust
both paths if the repository is outside `~/github/openmasterhub`. The
service uses SSH batch mode, so SSH remotes need a known host and
credentials available to the user manager.

```sh
mkdir -p ~/.config/systemd/user
cp tools/systemd/openmasterhub-upstream.{service,timer} ~/.config/systemd/user/
# Review the copied service and edit paths or base here.
systemctl --user daemon-reload
systemctl --user enable --now openmasterhub-upstream.timer
systemctl --user list-timers openmasterhub-upstream.timer
journalctl --user -u openmasterhub-upstream.service -n 100
```

The timer runs daily with up to 30 minutes of jitter and catches up missed
runs when activated. Start a report immediately with
`systemctl --user start openmasterhub-upstream.service`. A conflict or
fetch error marks that run failed. Inspect the journal for details.
Stop scheduling with `systemctl --user disable --now openmasterhub-upstream.timer`.

## Testing the checker

Run `tools/test-check-upstream` on Linux with Bubblewrap. It creates disposable
local Git repositories, restricts Git transport to local files, and substitutes
recording stubs for npm and Cargo. It exercises clean and conflicting merges,
base selection, failure propagation, cleanup and checkout preservation.

## Fork inventory at upstream 2.11.0

Compare trees with `git diff upstream/main HEAD` after fetching. Upstream
squashes PRs, so commit subjects alone overstate the remaining work.

- Upstream now owns the mute colour, theme reload, idle blanking, session
  registry and widgets, OpenCode and standalone T3 sources, MCP questions,
  status updates, controller reconnect tests and media outlines.
  Keep testing them together with the fork extensions.
- Upstream supplies the [Linux simulator](HARDWARE_SIMULATOR.md), RGB
  fixtures and [seeded chaos tests](CHAOS_TESTS.md).
- Use the upstream [Codex publisher](../integrations/codex/README.md) for
  registry v1 `agent_session` widgets. The fork's [native Codex hook](MCP.md#connect-an-agent)
  feeds `claude_session` keys and the dial and supports thread-specific MCP
  routing. Enabling both can surface the same session in both views.
- Upstream also owns the v2 session tree registry (#125) and the project filter
  (#126). The app's Project ID field uses `session_project_filter`.
- The fork also adds the [session tree notes](SESSION_TREES.md), the Linux T3 board,
  inbox and companion, a T3 outage regression test and this merge checker.
  See [T3 source selection](T3_SESSION_SOURCES.md#choosing-a-t3-source).
- Linux USB recovery shipped upstream in 2.8.0 via [#104](https://github.com/hoxton314/openmasterhub/pull/104).
  Keep the service's `MASTERHUB_USB_RECOVERY=1` override on affected machines.
  No fork patch is needed for recovery.
- Use the merged media outline implementation from #107. The earlier
  `feat/outline-text-over-art` prototype is superseded.
  Leave `outline_color` out of installed configs that reject it.

Run `cargo test --locked -p masterhubd controller::reliability` on Linux.
The simulated desk advances the idle timer by an hour per cycle and sends
key and dial reports through the controller. It disconnects both workers,
checks that replacement displays stay dark, then verifies brightness,
wake suppression and the next deliberate action. It does not exercise
kernel USB resets, firmware or physical screens.
