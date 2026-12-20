# Draft upstream proposal for hardware-free controller regressions

A user can press a key while its image is still in transit. On a desk with two keypads, the same question can be visible on one and pending on the other. Reproducing that timing by hand is difficult. A regression test should control both the write completion and the capture time of each press.

## Proposed change

Keep the replay harness inside the Linux controller unit tests. Feed decoded reports and synthetic USB paths through the controller's normal message handler. Capture worker commands and broadcast inputs in memory. Advance a virtual clock explicitly and allow individual image writes to complete out of order.

Use small checked-in JSON scripts as reproducible bug reports. Keep expected outcomes in Rust tests so failures identify the wrong event, page, worker or completion. Compare command destinations and logical state across machines. Reserve pixel hashes and optional JPEGs for local diagnosis because fonts vary.

## Review and adoption

Run the [controller test command](HARDWARE_SIMULATOR.md) on Linux without a device. Start review with the two-keypad partial write scenario. Removing the per-keypad readiness check should make it fail. Then review wake suppression, reconnects and the knob, roller and fader cases. Keep file-driven replay opt-in and run the bundled assertions in ordinary controller tests.

The harness needs no production simulator endpoint, registry change or new device permissions. Its scripts use a fixed profile and cannot install actions. USB decoding, real transport timing and physical layout validation remain separate work.

One open question is how to identify queued reports from a previous worker after its serial reconnects. Today's messages carry a timestamp and serial. If generation tracking is needed, propose it separately with a reproducer so the simulator never silently drops reports the controller would receive.
