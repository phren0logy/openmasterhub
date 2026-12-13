# T3 and native session sources

[Issue 54](https://github.com/hoxton314/openmasterhub/issues/54) proposes an interface.
As of upstream v2.6.0 there is no registry to connect to. The
[maintainer's response](https://github.com/hoxton314/openmasterhub/issues/54#issuecomment-7410727623)
supports a native registry, shared Base attention and routing activation back to
the publisher. The published operations and fields are illustrative.

## Recommendation

Use a T3 adapter as a second source once the contract exists. Keep the local
companion responsible for discovery, T3 credentials and opening the selected
thread. Publish a small, read-only projection. Keep the detailed T3 board and
validated answer path available separately. A generic session key always opens
the session. It never submits a decision.

| Behaviour | What the proposal covers | What the T3 adapter still needs |
|---|---|---|
| Recent keys, browsing and attention | Leased sources, visits, native widgets, review state and urgency across providers | Actual visits from T3. The board uses update times for activity. A background update or an activation request does not establish a visit. |
| Opening the right thread | A connection-bound activation event and a binding to the last written image | Map the opaque ID to the exact T3 environment and thread, expire on disconnect, suppress input during a transfer and drop late events. Keep the local 180 ms guard until comparable handling is tested. |
| Projects and delegates | Project browsing and child summaries are goals | Stable project and parent IDs for filtering and drill-down. Distinguish forks, delegates and settled children. |
| Radar, Return and Catch up | Shared attention covers pending work | Distinguish blocked, failed, waiting and completed states. Keep run/request identity, acknowledgement, Away and restart history in the adapter. A full snapshot can miss transitions between polls. |
| PR board | No PR model specified | Keep cached checks, reviews, mergeability, deduplication and links in T3. |
| Dial notes | No progress contract specified | Optional short activity text, fraction and turn identity. Clear on stop, interruption, expiry or reconnect. Hold the separate set_status proposal until ownership is clear. |
| Questions | A pending form can attract attention and open its session | Keep MCP ask separate. Native T3 single-select answers need live request and option revalidation. Keep workflows, complex forms and permission decisions out of session activation. |

## Migration checks

1. Shadow the feed with presentation and activation disabled. Compare identities,
   grouping, offline state and attention against the local companion. Exclude
   credentials, transcript contents, question values and private navigation URLs.
2. Test two providers with the same session ID, two T3 environments, a stale
   revision, a reconnect with a new lease, reordered rows, identical images and
   a press during a write. An expired binding must never open the new occupant.
3. Enable one owner per control and one Base attention source. Avoid duplicate
   Claude/Codex entries from hooks and T3. Keep host permission prompts in the host.
4. Move basic keys first. Retain the dedicated T3 page until the richer views
   and the inbox have independent parity tests.

The Linux simulator test
`activation_survives_a_minimal_feed_but_tree_and_pr_views_need_more` compares
two synthetic snapshots with the same sessions. Dropping lineage and linked PRs
preserves ordinary activation and offline suppression but empties both specialised
views. This measures the information our board needs. It does not assume those
fields will be absent from the eventual upstream implementation.

Run `cargo test --locked -p masterhubd --test t3_sim` without hardware.
