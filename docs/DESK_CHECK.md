# Desk check for the T3 board

About 15 minutes at the real MasterHUB. Simulated tests already cover the logic, so
look for what they can't show: whether text is readable, whether controls
feel right, and whether real USB timing causes trouble.

Write down the step number and what you saw for anything that fails or annoys you.

Keys are numbered by row and position, so **top 1** is the top-left key and
**bottom 5** is the bottom-right key.

```text
On the T3 page:
top      Back     Radar   PRs    Catch up   Tree
middle   five threads or PRs
bottom   Return   Away    All    Prev       Next
```

## Before you start

- [ ] Close the vendor's MasterHUB app if it is running anywhere on this machine.
- [ ] Have T3 Code open with at least two threads, one of them running.
- [ ] In a spare thread, send: *"Ask me a question with three short choices, then
      stop. Do nothing with the answer."* Step 3 uses it. **Answers you send from
      the hub are real**, so don't practise on a question that matters.

If the keypad or dial still shows the logo animation, unplug the MasterHUB
and plug it back in before trying anything else.

## 1. First look (2 minutes)

The board opens by itself when T3 Code has focus. From the Desktop
profile, press **Threads** (bottom 5) instead.

- [ ] You can read every key and the dial from your normal sitting position.
- [ ] No text is cut off in a way that hides its meaning.
- [ ] The dial counts (Working, Waiting, Done, Blocked) match what T3 Code shows.
- [ ] Press **Back** (top 1). You return to where you came from.

## 2. Adaptive Radar (3 minutes)

- [ ] Threads that need you come first in the middle row, ahead of running work.
- [ ] Press **Radar** (top 2) while already on Radar. It switches to the plain,
      fixed view. Press it again and the automatic order returns.
- [ ] Turn the dial to highlight a thread, then press the dial. The thread it
      showed is the one that opens.
- [ ] Hold a middle-row key for a few seconds while an agent is working.
      Its thread opens at once, which is expected. The keys must not rearrange
      until you let go.
- [ ] Turn the left roller. It changes the project. If the right one does it
      instead, note that and which way round the module is mounted.
      This is an open question for the whole project.

**Judge:** Is the automatic order helpful, or do you keep looking for
a thread that moved?

## 3. Inbox (3 minutes)

The practice question should take over the dial and the top row.

- [ ] The dial shows the question, the project and how long it has waited.
- [ ] Pick a choice. A second screen asks you to confirm.
- [ ] **Send** is on a different key from the one you just pressed.
- [ ] Press **Cancel**. Check in T3 Code that nothing was sent.
- [ ] A dismissed question stays off the hub until it changes. Ask the agent for
      a new question, pick a choice and press **Send**. T3 Code shows that answer.
- [ ] Get one more question and answer it in T3 Code. It leaves the hub
      within a few seconds.

**Judge:** Is the confirmation step reassuring or tedious? Is it clear that the
top row has changed meaning?

## 4. PRs and Catch up (3 minutes)

- [ ] Press **PRs** (top 3). Any PR with a problem comes first, and its label
      (CI fail, Changes, Conflict, Review, Comments) makes sense at a glance.
- [ ] Press a PR. It opens the T3 thread that tracks it, not GitHub.
- [ ] Press **Catch up** (top 4). The newest unread item opens in T3 Code.
- [ ] Turn the dial through several items without pausing. Nothing opens until you
      stop turning.
- [ ] Press **Away** (bottom 2), let an agent finish something, then press the same
      key, now labelled **I'm back**. The finished work is listed.

**Judge:** Do threads opening by themselves in Catch up help, or do they steal
focus?

## 5. Tree (1 minute)

Needs a thread that has started subagents. Skip it if you have none.

- [ ] Press **Tree** (top 5), then a parent. Its children appear.
- [ ] **Up** (bottom 3) goes back one level.

## 6. Lock, sleep and wake (3 minutes)

- [ ] Lock the computer. The screens and lights go dark. Pressing keys does nothing.
- [ ] Unlock. The previous page comes back.
- [ ] Turn the monitor off with your usual idle shortcut or wait for it. The first
      key press only wakes the display and does not run that key.
- [ ] Optional: suspend and resume the computer. Every module comes back without
      replugging.

## If something goes wrong

Copy the last few minutes of the service log:

```sh
journalctl --user -u masterhubd --since "-10 min" --no-pager
```

It can contain session IDs and device details, so don't paste it into a public issue.

## What to decide afterwards

1. Keep the automatic Radar order as the default, or start pinned?
2. Keep the confirmation step for every answer?
3. Keep Catch up opening threads by itself?
4. Which of the five views did you not use? Those are candidates to remove.
