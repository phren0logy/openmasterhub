# Session trees on the fork

The daemon advertises `session_sources_v2` alongside [v1](SESSION_SOURCES.md).
Each source selects one version at registration. A v1 lease accepts only
`replace_sessions` and rejects extra row fields. A v2 lease accepts only
`replace_session_tree`. Both versions may coexist on one connection.
Use the returned lease, never a lease from a previous connection.

```jsonl
{"id":1,"method":"register_session_source","params":{"version":2,"provider":"demo","instance":"desk","label":"Build"}}
{"id":2,"method":"replace_session_tree","params":{"lease":1,"revision":1,"sessions":[{"id":"root","project_id":"p","title":"Build","state":"running"},{"id":"child","parent_id":"root","project_id":"p","title":"Tests","state":"waiting","activity":"Needs input"}]}}
```

V2 adds optional `project_id` and `parent_id` strings up to 128 UTF-8 bytes
and `activity` up to 64. Omit absent fields. Blank and control-containing
strings are invalid. Use short labels derived from state. Keep prompts,
paths, tool arguments and activation URLs out of these fields.

Parents must be present in the same snapshot with the same project ID.
The registry rejects cycles, dangling parents, duplicate IDs and invalid
visits atomically. The previous revision and display bindings survive a
rejection. The limit remains 1,024 sessions and 1 MiB per line. Valid
replacements retire old bindings. Activations still go only to the owner
after the displayed image completes and the normal input guard elapses.

## Using a project on the hub

Choose **Agent session** in the editor and enter the provider, instance
and exact **Project ID**. Leave the project empty for all rows. Specify
provider and instance to disambiguate IDs shared by unrelated sources.

```toml
widget = { kind = "agent_session", provider = "demo", instance = "desk", project_id = "p", view = "all", slot = 1, navigate = true }
```

This example shows Tests. All uses parent-first ordering with siblings
ordered by ID. Child cards start with › and show depth for deeper nodes.
Activity replaces the status subtitle when present. Attention filters for
waiting rows even when their parents are running. Recent uses real visits
only. Each filter combination has its own dial offset.

The Linux T3 companion hashes the exact project ID with SHA-256 as lowercase
hex. For example, `printf %s 'p' | sha256sum` gives the ID for project p.
Use the [OpenCode option](../integrations/opencode/README.md) for children
from that provider. The standalone T3 CLI publisher still uses v1.

## Verify without hardware

```sh
cargo test --locked -p masterhub-sessions -p masterhubd
cargo build --locked -p masterhubd
npm ci --prefix integrations/t3 --ignore-scripts
MASTERHUBD_TEST_BIN=target/debug/masterhubd node --test integrations/t3/*.test.mjs integrations/opencode/*.test.js
```
