import { createHash } from 'node:crypto';

const LIMIT = 1024;

// The wire never needs the host's router keys or potentially prompt-derived titles.
export function opaque(value) {
  return createHash('sha256').update(value).digest('hex').slice(0, 32);
}

export function history(now = Date.now) {
  const visits = new Map();
  let current;
  function observe(route) {
    const id = route?.type === 'session' ? route.sessionID : undefined;
    if (current === id) return;
    current = id;
    if (!id) return;
    visits.delete(id);
    visits.set(id, now());
    if (visits.size > LIMIT) visits.delete(visits.keys().next().value);
  }
  return { visits, observe };
}

async function listSessions(client, options) {
  const rows = new Map();
  const seen = new Set();
  let cursor;
  do {
    options.signal.throwIfAborted();
    if (seen.has(cursor)) throw new Error('Repeated session cursor');
    seen.add(cursor);
    const input = cursor ? { cursor } : { archived: false, limit: 100 };
    const page = await client.session.list(input, options);
    for (const row of page.data) {
      if (typeof row.id === 'string' && row.id && !row.archived && !row.time?.archived)
        rows.set(row.id, row);
    }
    cursor = page.cursor?.next;
  } while (cursor);
  return rows;
}

async function pendingSessions(client, options) {
  const locations = await client.debug.location.list(options);
  const pending = new Set();
  // Query only loaded locations, with bounded fan-out.
  for (let i = 0; i < locations.length; i += 4) {
    options.signal.throwIfAborted();
    await Promise.all(locations.slice(i, i + 4).map(async location => {
      const results = await Promise.all([
        client.permission.request.list({ location }, options),
        client.form.list({ location }, options),
      ]);
      for (const result of results)
        for (const request of result.data) pending.add(request.sessionID);
    }));
  }
  return pending;
}

// Cache even invalid chains. A cycle or missing parent hides just that family.
function indexRoots(rows) {
  const roots = new Map();
  for (const id of rows.keys()) {
    let key = id;
    const path = [];
    while (rows.has(key) && !roots.has(key)) {
      roots.set(key, undefined);
      path.push(key);
      const parent = rows.get(key).parentID;
      if (!parent) {
        roots.set(key, key);
        break;
      }
      key = parent;
    }
    for (const member of path) roots.set(member, roots.get(key));
  }
  return roots;
}

function stateOf({ waiting, running, blocked }, outcome) {
  return waiting ? 'waiting' : running ? 'running' : blocked ? 'blocked'
    : outcome === 'succeeded' ? 'completed' : outcome === 'failed' ? 'failed' : 'idle';
}

export async function snapshot(client, visits, signal, tree = false) {
  const options = { signal };
  const [rows, active, pending] = await Promise.all([
    listSessions(client, options), client.session.active(options), pendingSessions(client, options),
  ]);
  const roots = indexRoots(rows);
  if (tree) return expand(rows, roots, active, pending, visits);
  const families = new Map();
  for (const [id, root] of roots) {
    if (!root) continue;
    const family = families.get(root) ?? { root, created: rows.get(root).time?.created ?? 0 };
    family.waiting ||= pending.has(id);
    family.running ||= active[id]?.type === 'running';
    family.blocked ||= active[id]?.type === 'blocked';
    if (visits.has(id)) family.at = Math.max(family.at ?? 0, visits.get(id));
    families.set(root, family);
  }

  const ordered = [...families.values()].sort((a, b) =>
    b.created - a.created || a.root.localeCompare(b.root));
  const recent = ordered.filter(f => f.at !== undefined).sort((a, b) => b.at - a.at);
  const priority = new Set([
    ...recent.slice(0, 5), ...ordered.filter(f => f.waiting), ...recent, ...ordered,
  ]);
  const keep = new Set([...priority].slice(0, LIMIT));

  const routes = new Map();
  const data = { sessions: [], visits: [] };
  for (const family of ordered) {
    if (!keep.has(family)) continue;
    const { root, at } = family;
    const state = stateOf(family, rows.get(root).outcome);
    const id = opaque(root);
    routes.set(id, root);
    data.sessions.push({ id, title: 'Session ' + id.slice(0, 8), state });
    if (at !== undefined) data.visits.push({ session_id: id, at_ms: at });
  }
  return { data, routes };
}

// A bounded tree may lose a parent at the cutoff. Promote the retained child
// rather than dropping a pending request or pointing outside the snapshot.
function expand(rows, roots, active, pending, visits) {
  // OpenCode never archives finished children. List roots, children that are
  // active, waiting or opened, and the ancestors that link those to their root.
  const listed = new Set();
  for (const [id, root] of roots) {
    if (!root || !(id === root || active[id] || pending.has(id) || visits.has(id))) continue;
    for (let key = id; key && !listed.has(key); key = rows.get(key).parentID) listed.add(key);
  }
  const ids = [...listed];
  ids.sort((a, b) => Number(pending.has(b)) - Number(pending.has(a))
    || (visits.get(b) ?? 0) - (visits.get(a) ?? 0)
    || (rows.get(b).time?.created ?? 0) - (rows.get(a).time?.created ?? 0)
    || a.localeCompare(b));
  const keep = new Set(ids.slice(0, LIMIT));
  const routes = new Map();
  const data = { sessions: [], visits: [] };
  for (const key of keep) {
    const id = opaque(key);
    const { parentID, outcome } = rows.get(key);
    const root = rows.get(roots.get(key));
    const project = root.projectID ?? root.directory;
    const type = active[key]?.type;
    const state = stateOf({ waiting: pending.has(key), running: type === 'running', blocked: type === 'blocked' }, outcome);
    const session = { id, title: 'Session ' + id.slice(0, 8), state };
    if (typeof project === 'string' && project) session.project_id = opaque(project);
    if (keep.has(parentID)) session.parent_id = opaque(parentID);
    if (state === 'waiting') session.activity = 'Needs input';
    if (state === 'running') session.activity = 'Working';
    data.sessions.push(session);
    routes.set(id, key);
    if (visits.has(key)) data.visits.push({ session_id: id, at_ms: visits.get(key) });
  }
  return { data, routes };
}
