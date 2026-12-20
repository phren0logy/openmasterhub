import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createConnection } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';

const daemon = process.env.MASTERHUBD_TEST_BIN;
const options = { skip: !daemon || process.platform !== 'linux', timeout: 15000 };
const register = 'register_session_source';
const flat = 'replace_sessions';
const tree = 'replace_session_tree';
const source = version => ({ version, provider: 't3', instance: 'local', label: 'T3' });
const row = { id: 'a', title: 'Build', state: 'running' };
const snapshot = (lease, revision, sessions, visits) => ({ lease, revision, sessions, visits });

async function isolatedDaemon(t) {
  const dir = mkdtempSync(join(tmpdir(), 'omh-reg-'));
  const config = join(dir, 'config.toml');
  writeFileSync(config, '[[profile]]\nname="Test"\n');
  const child = spawn(resolve(daemon), ['--no-modules', '--config', config], {
    env: { PATH: process.env.PATH, HOME: dir, XDG_RUNTIME_DIR: dir },
    stdio: 'ignore',
  });
  const sockets = new Set();
  t.after(async () => {
    for (const socket of sockets) socket.destroy();
    if (child.pid && child.exitCode === null && child.signalCode === null) {
      const closed = once(child, 'close');
      child.kill();
      await closed;
    }
    rmSync(dir, { recursive: true, force: true });
  });
  await once(child, 'spawn');
  return async function connect() {
    for (let attempt = 0; ; attempt++) {
      const socket = createConnection(join(dir, 'openmasterhub.sock'));
      try {
        await once(socket, 'connect');
      } catch (error) {
        socket.destroy();
        if (attempt >= 200 || !['ENOENT', 'ECONNREFUSED'].includes(error.code)) throw error;
        await delay(25);
        continue;
      }
      sockets.add(socket);
      return client(socket);
    }
  };
}

function client(socket) {
  const lines = createInterface({ input: socket })[Symbol.asyncIterator]();
  let id = 0;
  async function request(method, params, malformed = false) {
    socket.write(JSON.stringify({ id: ++id, method, params }) + '\n');
    for (;;) {
      const line = await lines.next();
      assert.ok(!line.done, 'daemon disconnected during ' + method);
      const reply = JSON.parse(line.value);
      if (reply.type === 'event') continue;
      assert.equal(reply.type, 'response');
      // The daemon uses ID zero when it cannot decode the request.
      assert.equal(reply.id, malformed ? 0 : id, JSON.stringify(reply));
      return reply;
    }
  }
  async function accept(method, params) {
    const reply = await request(method, params);
    assert.equal(reply.error ?? null, null, method + ': ' + reply.error);
    if (method !== register) assert.deepEqual(reply.result, { revision: params.revision });
    return reply.result;
  }
  return {
    accept,
    async reject(method, params, malformed) {
      const reply = await request(method, params, malformed);
      assert.match(reply.error, /\S/, JSON.stringify(params));
      assert.equal(reply.result ?? null, null);
    },
    async claim(version) {
      const result = await accept(register, source(version));
      assert.equal(result.version, version);
      assert.ok(Number.isSafeInteger(result.lease) && result.lease > 0);
      return result.lease;
    },
    async close() {
      const closed = once(socket, 'close');
      socket.end();
      await closed;
    },
  };
}

test('v1 rejects unsupported versions and extra row fields without consuming a revision', options, async t => {
  const connect = await isolatedDaemon(t);
  const owner = await connect();
  for (const version of [0, 3]) await owner.reject(register, source(version));
  const lease = await owner.claim(1);
  for (const extra of [{ project_id: 'p' }, { parent_id: 'a' }, { activity: 'test' }]) {
    await owner.reject(flat, snapshot(lease, 1, [{ ...row, ...extra }]), true);
  }
  await owner.accept(flat, snapshot(lease, 1, [row]));
  await owner.accept(flat, snapshot(lease, 2, []));
});

test('v2 validates full trees atomically and binds the snapshot method to the lease', options, async t => {
  const connect = await isolatedDaemon(t);
  const owner = await connect();
  const lease = await owner.claim(2);
  const legacy = await owner.accept(register, { ...source(1), instance: 'legacy' });
  assert.equal(legacy.version, 1);
  await owner.reject(tree, snapshot(legacy.lease, 1, [row]));
  await owner.accept(flat, snapshot(legacy.lease, 1, [row]));
  await owner.reject(flat, snapshot(lease, 1, [row]));

  const limit = 'é'.repeat(64);
  const root = { ...row, id: limit, project_id: limit };
  const child = { ...row, project_id: limit, parent_id: limit, activity: 'é'.repeat(32) };
  const visit = { session_id: child.id, at_ms: 100 };
  await owner.accept(tree, snapshot(lease, 1, [child, root], [visit]));
  await owner.reject(tree, snapshot(lease, 1, []));

  const a = { ...row, parent_id: 'b' };
  const b = { ...row, id: 'b', parent_id: 'c' };
  const c = { ...row, id: 'c', parent_id: 'a' };
  for (const sessions of [
    [child], // A parent from the previous snapshot cannot satisfy this one.
    [root, { ...child, project_id: 'other' }],
    [{ ...row, parent_id: row.id }],
    [a, b, c],
    [row, row],
    [{ ...row, project_id: limit + 'x' }],
    [root, { ...child, parent_id: limit + 'x' }],
    [{ ...row, activity: child.activity + 'x' }],
    [{ ...row, activity: 'two\nlines' }],
  ]) await owner.reject(tree, snapshot(lease, 2, sessions));
  await owner.reject(tree, snapshot(lease, 2, [root], [visit]));
  await owner.reject(tree, snapshot(lease, 2, [root, child], [visit, visit]));
  await owner.reject(tree, snapshot(lease, 2, [{ ...row, unknown: true }]), true);
  await owner.reject(tree, snapshot(lease, 2, [{ ...row, parent_id: 1 }]), true);
  await owner.accept(tree, snapshot(lease, 2, [row]));
  await owner.reject(tree, snapshot(lease, 2, [root]));
  await owner.accept(tree, snapshot(lease, 3, []));
});

for (const [version, method] of [[1, flat], [2, tree]]) {
  test('v' + version + ' disconnect releases ownership and invalidates the old lease', options, async t => {
    const connect = await isolatedDaemon(t);
    const owner = await connect();
    const lease = await owner.claim(version);
    await owner.accept(method, snapshot(lease, 1, [row]));
    const next = await connect();
    await next.reject(register, source(version));
    await next.reject(method, snapshot(lease, 2, []));
    await owner.accept(method, snapshot(lease, 2, [row]));
    await owner.close();
    const fresh = await next.claim(version);
    assert.notEqual(fresh, lease);
    await next.reject(method, snapshot(lease, 3, []));
    await next.accept(method, snapshot(fresh, 1, [row]));
  });
}
