# T3 and native session sources

The Linux T3 Board projects its existing companion feed into
`masterhub_sessions::Session` rows for the version 1 session source contract.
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
  PRs, hierarchy, project, run and request metadata stay on the dedicated board.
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
