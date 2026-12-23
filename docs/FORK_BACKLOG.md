# OpenMasterHUB follow-up ideas

These are candidates for later work. Check the upstream roadmap and current
feature branches before starting. Keep provider-specific work separate from
portable daemon changes.

## Hardware and upstream work

- **GNOME focus tracking.** Start from the [feasibility
  notes](GNOME_FOCUS.md), written against 2.8.0. Extract the KDE session-bus receiver, build an optional
  Shell extension, and test focus transitions, lock, disable and reconnect in
  a nested GNOME session. Verify on Wayland before claiming support.
- **Windows validation toolkit.** On BeefSupreme, produce a redacted report
  of USB topology, audio sessions, focus rules, installer and autostart health.
  Check the supported widgets on a physical Base. Include a no-hardware mode.
- **Roller identification.** Ask for a physical left/right gesture after
  each rotation. Capture decoded reports and turn them into simulator cases.
  Verify the mapping on real hardware before changing defaults.

## T3 and fork maintenance

- **Maintenance report.** Extend `tools/check-upstream` with a read-only
  inventory of merged or superseded patches, worktree activity and cache
  sizes across machines. Distinguish exact ancestry from squash candidates.
  Preserve dirty trees, unpushed changes, active builds and offline machines.
