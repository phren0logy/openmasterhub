# T3 and native session sources

The Linux T3 Board projects its existing companion feed into
`TreeSession` rows for the [version 2 contract](SESSION_TREES.md).
This is an in-process adapter. It adds no listener, polling loop or credentials.

## Snapshot and routing

* `Board::source()` returns an environment instance and a complete replacement
  snapshot. An online empty feed retains its environment and clears the rows.
  Offline boards return `None` even while the dedicated page shows its last view.
  Links must match their thread IDs and agree on one validated environment.
  Older frames can supply the environment through their links alone.
* Use provider `t3` and scope each session ID to its instance. On environment
  change or disconnect, retire the old lease. Check the live lease and revision
  before calling `Board::source_link(id)`. It resolves only a current published
  thread, using its original validated link. An ID alone can recur in another
  environment. Activation only opens a thread.
* The snapshot takes up to 1,024 distinct unsettled threads in Radar priority
  order across all projects, independent of the selected page, filter or cursor.
  Each row includes a hashed project ID and a state-derived activity label.
  Only subagent links inside this project and snapshot qualify. Missing
  parents become roots and the adapter breaks cycles before publication.
  PRs, run metadata and request details stay on the dedicated board.
* Native IDs up to 128 bytes pass through. Longer valid IDs use `~` followed by
  their SHA-256 digest. The prefix cannot start a T3 ID. Titles are single-line,
  capped at 256 UTF-8 bytes, and fall back to `T3 Code` if blank or containing
  `://`. Treat display titles as user content.
* A background wait counts as running, and
  a dependency wait counts as blocked. Only human input maps to waiting.
* Send an empty visits list. T3 supplies no verified visit timestamps here.
  Updates, presses, and history acknowledgements cannot establish recency.
  Navigation links, request bodies, choices,
  transcripts, PR details, and Away history stay outside the registry.
  The dedicated board and inbox retain their own controls and answer validation.

The Board source tests exercise registration and replacement against the real
registry, including privacy, malformed links, cycles, and snapshot limits.

## Catch up on the T3 page

Press **Catch up** to open the newest unread item in T3 Code. PR items open the
thread tracking the PR. **Prev** and **Next** move one item at a time in this view.
Turn the dial or the right roller to browse, then pause for 300 ms to open the
selected thread. Scrolling keeps items unread on the hub. Press the dial or a
middle-row key to open and acknowledge an item. **Radar** leaves this view.
An empty list, an offline feed and background updates never open a thread.

## Using the widgets

With the companion running, choose **Agent session** and enter `t3` as provider.
Use **All** or **Attention**. Recent stays empty until the companion can verify visits.
Enable navigation on an unbound key outside the dedicated T3 page. The daemon registers
the board in process, ignores unchanged snapshots and drops the lease on disconnect
or an environment change. Existing profiles and hook bindings are unchanged.

The Linux simulator test
`activation_survives_a_minimal_feed_but_tree_and_pr_views_need_more` compares
two synthetic snapshots with the same sessions. Dropping lineage and linked PRs
preserves ordinary activation and offline suppression but empties both specialised
views. This measures the information our board needs. It does not assume those
fields will be absent from the eventual upstream implementation.

Run `cargo test --locked -p masterhubd --test t3_sim` without hardware.

## Choosing a T3 source

[PR #103](https://github.com/hoxton314/openmasterhub/pull/103) adds a
standalone CLI adapter. Choose one publisher for each set of threads.
The registry scopes identity by source, so it cannot deduplicate the same
thread from these two publishers.

| Requirement | Standalone adapter | Fork board |
| --- | --- | --- |
| Scope | One canonical project directory per process | All projects in one companion environment |
| Instance filter | Hash printed on startup | Environment ID |
| Session identity | Hash of environment and thread ID | Native or compact thread ID |
| Titles | Hashed labels unless opted in | Sanitised display titles |
| Attention and opening a thread | Yes | Yes |
| Radar, PRs, hierarchy, Catch up and answering questions | No | Dedicated board and inbox |
| Verified visits for Recent | No | No |

For a widget-only machine, use the upstream daemon and CLI adapter.
The in-process publisher and companion are then unnecessary.
For the full board, keep the companion and its existing publisher. Do not
start a second CLI poller for those projects. The registry carries no
request choices, PR snapshots or acknowledgement history. An open
request alone cannot prove the user visited a thread.

To migrate a widget, stop its old publisher first, wait for its rows to
clear, start the new source and replace the Instance filter. Test All,
Attention and one navigation before retiring the old setup. Reverse the
steps to roll back. No profile or service change is made by the comparison.

### Reproduce the comparison

Build the fork daemon on Linux. The comparison uses the merged adapter in
this checkout by default.

```sh
cargo build --locked -p masterhubd
node tools/compare-t3.mjs
```

The simulator accepts a JSON line containing `"sessions"` to inspect its
current registry projection. Offline returns a null source. The comparison
runs both projections on 35 synthetic cases. Both hide 14 snoozed or settled
threads. Of 21 visible rows, 20 states match. For a failed thread also
flagged as blocked, the board prioritises failure and the adapter prioritises
the dependency flag. This fixture exercises conflicting input, without
assuming the CLI ever emits that combination. It does not test desktop focus.
