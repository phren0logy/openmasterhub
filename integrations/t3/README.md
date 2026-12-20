# T3 Code session source

Use a MasterHUB key or dial to browse one T3 Code project's threads and open
the matching thread on your desktop. Activation only opens a thread. It
cannot answer a question, approve a request or send a message.

## Run

You need Node 22+, a running T3 Code desktop with the `t3` CLI on PATH,
and a local OpenMasterHUB service with `session_sources_v1`. On Linux,
`xdg-open` must handle T3 Code links. macOS uses `open`. Windows named
pipes are not supported. Run from the repository root with your T3 project directory.

```sh
node integrations/t3/run.mjs /path/to/project
```

Select **Agent session** in the editor. Set provider to `t3` and choose
**All** or **Attention**. Enable navigation on an unbound control if you
want a press to open T3. For example, in a profile page key section:

```toml
widget = { kind = "agent_session", provider = "t3", view = "attention", slot = 0, navigate = true }
```

Run once per project. Copy the full ID printed after `T3 source instance`
into **Instance** to show only that project. The source label shows its
first six characters. The ID hashes the canonical directory, so symlinks
share an ID but distinct subdirectories can publish duplicate threads.
Ctrl+C disconnects the source and removes its rows.

## Privacy and scope

Default labels use a short hash. Add `--titles` to publish thread titles
to the daemon, displays and previews. Titles may contain prompt text.
The source calls `t3 thread list --project DIRECTORY --json` about every five
seconds. It keeps deep links local and publishes only hashed IDs, labels and
states. It skips settled and snoozed threads and caps the list at 1,024.
Only threads explicitly waiting for input request attention. The CLI does
not report observed visits, so **Recent** stays empty.

The adapter accepts only CLI links of the form
`https://app.t3.codes/threads/<environment>/<encoded-thread-id>` where the
last segment matches `encodeURIComponent(threadId)` exactly. It passes
`t3code://threads/<environment>/<encoded-thread-id>` to the desktop opener.
On Linux, check `xdg-mime query default x-scheme-handler/t3code` if a press
does nothing. A successful opener exit does not confirm navigation.

The source reconnects after a service or CLI failure. It logs the first
CLI failure until a poll succeeds, omitting private output. For an empty view,
check the CLI command above and the selected project. Use the same private
runtime directory as the daemon. The [registry contract](../../docs/SESSION_SOURCES.md)
describes the socket, revisions and activation rules.

## Test

```sh
node --test integrations/t3/*.test.mjs integrations/opencode/*.test.js
# Include isolated Linux daemon tests with no hardware.
MASTERHUBD_TEST_BIN=target/debug/masterhubd node --test integrations/t3/*.test.mjs integrations/opencode/*.test.js
```

The tests use synthetic threads and a simulated opener. No T3 login is required.

## Cross-machine dashboard

Run with Node 22+ from the repository root. This separate, read-only adapter
requires a **stdio MCP server** exposing `t3_environment_links` and
`t3_thread_list`. By default it launches `t3 mcp` on PATH. Check with
`--once` first.

```sh
node integrations/t3/machines.mjs --once
node integrations/t3/machines.mjs --terminal
node integrations/t3/machines.mjs
```

Some T3 builds (including the Nightly tested here) only offer `t3 mcp url`
and print help for `t3 mcp`. On those builds set `T3_MCP_LAUNCHER` to a
trusted executable that starts a compatible, already authorized local MCP
stdio bridge. It is invoked without arguments or a shell. The dashboard
does not open a URL or handle sign-in. Without a working transport it
shows unknown rows. A connected agent's tools alone do not provide a
standalone stdio launcher.

`--once` prints one table and exits with code 1 for unknown or stale data.
`--terminal` repeats without a daemon. The default repeats and publishes to
the local v1 socket independently of terminal output. There is a 15-second
deadline per refresh and a 10-second pause between refreshes. Ctrl+C stops
both and releases the source. Run one publisher per daemon.

Use **Agent session** with provider `t3-machines`, instance `linked` and view
**All** or **Attention**. For example, the first slot shows the local machine.

```toml
widget = { kind = "agent_session", provider = "t3-machines", instance = "linked", view = "all", slot = 0 }
```

Subsequent slots follow the sorted machine hashes and can shift when links
change. Compare the six-character prefix on the widget with the terminal.
There are no activation routes or recent visits.

* Every refresh discovers tools and lists local and reachable linked
  environments across projects. It pages through unsettled, unsnoozed
  threads excluding subagents. A successful discovery removes dropped links.
* Active counts preparing, queued, starting, running and waiting threads,
  plus any explicitly requesting input. Attention (widget `ask`) counts
  only `waitingForInput` set to true. A thread waiting on another thread
  does not by itself trigger attention.
* Offline means unreachable or expired. Unknown means no usable reading.
  Stale means a previously successful reading could not be refreshed.
  A `links unknown` row signals failed discovery. All three conditions
  clear counts and attention and use the widget's blocked state.
* The dashboard only prints and publishes generated labels, hashed machine
  identifiers, states and counts. List responses can include private metadata
  in memory. Child stderr and error details are discarded. No thread reads,
  replies, approvals or changes are requested.

Run `node --test integrations/t3/machines.test.mjs` for synthetic MCP,
failure, privacy and v1 socket tests.
