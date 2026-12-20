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

A script is a JSON array executed in order. A fresh controller starts on page 0 with no devices and slot 1 selected. The fixed profile has two pages. Releasing key 0, releasing the dial or turning it either direction advances one page. Holding key 1 on page 0 for 500 ms advances once. Idle sleep starts after one minute.

| Step | Effect |
| --- | --- |
| `{"connect":"keys"}`, `{"disconnect":"dial"}` | Attach or detach one synthetic worker. Both accept `base`, `keys`, `dial`, `knobs`, `rollers` or `faders`. Reconnect reuses the serial with a new command channel. |
| `{"select_base":2}` | Select slot 1 or 2 for subsequent connects, disconnects, input and frame sources. Selection persists until changed. |
| `{"knob_turn":{"turns":["cw",null,"ccw"]}}` | One detent per moving knob, ordered bottom-left, bottom-right, top. Null means stationary. |
| `{"knob_buttons":{"pressed":[true,false,false]}}` | All three button states in the same order. |
| `{"rollers":{"rolls":["away","toward"]}}` | Left and right detents. Null means stationary. |
| `{"faders":{"positions":[0,25,50,75,100]}}` | Five absolute percentages, top first. The first snapshot establishes all values. Later snapshots emit changes only. |
| `{"keys":{"down":[0,1]}}` | Full pressed set, indices 0–14. Send an empty array to release all. |
| `{"button":{"pressed":true}}`, `{"turn":{"clockwise":false}}` | Dial button edge or one detent. All input reports accept optional `age_ms` inside the object for reports captured earlier and delivered now. Capture cannot predate replay. |
| `{"wait":180}` | Advance virtual milliseconds and run one controller timer pass. Use separate waits for separate deadlines. |
| `{"sleep":true}` | Simulate monitor sleep. A wake request appears in the trace. Send false to restore the monitor. |
| `{"claim":10}`, `{"release":10}` | Acquire or release key 5, dial, knob 2, right roller and fader 0. Use a fresh number per claim. |
| `{"frame":{"claim":10,"source_key":1}}` | Copy a currently displayed key image to the claim's key 5. A released claim can send a late frame. |
| `{"question":7}` | Exercise the existing reliability fixture's guarded question on key 5 and the dial. Both screens must be lit. |
| `{"complete":2}` | Complete a tracked write at the current virtual time, even after disconnect or release. Omit to leave it pending. |

## Two bases

Each slot has one worker per device type at most. Slot 1 keeps the original serials. Slot 2 adds `-2`, for example `keys-2`. Connect the base itself with `{"connect":"base"}`. Workers attach independently so scripts can reproduce out-of-order discovery and removal. Disconnect each module explicitly to model a full unplug. The fixed USB paths exercise controller grouping without checking whether every combination physically fits.

The trace shows the selected slot in `selected_base`, the controller's base serial per attached worker in `bases` (null when unassigned), and each keypad's page index in `keypad_pages`. The second keypad has its own two pages toggled by releasing key 0. Power, virtual time, write IDs and claims span both slots. Claims follow control type and index across serials. Selecting a slot does not restrict where the controller sends commands.

## Regression coverage

- [Controls](../examples/simulator/controls.json) checks simultaneous detents, duplicate snapshots, changed faders and claim routing before and after release.
- [Bases](../examples/simulator/bases.json) checks independent edges and fader histories, local page redraw, disconnected input and reassociation after a base disappears.
- [Partial write](../examples/simulator/partial-write.json) completes the dial and first keypad. The second keypad stays blocked until its own image completes and the press is captured at least 180 ms later.
- [Stale](../examples/simulator/stale.json) checks that initial fader state leaves the monitor asleep. A knob wakes it. The wake release and queued reports captured before the 250 ms guard ends produce no input events. Fresh gestures work afterward.

[Reconnect](../examples/simulator/reconnect.json) completes dial write 1 and obsolete keypad write 2. Only replacement write 3 can arm the key. At 680 ms the first press was captured 179 ms after that write and is rejected. The next press reaches claim 7. [Power](../examples/simulator/power.json) covers idle wake, a dial reconnect during monitor sleep and suppression of the wake release.

## Reading results and limits

Each row records elapsed `ms`, connected serials, page, key 5 owner, sleep state, wake request, pending write IDs and input events the real controller broadcast. Commands preserve order per worker and are grouped by serial in sorted order. They include backlight levels, LED report bytes and image target, byte count, SHA-256 and optional write ID. A null write ID requires no completion. Font availability can change the pixels and digest.

The [simulator](../crates/masterhubd/src/controller/simulator.rs) only builds in Linux unit tests. It calls the real controller synchronously, with in-memory channels and a fixed navigation-only config. No daemon loop, hardware worker, IPC listener, action executor, desktop integration, provider or state persistence starts. Linux test controllers use empty sensor state to avoid GPU and session bus probes. The renderer still uses local fonts and can invoke fc-match. Use trusted local scripts since traces and pending writes accumulate in memory.

This models decoded input and controller output. USB framing, transport scheduling, concurrent races, real device latency and periodic daemon polling are outside its scope. Virtual time covers report timestamps, write completions, holds and power timers. Reports carry a serial and timestamp only, so an old report delivered after reconnect has no worker generation tag. The simulator passes it through for the controller to evaluate. A successful replay means the script ran. Regression assertions live in the Rust tests.

See the [draft upstream proposal](HARDWARE_SIMULATOR_PROPOSAL.md) for review scope.
