import assert from 'node:assert/strict';
import test from 'node:test';
import { aliases, publish, refresh, snapshot, terminal } from './machines.mjs';

const marker = 'synthetic-marker';
const local = { threadId: 'a', status: 'running', title: marker };
const links = (...statuses) => ({
  environmentId: 'self',
  links: statuses.map((status, i) => ({ environmentId: marker + i, status, label: marker })),
});
const list = (...threads) => ({ threads, nextCursor: null, total: threads.length });

test('pages all projects, isolates machines and publishes only summary fields', async () => {
  const calls = [];
  const rows = await refresh(async (name, args) => {
    if (name === 't3_environment_links') return links('reachable', 'unreachable', 'expired', 'other');
    calls.push([name, args]);
    if (args.environmentId) return list({ ...local, waitingForInput: true });
    if (!args.cursor) return { threads: [local], nextCursor: 1, total: 5 };
    return list(local, { threadId: 'b', status: 'waiting', blockedOnThreadWait: true },
      { threadId: 'c', status: 'completed' }, { threadId: 'd', status: 'running', snoozed: true },
      { threadId: 'e', status: 'waiting', settled: true, waitingForInput: true });
  });
  assert.equal(calls.length, 3);
  assert.ok(calls.every(([name, a]) => name === 't3_thread_list' && a.allProjects &&
    !a.includeSubagents && !a.settled && !a.snoozed));
  assert.equal(calls.filter(([, a]) => a.environmentId === marker + 0).length, 1);
  assert.deepEqual(rows[0], { id: 'local', status: 'online', active: 2, attention: 0 });
  assert.equal(rows.filter(r => r.status === 'offline').length, 2);
  assert.equal(rows.filter(r => r.status === 'unknown').length, 1);
  const { data, routes } = snapshot(rows);
  assert.equal(routes.size, 0);
  assert.deepEqual(data.visits, []);
  assert.equal(data.sessions[0].state, 'running');
  assert.equal(data.sessions.filter(s => s.state === 'waiting').length, 1);
  assert.doesNotMatch(JSON.stringify([rows, terminal(rows), data]), /synthetic-marker/);
});

test('partial pages and discovery failure withdraw stale attention until recovery', async () => {
  const first = await refresh(async name => name === 't3_environment_links'
    ? links('reachable') : list({ ...local, waitingForInput: true }));
  const stale = await refresh(async (name, args) => {
    if (name === 't3_environment_links' || args.cursor) throw new Error(marker);
    return { threads: [local], nextCursor: 1 };
  }, first);
  assert.deepEqual(stale.map(r => r.status), ['stale', 'stale', 'unknown']);
  assert.ok(stale.every(r => r.active === undefined && r.attention === undefined));
  assert.ok(snapshot(stale).data.sessions.every(s => s.state === 'blocked'));
  assert.doesNotMatch(terminal(stale), /synthetic-marker/);
  const recovered = await refresh(async name => name === 't3_environment_links' ? links() : list(), stale);
  assert.deepEqual(recovered, [{ id: 'local', status: 'online', active: 0, attention: 0 }]);
  assert.equal(snapshot(recovered).data.sessions[0].state, 'idle');
});

test('a bad remote page does not suppress local results or become a zero', async () => {
  for (const page of [{}, { threads: [null] }, { threads: [], total: 1 }, { threads: [], nextCursor: 0 }]) {
    const rows = await refresh(async (name, args) => name === 't3_environment_links'
      ? links('reachable') : args.environmentId ? page : list(local));
    assert.equal(rows[0].active, 1);
    assert.equal(rows[1].status, 'unknown');
  }
});

test('v1 replaces a waiting machine with an offline row', { timeout: 3000 }, async t => {
  const { createServer } = await import('node:net');
  const { createInterface } = await import('node:readline');
  const { mkdtempSync, rmSync } = await import('node:fs');
  const { tmpdir } = await import('node:os');
  const { join } = await import('node:path');
  const dir = mkdtempSync(join(tmpdir(), 'omh-'));
  const path = join(dir, 'test.sock');
  const server = createServer(socket => {
    createInterface({ input: socket }).on('line', line => {
      const { id, method, params } = JSON.parse(line);
      let result;
      if (method === 'get_capabilities') result = ['session_sources_v1'];
      else if (method === 'register_session_source') {
        assert.equal(params.provider, 't3-machines');
        result = { version: 1, lease: 1 };
      } else {
        assert.equal(method, 'replace_sessions');
        assert.equal(params.lease, 1);
        assert.doesNotMatch(line, /synthetic-marker/);
        result = { revision: params.revision };
      }
      socket.write(JSON.stringify({ type: 'response', id, result }) + '\n');
    });
  });
  let source;
  t.after(() => {
    source?.stop();
    server.close();
    rmSync(dir, { recursive: true, force: true });
  });
  await new Promise(resolve => server.listen(path, resolve));
  const poll = status => refresh(async (name, args) => name === 't3_environment_links'
    ? links(status) : args.environmentId ? list({ ...local, waitingForInput: true }) : list());
  let rows = await poll('reachable');
  const offline = await poll('unreachable');
  const states = [];
  await new Promise(resolve => {
    source = publish(() => rows, { path, pollMs: 10, onPublished({ sessions }) {
      states.push(sessions[1].state);
      rows = offline;
      if (states.length === 2) resolve();
    } });
  });
  assert.deepEqual(states, ['waiting', 'blocked']);
});

test('machine labels require opt-in and aliases never change IDs', async () => {
  const call = async name => name === 't3_environment_links' ? links('reachable') : list(local);
  const rows = await refresh(call, [], true);
  assert.equal(rows[1].alias, marker.slice(0, 12));
  const label = aliases('{"local":"Desk"}');
  assert.match(terminal(label(rows)), /Desk/);
  assert.equal(snapshot(label(rows)).data.sessions[0].title, 'Desk 1 active 0 ask');
  assert.equal(snapshot(label(rows)).data.sessions[0].id, '0-local');
  assert.throws(() => aliases('{"local":"bad/path"}'));
});
