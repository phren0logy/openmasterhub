# Local hardware simulator prototype

On Linux, run these commands from the repository root. The first runs controller tests. The second runs only the explicit replay entry point. Cargo runs tests from the crate directory, so use an absolute scenario path.

```sh
cargo test --locked -p masterhubd --bin masterhubd controller::

MASTERHUB_SCENARIO="$PWD/examples/simulator/reconnect.json" \
  cargo test --locked -p masterhubd --bin masterhubd \
  controller::simulator::run_script -- --ignored --exact --nocapture
```

Each stdout line beginning with `{` is a JSON record for one step. For a compact view, save stdout to a file and run `grep '^{' trace.log | jq '{ms,step,inputs,pending,page}'`. Set `MASTERHUB_INCLUDE_JPEG=1` alongside the scenario variable to include base64 JPEGs in image commands. To extract the first frame from that trace, run

```sh
grep '^{' trace.log | jq -r '.commands[] | .jpeg // empty' | head -n 1 | base64 --decode > first.jpg
```

## Scenarios

A script is a JSON array executed in order. A fresh controller starts on page 0 with no devices. The fixed profile has two pages. Releasing key 0, releasing the dial or turning it either direction advances one page. Holding key 1 on page 0 for 500 ms advances once. Idle sleep starts after one minute.

| Step | Effect |
| --- | --- |
| `{"connect":"keys"}`, `{"disconnect":"dial"}` | Attach or detach one synthetic worker. Either operation accepts keys or dial. Reconnect reuses the serial with a new command channel. |
| `{"keys":{"down":[0,1]}}` | Full pressed set, indices 0–14. Send an empty array to release all. |
| `{"button":{"pressed":true}}`, `{"turn":{"clockwise":false}}` | Dial button edge or one detent. Keys and button accept optional `age_ms` inside the object for reports captured earlier and delivered now. |
| `{"wait":180}` | Advance virtual milliseconds and run one controller timer pass. Use separate waits for separate deadlines. |
| `{"sleep":true}` | Simulate monitor sleep. A wake request appears in the trace. Send false to restore the monitor. |
| `{"claim":10}`, `{"release":10}` | Acquire or release key 5 and the dial. Use a fresh number per claim. |
| `{"frame":{"claim":10,"source_key":1}}` | Copy a currently displayed key image to the claim's key 5. A released claim can send a late frame. |
| `{"question":7}` | Exercise the existing reliability fixture's guarded question on key 5 and the dial. Both screens must be lit. |
| `{"complete":2}` | Complete a tracked write at the current virtual time, even after disconnect or release. Omit to leave it pending. |

[Reconnect](../examples/simulator/reconnect.json) completes dial write 1 and obsolete keypad write 2. Only replacement write 3 can arm the key. At 680 ms the first press was captured 179 ms after that write and is rejected. The next press reaches claim 7. [Power](../examples/simulator/power.json) covers idle wake, a dial reconnect during monitor sleep and suppression of the wake release.

## Reading results and limits

Each row records elapsed `ms`, connected serials, page, key 5 owner, sleep state, wake request, pending write IDs and input events the real controller broadcast. Commands preserve order per worker and are grouped by serial in sorted order. They include backlight levels, LED report bytes and image target, byte count, SHA-256 and optional write ID. A null write ID requires no completion. Font availability can change the pixels and digest.

The [simulator](../crates/masterhubd/src/controller/simulator.rs) only builds in Linux unit tests. It calls the real controller synchronously, with in-memory channels and a fixed navigation-only config. No daemon loop, hardware worker, IPC listener, action executor, desktop integration, provider or state persistence starts. Linux test controllers use empty sensor state to avoid GPU and session bus probes. The renderer still uses local fonts and can invoke fc-match. Use trusted local scripts since traces and pending writes accumulate in memory.

This models decoded input and controller output. USB framing, transport scheduling, concurrent races, real device latency and periodic daemon polling are outside its scope. Virtual time covers report timestamps, write completions, holds and power timers. Reports carry a serial and timestamp only, so an old report delivered after reconnect has no worker generation tag. The simulator passes it through for the controller to evaluate. A successful replay means the script ran. Regression assertions live in the Rust tests.
