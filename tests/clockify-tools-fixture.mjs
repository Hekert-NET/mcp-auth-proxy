// Fixture test of the MCP client verifier, not the gateway or Keycloak.
import http from 'node:http';
import assert from 'node:assert/strict';

const observed = [];
const server = http.createServer(async (req, res) => {
  try {
    assert.equal(req.method, 'POST');
    assert.equal(req.url, '/clockify');
    assert.equal(req.headers.authorization, 'Bearer dummy-test-bearer');
    const parts = [];
    for await (const part of req) parts.push(part);
    const input = JSON.parse(Buffer.concat(parts));
    observed.push(input.method);
    const payload = (result) => JSON.stringify({ jsonrpc: '2.0', id: input.id, result });
    if (input.method === 'initialize') {
      res.writeHead(200, { 'content-type': 'application/json', 'mcp-session-id': 'test-session' });
      res.end(payload({ protocolVersion: '2025-03-26' }));
      return;
    }
    assert.equal(req.headers['mcp-session-id'], 'test-session');
    assert.equal(req.headers['mcp-protocol-version'], '2025-03-26');
    if (input.method === 'notifications/initialized') {
      res.writeHead(202).end();
      return;
    }
    assert.equal(input.method, 'tools/list');
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    res.end('event: message\ndata: ' + payload({ tools: [{ name: 'mock_clockify_tool' }] }) + '\n\n');
  } catch {
    res.writeHead(500).end();
  }
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
try {
  process.argv[2] = 'http://127.0.0.1:' + server.address().port + '/clockify';
  process.env.CLOCKIFY_TEST_BEARER = 'dummy-test-bearer';
  process.env.CLOCKIFY_EXPECTED_TOOL = 'mock_clockify_tool';
  await import('./clockify-tools.mjs');
  assert.deepEqual(observed, ['initialize', 'notifications/initialized', 'tools/list']);
} finally {
  await new Promise((resolve) => server.close(resolve));
}
