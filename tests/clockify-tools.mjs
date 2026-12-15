// Positive MCP test for a disposable gateway/Clockify setup after OAuth login.
// Supply the short-lived integration bearer via the runner's secret environment.
// Never use a production account or provider key in CI.
import assert from 'node:assert/strict';

const endpoint = new URL(process.argv[2] || 'https://localhost:18443/clockify');
if (!['localhost', '127.0.0.1'].includes(endpoint.hostname)) {
  throw new Error('Use an isolated local test gateway');
}
const token = process.env.CLOCKIFY_TEST_BEARER;
if (!token) throw new Error('Missing Clockify test bearer');
const headers = {
  authorization: 'Bearer ' + token,
  accept: 'application/json, text/event-stream',
  'content-type': 'application/json',
};
let sessionId;
let protocolVersion;

async function rpc(method, id, params) {
  const request = { jsonrpc: '2.0', method };
  if (id !== undefined) request.id = id;
  if (params !== undefined) request.params = params;
  const response = await fetch(endpoint, {
    method: 'POST',
    headers: {
      ...headers,
      ...(sessionId ? { 'mcp-session-id': sessionId } : {}),
      ...(protocolVersion ? { 'mcp-protocol-version': protocolVersion } : {}),
    },
    body: JSON.stringify(request),
    redirect: 'error',
    signal: AbortSignal.timeout(10000),
  });
  assert.equal(response.status, id === undefined ? 202 : 200, method + ' HTTP status');
  if (id === undefined) return response.body?.cancel();
  if (method === 'initialize') sessionId = response.headers.get('mcp-session-id');
  let message;
  if (response.headers.get('content-type')?.includes('text/event-stream')) {
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    let buffer = '';
    try {
      while (!message) {
        const { value = '', done } = await reader.read();
        buffer += value;
        const events = buffer.split(/\r?\n\r?\n/);
        buffer = events.pop();
        for (const event of events) {
          const data = event.split(/\r?\n/).filter(line => line.startsWith('data:'))
            .map(line => line.slice(5).trimStart()).join('\n');
          if (data) {
            const item = JSON.parse(data);
            if (item.id === id) { message = item; break; }
          }
        }
        if (done) break;
      }
    } finally { await reader.cancel(); }
  } else {
    message = await response.json();
  }
  assert.ok(message, method + ' response was missing');
  assert.equal(message.id, id, method + ' response ID');
  assert.ok(message.result && !message.error, method + ' did not succeed');
  return message.result;
}

const initialized = await rpc('initialize', 1, {
  protocolVersion: '2025-03-26',
  capabilities: {},
  clientInfo: { name: 'clockify-integration-test', version: '1' },
});
protocolVersion = initialized.protocolVersion;
assert.ok(typeof protocolVersion === 'string' && protocolVersion.length > 0);
await rpc('notifications/initialized');
const { tools } = await rpc('tools/list', 2, {});
assert.ok(Array.isArray(tools) && tools.length > 0, 'No tools discovered');
if (process.env.CLOCKIFY_EXPECTED_TOOL) {
  assert.ok(tools.some(tool => tool.name === process.env.CLOCKIFY_EXPECTED_TOOL), 'Mock tool not discovered');
}
console.log('Clockify initialize and tool discovery verified.');
