import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdtemp, readdir, rm, stat } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { connect, login, endpoint } from './machines-mcp.mjs';
import { refresh } from './machines.mjs';

test('only accept a T3 endpoint without embedded credentials', () => {
  for (const url of ['http://example.com/mcp', 'https://user:pass@demo/mcp', 'https://demo/mcp?token=x',
    'https://demo/mcp#auth', 'https://demo/other', 'file:///mcp']) assert.throws(() => endpoint(url));
  assert.equal(endpoint('https://demo/mcp').protocol, 'https:');
});

test('HTTP MCP uses a read-only OAuth grant, rotates tokens and reads only summaries', { timeout: 10000 }, async t => {
  const directory = await mkdtemp(join(tmpdir(), 'omh-oauth-'));
  let origin, refreshed = false, grants = 0, callback, requestedScope;
  const calls = [];
  const scope = 'orchestration:read';
  const server = createServer(async (req, res) => {
    const send = data => res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(data));
    let body = '';
    for await (const chunk of req) body += chunk;
    if (req.url.startsWith('/.well-known/oauth-protected-resource'))
      return send({ resource: origin + '/mcp', authorization_servers: [origin], scopes_supported: [scope, 'orchestration:operate'] });
    if (req.url === '/.well-known/oauth-authorization-server')
      return send({ issuer: origin, authorization_endpoint: origin + '/authorize', token_endpoint: origin + '/token',
        registration_endpoint: origin + '/register', response_types_supported: ['code'],
        code_challenge_methods_supported: ['S256'], token_endpoint_auth_methods_supported: ['none'] });
    if (req.url === '/register') {
      const meta = JSON.parse(body);
      requestedScope = meta.scope;
      return send({ ...meta, client_id: 'test' });
    }
    if (req.url === '/token') {
      const form = new URLSearchParams(body);
      if (form.get('grant_type') === 'refresh_token') refreshed = form.get('refresh_token') === 'refresh';
      else if (form.get('code') !== 'example' || !form.get('code_verifier')) return res.writeHead(400).end();
      grants++;
      return send({ access_token: 'test' + grants, token_type: 'Bearer', expires_in: grants === 1 ? 1 : 3600,
        refresh_token: 'refresh', scope });
    }
    if (req.url !== '/mcp' || req.headers.authorization !== 'Bearer test2') return res.writeHead(401).end();
    if (req.method !== 'POST') return res.writeHead(405).end();
    const { id, method, params } = JSON.parse(body);
    const reply = result => send({ jsonrpc: '2.0', id, result });
    if (method === 'initialize') return reply({ protocolVersion: params.protocolVersion,
      serverInfo: { name: 'fixture', version: '1' }, capabilities: { tools: {} } });
    if (method === 'notifications/initialized') return res.writeHead(202).end();
    if (method === 'tools/list') {
      const tool = name => ({ name, inputSchema: { type: 'object' } });
      return reply(params.cursor ? { tools: [tool('t3_thread_list'), tool('t3_thread_send')] }
        : { tools: [tool('t3_environment_links')], nextCursor: 'more' });
    }
    if (method !== 'tools/call') return res.writeHead(400).end();
    calls.push(params.name);
    if (params.name === 't3_environment_links')
      return reply({ content: [], structuredContent: { links: [{ environmentId: 'peer', status: 'reachable' }] } });
    if (params.arguments.environmentId) return reply({ isError: true, content: [] });
    reply({ content: [{ type: 'text', text: JSON.stringify({ threads: [] }) }] });
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  origin = 'http://127.0.0.1:' + server.address().port;
  const url = endpoint(origin + '/mcp');
  const client = connect(url, { directory });
  t.after(async () => {
    await client.close();
    server.close();
    server.closeAllConnections();
    await rm(directory, { recursive: true, force: true });
  });
  await assert.rejects(client.discover(), /Sign-in required/);
  await login(url, directory, link => {
    const params = new URL(link).searchParams;
    assert.equal(params.get('scope'), scope);
    assert.equal(params.get('code_challenge_method'), 'S256');
    const dest = new URL(params.get('redirect_uri'));
    dest.searchParams.set('code', 'example');
    callback = (async () => {
      assert.equal((await fetch(dest)).status, 400);
      dest.searchParams.set('state', params.get('state'));
      assert.equal((await fetch(dest)).status, 200);
    })();
  });
  await callback;
  assert.equal(requestedScope, scope);
  const second = connect(endpoint(origin.replace('127.0.0.1', 'localhost') + '/mcp'), { directory });
  await assert.rejects(second.discover(), /Sign-in required/);
  await second.close();
  const call = await client.discover();
  await assert.rejects(call('t3_thread_send', {}), /Unavailable/);
  assert.deepEqual((await refresh(call)).map(row => row.status), ['online', 'unknown']);
  assert.equal(refreshed, true);
  assert.deepEqual(calls.sort(), ['t3_environment_links', 't3_thread_list', 't3_thread_list']);
  const files = await readdir(directory);
  assert.equal(files.length, 1);
  assert.equal((await stat(join(directory, files[0]))).mode & 0o777, 0o600);
});
