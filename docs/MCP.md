# AI agents over MCP

`masterhubd mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server, so an
AI agent such as Claude can read your hub and change its config: create and edit profiles,
pages, keys, dial, knob, fader and roller actions and setups, switch setups and profiles, and
pin a profile. It is **off by default**.

## Turn it on

In the app: **Settings › AI agents › Run MCP server**. That saves `mcp = true` in the `[app]`
table of your config, which you can also write by hand:

```toml
[app]
mcp = true
```

While it is off, `masterhubd mcp` exits at once with an error the agent shows you, and a
server that is already running answers every tool call with that error. Turning it back off
takes effect on the next call.

## Connect an agent

The agent starts `masterhubd mcp` itself and talks to it over stdin and stdout. The service
(`masterhubd`) has to be running; the MCP server is a thin client of its local socket.

**Claude Code**, once, for every project:

```sh
claude mcp add --scope user openmasterhub -- masterhubd mcp
```

**Codex**, including local Codex sessions in T3 Code: register `masterhubd mcp` as
`openmasterhub` in your client's MCP settings. For the standalone CLI:

```sh
codex mcp add openmasterhub -- masterhubd mcp
```

To show Codex sessions on the existing `claude_session` keys and dial, add a command
group like this to each of `SessionStart`, `UserPromptSubmit`, `PreToolUse`,
`PermissionRequest`, `PostToolUse`, `Stop`, `Interrupt` and `SessionEnd` in the
`hooks` object in `~/.codex/hooks.json`. Append to existing arrays rather than replacing them.

```json
{
  "SessionStart": [
    { "hooks": [{ "type": "command", "command": "masterhubd codex-hook", "timeout": 2 }] }
  ]
}
```

Use the full executable path if needed. Review and trust the commands in Codex
(`/hooks`) before starting a fresh session. See [Codex hooks](https://developers.openai.com/codex/hooks/).
The service must also support Codex sessions. The hooks send status, working directory,
transcript path and short activity summaries (which can include shell command text) to
the local service, not prompts or transcript contents. They never approve a tool.
Without T3 discovery the display uses the project directory. Pressing a key can
focus the host window but does not select a particular T3 tab.

**T3 Code on Linux:** start the service with `masterhubd --t3` (not the MCP command).
Keep the OpenMasterHUB stdio MCP server enabled in T3. The service finds this user's
`masterhubd mcp` processes in `/proc` and reads their `T3CODE_THREAD_ID`. The
companion joins those IDs to one local T3 shell snapshot. Only pending
requests require extra `t3 thread show <id> --messages 0 --json` lookups.
The service needs `t3`, `timeout`, `curl` and `xdg-open` on PATH and the T3 desktop URL handler.

Use the existing `claude_session` widget and matching `session` key action. Each
connected thread shows its title and opens via `t3code://threads/<environment>/<thread>`.
Hooks provide immediate activity when available; otherwise status is polled, so changes
can take several seconds. A pending user request takes priority over background work
with the default urgent sort. Disconnecting removes the T3 entry; independent hook
sessions remain available. Removing `--t3` disables discovery and the attention inbox.

**T3 attention inbox**. With `--t3`, the inbox follows pending requests in
all projects on the local T3 server, even when a thread has no connected
session widget. It skips settled and snoozed threads when collecting native
requests. It also includes linked workflow questions. Human requests
(including approvals that need the desktop) come before proposed plans.
Within each group the oldest comes first. The dial caption shows a short
project name, age and remaining count, including this card. Age starts at
the request timestamp, or at first observation if unavailable. The caption
is a snapshot taken when the card opens. An unmatched project displays **T3**.

A new arrival waits until you finish the current card. A removed or replaced
request cancels its card, including any confirmation. For detailed questions
the hub opens the matching thread. Turn the dial to reopen it. The top row
shows up to five numbered choices in T3 order. Press a choice to review it,
then press **Send** on a different key to submit. **Cancel** or a dial press
leaves the request for the desktop and moves on. If any label exceeds 36
characters or contains control characters, the entire question stays on the
desktop. **Open T3** only navigates.

A direct OpenMasterHUB `ask` takes priority and opens its thread automatically
for long questions or labels. Short direct questions stay on the hub until you
turn the dial. The next queued question waits for the dial.

Native answers require one live, single-select question. The service rechecks
the thread, run, request and options before submitting the original value
to that request ID. Approvals, free text, multi-select and bundled questions
stay in T3. Workflow questions need a linked environment and thread.
The service checks `t3 workflow questions --json` every 15 seconds and rechecks
the question before signaling its run and wait name. Questions requiring a
reason or more than five options open for desktop input.

For native questions, the service uses T3's local protocol v2. It reads a bounded
thread snapshot, which can include conversation text, from the loopback server in
`$T3CODE_HOME/userdata/server-runtime.json` (default base `~/.t3`). It obtains
one-minute T3 sessions with orchestration read access, adding operate access only
after physical confirmation. Tokens stay in memory. A missing or incompatible API
leaves the question for T3. No keystrokes or chat messages are sent.

### T3 board

On Linux, start `masterhubd --t3` with a profile page named exactly `T3`.
Place it after the page you want Back to return to. Add a key with
`press = { page = "T3" }` on that preceding page. A dedicated single-page profile can instead
use `apps` to follow the editor. Back then returns to the previous profile.
The board temporarily replaces that
page's keys, dial and rollers. Live claims and module-specific layouts take
precedence. Other pages keep their ordinary bindings.

| Key row | From left to right |
| --- | --- |
| Top | Back, Radar, PRs, Catch up, Tree |
| Middle | Five entries in the current view. Press one to open its T3 thread. |
| Bottom | Return, Away / I'm back, All / Up, Prev, Next |

**Radar** starts in automatic mode. The middle row puts decisions first,
then failures and blockers, reviews, tests and other running work. It includes
PR alerts alongside threads. The small label on Radar shows the leading
activity. Running threads use words in the title as hints for tests and
reviews. The hints only affect presentation. A press opens the tracking
thread in T3 for context. It never approves, retries or merges anything.

Tap **Radar** while already on Radar to pin the standard threads-only view.
Tap again to resume automatic ordering. The pin lasts for the daemon session.
Switching views preserves the pin. Feed updates keep your project and selected
thread when available, and wait for key or dial release and a pause in turns.
Offline events disable navigation immediately.

The Radar dial counts working, waiting for input, finished and blocked threads.
Failures count as blocked. Turn the **left roller** to choose a project or
all projects. The **right roller** and **dial** browse entries. The dial shows
the highlighted entry. Press it to open the thread. From the summary, a
press highlights the first entry. Prev and Next move five at a time.

**Return** opens the highest priority unread event in the selected project.
Questions come first, followed by failures, requested changes, conflicts,
blocked work and successful outcomes. **Catch up** lists the latest unread
change per thread or PR, newest first. Opening an entry from the board
acknowledges it locally. **Away** starts a fresh catch-up period and clears
earlier unread flags. **I'm back** shows changes across all projects.
Resolved requests, closed PRs and settled threads leave the queue.

**PRs** counts open PRs linked to unsettled threads. Alerts come first.
**CI fail**, **Changes**, **Conflict** and **Review** indicate failing checks,
requested changes, a merge conflict and required review. The dial shows cached
checks, review and mergeability in that order. A question mark means unknown.
Ready* means the cached checks passed, review was approved and T3 reported a
clean merge on a non-draft PR.

**Comments** marks new feedback reported by an active T3 watch. A **+** beside
a failure, conflict or change request means it also has new feedback. The
first observation of a watch establishes a baseline. Later snapshots must
advance the watch’s remark timestamp with reported IDs or add IDs at the same
timestamp. If watch data is absent, ordinary PR activity never triggers this
indicator. Opening the item acknowledges it locally.

PRs with a recorded merge time in the past 24 hours appear last. They stay
out of open counts, alerts, Return and Catch up. Pressing a PR opens its
tracking thread in T3 Code. The board never merges or changes a PR.

**Tree** groups delegated work under its parents. Press a group to see its
children, then press the dial on the group summary to open the parent.
Use Up to climb one level. Recent settled children are visible for 24 hours
under active parents. Forks are independent.

The board follows the config font, status colours and base LED colour on
reload. After a row, Return or dial binding changes, the hub waits until
the image transfer completes and another 180 ms elapse before accepting an
activation. During an outage the last view remains visible with navigation
disabled for session links. Use Back to leave the board.

### T3 discovery and history

On Linux `--t3` starts a separate `masterhub-t3` process using the same
executable in `t3-companion` mode. The companion fetches a local protocol v2
shell snapshot with short-lived read access, then waits four seconds between
successful polls. It retries offline sources with a delay capped at 24 seconds.
The daemon restarts the process on EOF, invalid data or 38 seconds of silence.
Changes between polls can be missed. The inbox and explicit answer validation
remain in the daemon.

For development, `MASTERHUB_T3_SOURCE` can point to a trusted executable
taking no arguments. It writes newline-delimited JSON on stdout. Each line
is a complete version 1 frame, either `{"version":1,"snapshot":null}` while
offline or a snapshot with `board` and `threads` matching the Rust types in
`t3/companion.rs`. Only local thread links are accepted. This prototype has
no listening socket or agent registration API. Treat the stream as private.
It includes thread names and IDs. Tokens and shell message previews stay out
of the stream.

Under `$XDG_STATE_HOME/openmasterhub` (default `~/.local/state/openmasterhub`),
`t3-history.json` stores the read cursor and Away flag. Missing items keep
their read state for seven days. `t3-activity.json` holds fingerprints and
up to 512 transitions. Run `masterhubd t3-history` for the last 30 timestamps,
hashed IDs and states. Neither file contains titles, messages or links.

### Offline board simulator

Pass an optional config path to reuse its font, status colours and static
LED colours. The simulator decodes the same JPEGs sent to the displays.
The three strips below the displays represent base, knob and fader colours.
The simulator skips physical timing, lighting effects, focus and USB I/O.
It never opens a thread or submits an answer.

```sh
masterhubd t3-sim <<'EOF'
{"demo":12}
{"render":"radar.png"}
{"input":["roller",0,"away"]}
{"input":["dial",0,"cw"]}
{"render":"selection.png"}
{"question":{"text":"Which build?","choices":["Debug","Release"]}}
{"render":"question.png"}
{"input":["key",1,"down"]}
"offline"
{"render":"offline.png"}
EOF
```

Each input line produces one JSON result. Queue several questions to exercise
the top row and dial, or send `{"snapshot":...}` containing a synthetic v2
shell snapshot to replace the feed. A fresh demo or snapshot reconnects.
Use `cargo test --locked -p masterhubd --test t3_sim` for automated replay.

**Claude Desktop** (Settings › Developer › Edit Config, `claude_desktop_config.json`) and other
clients with an `mcpServers` file:

```json
{
  "mcpServers": {
    "openmasterhub": { "command": "masterhubd", "args": ["mcp"] }
  }
}
```

On Windows the installer does not put `masterhubd.exe` on `PATH`; use its full path in the
folder the app is installed in. Settings › AI agents shows both snippets with the right path
for your install, and a copy button.

The MCP server has not been tested on macOS.

Then ask, for example: *"Make an OBS profile: scene keys on the first row, mute the mic on the
dial press, and use it in my Stream setup."*

## Tools

Read:

| Tool | What it returns |
|---|---|
| `get_hub` | Connected modules (kind, socket, placement, firmware, needs replug; no serial numbers), live state (setup, profile, page, focused app, why, pin), capabilities, version |
| `list_profiles` | Every profile: apps, base, colour, pages and folders with their set keys, other controls, the setups that use it |
| `get_profile` | One profile exactly as stored |
| `get_controls` | Every control of a profile on one page after pinned keys and base profiles, with where each comes from |
| `list_setups` | The setups (or the implicit "Default") and the active one |
| `get_config` | The whole config as TOML, without the OBS password and Home Assistant token |
| `validate_config` | `{valid, error}` for a TOML text, without saving it |
| `list_open_apps` | Window classes of open windows, for a profile's `apps` |

Edit (each change is saved at once):

| Tool | What it does |
|---|---|
| `add_profile` | New profile with an empty page "Main", or a copy of another; optionally add it to setups |
| `update_profile` | Change apps, base, colour, description, game flag |
| `delete_profile` | Remove a profile and its name from setup lists and pinned-key exceptions |
| `add_page`, `delete_page` | Keypad pages and folders of a profile |
| `set_key` | A key's face (label, image, colours, widget) and press/release actions; `null` clears it |
| `set_dial`, `set_knob`, `set_fader`, `set_roller` | The other controls of a profile |
| `set_pinned_key` | A key on every page of every profile, with exceptions |
| `put_setup`, `delete_setup` | Add, replace or (with `merge`) update a setup; remove one |
| `put_config` | Replace the whole config (the structured tools are preferred); keeps the `[app]` table, and the OBS password and Home Assistant token when the text leaves them out |

`set_*` and `put_setup` replace the piece they name; with `merge: true` they lay the given
fields over the current ones and a `null` field removes it. Controls and actions use the same
shapes as the config file ([`examples/config.toml`](../examples/config.toml)), as JSON, e.g.
`{"label": "Mute", "press": {"keys": "ctrl+shift+m"}}`; the tool schemas list every field.

Live (change what the hub shows, not the config): `switch_setup`, `switch_profile`, `show_page`,
`pin_profile`, `release_pin`, and the two tools in [Agents on the hub](#agents-on-the-hub).

## Agents on the hub

Two tools let an agent use the hub while it works, not just configure it:

| Tool | What it does |
|---|---|
| `ask` | Shows a question on the dial and 1 to 5 answers on the top-row keys, in front of everything, and waits for a press. If the client shows MCP forms, the same question appears there too; the first answer wins. Pressing the dial means "I'll answer in the chat" |
| `set_status` | One short line on what the agent is doing ("Migrating 3 of 5 tables"), with optional progress, shown by a `claude_session` widget on the dial ([Claude Code](CLAUDE_CODE.md#a-session-on-the-dial)) |

In a Claude Code session, both find the session that started the MCP server (through its
parent processes and `~/.claude/sessions/`):

- While `ask` waits, the session counts as waiting for you: the Base flashes and its key turns
  to the attention colour, as for Claude's own questions. This needs the hooks in
  [Claude Code](CLAUDE_CODE.md#set-up), which set it back however the call ends. The dial
  shows the session's name above the question, which can be up to 300 characters.
- Hardware answers need a working keypad and dial. Both the prompt and the choice
  must finish displaying before a key can answer. The question consumes the release.
  When either module is missing or unplugged, a client form can still take the answer.
  If the form is also unavailable, the agent gets a request to ask in chat.
- Questions appear in the order the service receives them.
  Each question reserves the whole top row and blanks unused keys so a queued question
  cannot show answers beside the current ones. Releasing the claim in the app cancels
  the question.
- `set_status` needs the service to list the session, which it does within seconds of the
  session starting. The line is cleared when the agent's turn ends (reported by the hooks, or
  seen in the session file), so it never shows something stale.

T3 connections with discovered threads are matched automatically. Otherwise in Codex,
pass the shell's `CODEX_THREAD_ID` as `codex_thread_id` to `set_status` and
optionally to `ask` for the session name. This is not the T3 thread ID. The hooks
handle the attention light for `mcp__openmasterhub__ask` and permission requests,
and clear progress on stop or interrupt. Without a known session, `ask` still works
without a name and `set_status` returns an error.

## Safety

- **Same checks as the app.** Every edit runs the full check the app runs before saving
  (unknown key names, missing pages, folders, profiles, setups and audio groups, base cycles,
  holds over 3 s, …), and the service checks again before it writes the file. An agent cannot
  save a config the service would refuse or fail to start with; a refused edit changes nothing
  and the agent gets the reason.
- **App settings stay yours.** `put_config` keeps your `[app]` table, so an agent cannot turn
  the MCP server (or anything else in the app's settings) on or off.
- **No hardware mode.** No tool reaches anything that switches modules to hardware mode, and
  none flashes, claims or redraws modules directly.
- **No serial numbers.** `get_hub` leaves the modules' serial numbers out.
- **Shell commands.** An agent can bind `cmd` actions, which run a shell command when *you*
  press the key, turn the knob and so on. No tool runs an action by itself. Review what an agent
  set up, as you would a script it wrote: `get_profile` and the app's editor show every binding.
- Saving rewrites the file the same way the app does: comments in a hand-edited config are not
  kept. Back it up first (Settings › Config file › Back up now) if they matter.

## How it works

`masterhubd mcp` speaks JSON-RPC 2.0, one message per line (MCP's stdio transport, protocol
revisions 2024-11-05 to 2025-11-25). For every tool call it checks `[app] mcp`, then makes
requests to the running service over its local socket (`get_config`, `set_config`,
`set_setup`, `pin`, …; see `masterhub_core::ipc`), the same API the app uses. Edits load the
config, change one piece, check it, send it with `set_config`, and wait until the service has
applied it, so the next call sees the change. The process holds no state and opens no device,
so several agents can use it at once.

To try it without touching your own config, run a second service with its own socket, state
and config, and no modules:

```sh
mkdir -p /tmp/omh/run /tmp/omh/state && chmod 700 /tmp/omh/run
printf '[app]\nmcp = true\n' > /tmp/omh/config.toml
XDG_RUNTIME_DIR=/tmp/omh/run XDG_STATE_HOME=/tmp/omh/state masterhubd --no-modules --config /tmp/omh/config.toml &
XDG_RUNTIME_DIR=/tmp/omh/run masterhubd mcp   # then type JSON-RPC lines, or point an MCP inspector at it
```
