import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import { auth } from '@modelcontextprotocol/sdk/client/auth.js';
import { createHash, randomUUID } from 'node:crypto';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { chmod, mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';

const scope = 'orchestration:read';
const allowed = new Set(['t3_environment_links', 't3_thread_list']);

export function endpoint(value) {
  const url = new URL(value);
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  if (!(url.protocol === 'https:' || (local && url.protocol === 'http:')) ||
      url.username || url.password || url.search || url.hash || url.pathname !== '/mcp')
    throw new Error('Expected an HTTPS or loopback MCP URL');
  return url;
}

// Restrict discovery, dynamic registration, refresh and requests to this T3 origin.
function boundedFetch(url, signal) {
  return (input, init = {}) => {
    if (new URL(input.url ?? input).origin !== url.origin) throw new Error('Unexpected origin');
    return fetch(input, { ...init, redirect: 'error',
      signal: init.signal ? AbortSignal.any([signal, init.signal]) : signal });
  };
}

async function credentials(url, directory, redirectUrl) {
  const dir = directory ?? join(process.env.XDG_STATE_HOME || join(homedir(), '.local', 'state'),
    'openmasterhub', 't3-machines');
  const file = join(dir, createHash('sha256').update(url.href).digest('hex') + '.json');
  let saved = {}, verifier;
  try {
    saved = JSON.parse(await readFile(file, 'utf8'));
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
  async function save() {
    await mkdir(dir, { recursive: true, mode: 0o700 });
    await chmod(dir, 0o700);
    const temp = file + '.' + randomUUID();
    await writeFile(temp, JSON.stringify(saved), { mode: 0o600, flag: 'wx' });
    await rename(temp, file);
  }
  const state = randomUUID();
  return {
    redirectUrl: redirectUrl ?? saved.redirectUrl,
    get clientMetadata() {
      return { client_name: 'OpenMasterHUB dashboard', redirect_uris: [this.redirectUrl],
        grant_types: ['authorization_code', 'refresh_token'], response_types: ['code'],
        token_endpoint_auth_method: 'none', scope };
    },
    state: () => state,
    // An explicit login binds registration to this callback port.
    clientInformation: () => saved.redirectUrl === (redirectUrl ?? saved.redirectUrl) ? saved.client : undefined,
    saveClientInformation: client => { saved = { client, redirectUrl: redirectUrl ?? saved.redirectUrl }; },
    tokens: () => saved.tokens,
    expires: () => saved.expires,
    saveTokens: async tokens => {
      if (tokens.scope && tokens.scope !== scope) throw new Error('Expected read-only access');
      saved.tokens = tokens;
      saved.expires = Date.now() + (tokens.expires_in ?? 3600) * 1000;
      await save();
    },
    saveCodeVerifier: value => { verifier = value; },
    codeVerifier: () => verifier,
    redirectToAuthorization() { throw new Error('Sign-in required'); },
    invalidateCredentials(kind) {
      if (kind === 'tokens' || kind === 'all') delete saved.tokens;
      if (kind === 'client' || kind === 'all') delete saved.client;
    },
  };
}

export async function login(url, directory, show = link => console.error('Open this URL and approve Read only:', link)) {
  const server = createServer();
  const signal = AbortSignal.timeout(300000);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  try {
    const callback = 'http://127.0.0.1:' + server.address().port + '/callback';
    const provider = await credentials(url, directory, callback);
    const options = { serverUrl: url, scope, fetchFn: boundedFetch(url, signal) };
    let link;
    provider.redirectToAuthorization = target => {
      if (target.origin !== url.origin || target.searchParams.get('scope') !== scope)
        throw new Error('Unexpected authorization request');
      link = target.href;
    };
    if (await auth(provider, options) === 'AUTHORIZED') return;
    const received = new Promise((resolve, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), { once: true });
      server.on('request', (req, res) => {
        let target;
        try { target = new URL(req.url, callback); } catch { /* reject below */ }
        if (req.method !== 'GET' || target?.pathname !== '/callback' ||
            target.searchParams.get('state') !== provider.state()) return res.writeHead(400).end();
        const code = target.searchParams.get('code');
        res.writeHead(200, { 'Content-Type': 'text/plain', 'Cache-Control': 'no-store' })
          .end('Return to the dashboard terminal to check the result.');
        if (code) resolve(code);
        else reject(new Error('Sign-in cancelled'));
      });
    });
    show(link);
    const authorizationCode = await received;
    if (await auth(provider, { ...options, authorizationCode }) !== 'AUTHORIZED')
      throw new Error('Sign-in incomplete');
  } finally {
    server.close();
    server.closeAllConnections();
  }
}

export function connect(url, { directory, timeout = 20000 } = {}) {
  const client = new Client({ name: 'openmasterhub-machines', version: '1' });
  const controller = new AbortController();
  const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(timeout)]);
  const fetchFn = boundedFetch(url, signal);
  let transport;
  async function discover() {
    const provider = await credentials(url, directory);
    if (!provider.tokens() || !provider.clientInformation()) throw new Error('Sign-in required');
    if (provider.expires() <= Date.now() + 30000) {
      if (!provider.tokens().refresh_token ||
          await auth(provider, { serverUrl: url, scope, fetchFn }) !== 'AUTHORIZED')
        throw new Error('Sign-in required');
    }
    transport = new StreamableHTTPClientTransport(url, {
      fetch: fetchFn, requestInit: { headers: { Authorization: 'Bearer ' + provider.tokens().access_token } },
    });
    await client.connect(transport, { signal });
    const names = new Set(), cursors = new Set();
    let cursor;
    do {
      if (cursors.has(cursor)) throw new Error('Repeated cursor');
      cursors.add(cursor);
      const page = await client.listTools({ cursor }, { signal });
      for (const tool of page.tools) names.add(tool.name);
      cursor = page.nextCursor;
    } while (cursor && ![...allowed].every(name => names.has(name)));
    return async (name, args) => {
      if (!allowed.has(name) || !names.has(name)) throw new Error('Unavailable tool');
      const result = await client.callTool({ name, arguments: args }, undefined, { signal });
      if (result.isError) throw new Error('MCP call failed');
      return result.structuredContent ?? JSON.parse(result.content[0].text);
    };
  }
  let closing = false;
  async function close() {
    if (closing) return;
    closing = true;
    if (transport?.sessionId && !signal.aborted) await transport.terminateSession().catch(() => {});
    controller.abort();
    await client.close();
  }
  return { discover, close };
}
