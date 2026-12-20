import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';

// One stdio session per refresh. Never relay child output or MCP error details.
export function connect(command = 't3', args = ['mcp'], timeout = 15000) {
  const child = spawn(command, args, { stdio: ['pipe', 'pipe', 'ignore'] });
  const lines = createInterface({ input: child.stdout });
  const pending = new Map();
  let sequence = 0, closed = false;
  const deadline = setTimeout(close, timeout);
  function close() {
    if (closed) return;
    closed = true;
    clearTimeout(deadline);
    lines.close();
    child.stdin.destroy();
    child.stdout.destroy();
    if (child.pid && child.exitCode === null) child.kill('SIGKILL');
    for (const { reject } of pending.values()) reject(new Error('MCP unavailable'));
    pending.clear();
  }
  child.on('error', close);
  child.stdin.on('error', close);
  lines.on('error', close);
  lines.on('close', close);
  function write(message) {
    child.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n');
  }
  lines.on('line', line => {
    if (closed || !line.trim()) return;
    try {
      const message = JSON.parse(line);
      if (message.jsonrpc !== '2.0') return close();
      const { id, method, result } = message;
      if (id == null) return;
      if (method) {
        write(method === 'ping' ? { id, result: {} }
          : { id, error: { code: -32601, message: 'Unsupported method' } });
        return;
      }
      const request = pending.get(id);
      if (!request) return;
      pending.delete(id);
      if (message.error || !result || result.isError) request.reject(new Error('MCP call failed'));
      else request.resolve(result);
    } catch {
      close();
    }
  });
  async function request(method, params) {
    if (closed) throw new Error('MCP closed');
    const id = ++sequence;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      write({ id, method, params });
    });
  }
  async function discover() {
    const { protocolVersion } = await request('initialize', {
      protocolVersion: '2025-06-18', capabilities: {},
      clientInfo: { name: 'openmasterhub-machines', version: '1' },
    });
    if (!['2024-11-05', '2025-03-26', '2025-06-18', '2025-11-25'].includes(protocolVersion))
      throw new Error('Unsupported MCP version');
    write({ method: 'notifications/initialized' });
    const names = new Set();
    let cursor;
    do {
      const page = await request('tools/list', { cursor });
      for (const tool of page.tools) names.add(tool.name);
      cursor = page.nextCursor;
    } while (cursor);
    return async (name, args) => {
      if (!names.has(name)) throw new Error('Missing tool');
      const result = await request('tools/call', { name, arguments: args });
      return result.structuredContent ?? JSON.parse(result.content[0].text);
    };
  }
  return { discover, close };
}
