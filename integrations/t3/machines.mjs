import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';
import { startSource } from '../session-source.mjs';
import { connect } from './machines-mcp.mjs';

const busy = new Set(['preparing', 'queued', 'starting', 'running', 'waiting']);
const unavailable = async () => { throw new Error('MCP unavailable'); };
const fingerprint = id => createHash('sha256').update(id).digest('hex').slice(0, 12);

async function counts(call, environmentId) {
  const seen = new Set();
  let active = 0, attention = 0, cursor;
  do {
    const { threads, nextCursor, total } = await call('t3_thread_list', {
      ...(environmentId ? { environmentId } : {}), allProjects: true,
      includeSubagents: false, settled: false, snoozed: false, limit: 50, cursor,
    });
    if (!Array.isArray(threads)) throw new Error('Invalid list');
    for (const thread of threads) {
      const { threadId, status, waitingForInput } = thread;
      if (!threadId || typeof threadId !== 'string' || typeof status !== 'string')
        throw new Error('Invalid thread');
      if (seen.has(threadId)) continue;
      seen.add(threadId);
      if (thread.settled || thread.snoozed || thread.relationshipToParent === 'subagent') continue;
      if (waitingForInput === true) attention++;
      if (busy.has(status) || waitingForInput === true) active++;
    }
    if (nextCursor == null) {
      if (total > seen.size) throw new Error('Incomplete list');
      break;
    }
    if (!Number.isSafeInteger(nextCursor) || nextCursor <= (cursor ?? 0))
      throw new Error('Invalid cursor');
    cursor = nextCursor;
  } while (true);
  return { active, attention };
}

export async function refresh(call, previous = []) {
  const prior = new Map(previous.map(row => [row.id, row]));
  function unknown(id) {
    const last = prior.get(id)?.status;
    return { id, status: last === 'online' || last === 'stale' ? 'stale' : 'unknown' };
  }
  async function poll(id, environmentId) {
    try {
      return { id, status: 'online', ...await counts(call, environmentId) };
    } catch {
      return unknown(id);
    }
  }
  const local = poll('local');
  let remote;
  try {
    const { environmentId, links } = await call('t3_environment_links', {});
    if (!Array.isArray(links)) throw new Error('Invalid links');
    const machines = new Map();
    for (const link of links) {
      if (!link.environmentId || typeof link.environmentId !== 'string') throw new Error('Invalid link');
      if (link.environmentId !== environmentId) machines.set(link.environmentId, link.status);
    }
    remote = await Promise.all([...machines].map(([env, status]) => {
      const id = fingerprint(env);
      if (status === 'reachable') return poll(id, env);
      if (status === 'unreachable' || status === 'expired') return { id, status: 'offline' };
      return unknown(id);
    }));
  } catch {
    remote = previous.filter(row => row.id !== 'local' && row.id !== 'links').map(row => unknown(row.id));
    remote.push({ id: 'links', status: 'unknown' });
  }
  return [await local, ...remote.sort((a, b) => a.id.localeCompare(b.id))];
}

export function snapshot(rows) {
  const sessions = rows.map(({ id, status, active, attention }) => ({
    id: id === 'local' ? '0-local' : '1-' + id,
    title: id.slice(0, 6) + ' ' + (status === 'online' ? active + ' active ' + attention + ' ask' : status),
    state: status !== 'online' ? 'blocked' : attention ? 'waiting' : active ? 'running' : 'idle',
  }));
  return { data: { sessions, visits: [] }, routes: new Map() };
}

export function terminal(rows) {
  return ['Machine       Status    Active  Attention', ...rows.map(row =>
    row.id.padEnd(14) + row.status.padEnd(10) + String(row.active ?? '-').padEnd(8)
      + (row.attention ?? '-'))].join('\n');
}

export function publish(current, options) {
  return startSource({
    provider: 't3-machines', instance: 'linked', label: 'T3 machines',
    snapshot: () => snapshot(current()), activate() {},
  }, options);
}

async function main(args) {
  if (args.some(arg => !['--once', '--terminal'].includes(arg))) {
    console.error('Usage: node integrations/t3/machines.mjs [--once | --terminal]');
    process.exitCode = 2;
    return;
  }
  const once = args.includes('--once');
  let rows = [], client, timer, stopped = false;
  const source = once || args.includes('--terminal') ? null : publish(() => rows);
  function stop() {
    stopped = true;
    clearTimeout(timer);
    source?.stop();
    client?.close();
  }
  process.once('SIGINT', stop);
  process.once('SIGTERM', stop);
  async function tick() {
    try {
      client = process.env.T3_MCP_LAUNCHER ? connect(process.env.T3_MCP_LAUNCHER, []) : connect();
      rows = await refresh(await client.discover(), rows);
    } catch {
      rows = await refresh(unavailable, rows);
    } finally {
      client?.close();
    }
    if (stopped) return;
    console.log(terminal(rows));
    if (rows.some(row => row.status === 'unknown' || row.status === 'stale')) {
      console.error('Incomplete T3 data. Check MCP stdio support, tools and linked environments.');
      if (once) process.exitCode = 1;
    }
    if (!once) timer = setTimeout(tick, 10000);
  }
  await tick();
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  await main(process.argv.slice(2));
