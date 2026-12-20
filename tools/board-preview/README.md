# Offline board preview

Generate one self-contained HTML file on Linux and open it on any machine.
No service, OAuth login, web server or connected hub is needed.

```sh
cargo test --locked -p masterhubd --bin masterhubd \
  t3::board::preview::export_board -- --ignored --exact --nocapture
```

Check that one test ran and open `target/board-preview.html`. Regenerate after
changing the renderer or controls. Set `OMH_PREVIEW_CONFIG` to a trusted local
config path before running the command to use its font, LED and status colours
and the first Desktop page's key labels and colours. Review labels before
sharing. Config paths, actions, credentials and real sessions are excluded.

- The keypad, dial and roller buttons explore a fixed set of synthetic
  projects, threads, subagents and a PR. The exporter enumerates the board's
  reachable states using the real input handler and stores each rendered JPEG
  once. Opening a thread updates sample history and reports the intended action.
  Automatic focus changes and delayed navigation are disabled.
- Use the dial arrows, mouse wheel or keyboard arrows to move the cursor.
  Press the dial to select. Inspect enlarges a display without pressing it.
  Swap sides reverses the keypad and dial. Reset restores the starting layout.
- Edit layout lets you select two keys to swap their displays and actions on
  every page. Select the same key twice to cancel. Restore layout undoes all
  swaps. Changes stay in memory and disappear when you reload.
- Compare shows the original layout following the live board. Choose a theme
  independently on each side when the export includes alternative images.
  On narrow screens the reference appears below the live board.
- Play starts a scenario from the initial board state with your layout and
  themes. Stop leaves the current step available to explore. Reset cancels
  playback and restores the initial board, layout, themes and sample levels.
- Radar prioritizes the sample decision and failing PR. Press Radar again to
  pin the standard view. Inbox uses real T3 selection and confirmation images.
  Choose an answer, then press Send on a different key. Cancel leaves the
  question unanswered. The sample never connects to T3.
- Question overlays the first five logical keys and dial with a sample prompt. Sleep blanks
  the displays and consumes the next button press. These overlays run locally
  in the browser. Desktop widgets, three knobs and five faders are illustrative.
  They never talk to audio devices or launch applications.

## Verification

Use Chromium on PATH or set `CHROMIUM` to the executable. Run from the repo root.

```sh
uv run --no-project --with playwright tools/board-preview/test_preview.py
```

The test decodes the image atlas, checks reachability and all input targets,
and exercises the interface offline at several viewport widths. For timing,
claims, power and device lifecycle tests see the
[controller simulator](../../docs/HARDWARE_SIMULATOR.md) and
[chaos schedules](../../docs/CHAOS_TESTS.md).
