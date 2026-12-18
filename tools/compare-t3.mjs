// Compare the two real projections on equivalent synthetic CLI and companion data.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const { projectRows } = await import(pathToFileURL(process.argv[2] ?? 'integrations/t3/source.mjs'));
const cli = [], threads = [];
for (const status of ['idle', 'pending', 'running', 'waiting', 'completed', 'failed', 'cancelled']) {
  for (const mode of ['normal', 'input', 'blocked', 'snoozed', 'settled']) {
    const id = status + ':' + mode;
    const common = { title: id, status, blockedOnThreadWait: mode === 'blocked' };
    cli.push({ ...common, threadId: id, waitingForInput: mode === 'input',
      settled: mode === 'settled', snoozed: mode === 'snoozed',
      link: 'https://app.t3.codes/threads/sim/' + encodeURIComponent(id) });
    threads.push({ ...common, id, projectId: 'p',
      pendingRuntimeRequest: mode === 'input' ? { id: 'ask' } : null,
      settledAt: mode === 'settled' ? '2025-01-01T00:00:00Z' : null,
      snoozedUntil: mode === 'snoozed' ? '2030-01-01T00:00:00Z' : null });
  }
}
const snapshot = { schemaVersion: 2, projects: [{ id: 'p', title: 'Demo' }], threads };
const result = execFileSync(process.env.MASTERHUBD_TEST_BIN ?? 'target/debug/masterhubd', ['t3-sim'], {
  encoding: 'utf8', input: JSON.stringify({ snapshot }) + '\n"sessions"\n',
});
const board = JSON.parse(result.trim().split('\n').at(-1)).source.sessions;
const adapter = projectRows(cli, true);
assert.equal(board.length, 21);
assert.equal(adapter.data.sessions.length, board.length);
const states = new Map(board.map(row => [row.id, row.state]));
for (const row of adapter.data.sessions) {
  assert.equal(adapter.routes.get(row.id), 't3code://threads/sim/' + encodeURIComponent(row.title));
  assert.ok(states.has(row.title));
  if (row.title === 'failed:blocked') {
    // The board prioritises failure. The CLI adapter prioritises the dependency flag.
    assert.deepEqual([states.get(row.title), row.state], ['failed', 'blocked']);
  } else {
    assert.equal(states.get(row.title), row.state, row.title);
  }
}
console.log('35 cases: 14 hidden, 20 matching states, 1 known priority difference (failed + blocked).');
