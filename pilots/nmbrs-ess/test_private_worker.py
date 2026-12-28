import tempfile
import tomllib
import unittest
from pathlib import Path


import httpx
from starlette.responses import Response

from nmbrs_ess import AccessError
from private_worker import KeyGate, create_app, initialize_key, read_key

KEY = b'A' * 43
HEADERS = {'x-nmbrs-worker-key': KEY.decode(), 'accept': 'application/json, text/event-stream'}


class PrivateWorkerTests(unittest.IsolatedAsyncioTestCase):
    def test_gateway_manifest_fail_closed(self):
        manifest = Path(__file__).resolve().parents[2]/"integrations/nmbrs/manifest.toml"
        parsed = tomllib.loads(manifest.read_text())
        self.assertFalse(parsed["integration"]["enabled"])
        self.assertEqual(len(parsed["integration"]["allowed_tools"]), 6)
        self.assertTrue(parsed["upstream"]["url"].startswith("https://nmbrs-worker.invalid/"))

    def test_key_private_write_once(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)/'key'
            initialize_key(path)
            self.assertEqual(len(read_key(path)), 43)
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            with self.assertRaises(FileExistsError): initialize_key(path)
            path.chmod(0o644)
            with self.assertRaises(AccessError): read_key(path)
            path.chmod(0o600)
            link = Path(temp)/'link'; link.symlink_to(path)
            with self.assertRaises(OSError): read_key(link)

    async def test_boundary(self):
        called = []
        async def upstream(scope, receive, send):
            called.append(scope['headers'])
            await Response('ok')(scope, receive, send)
        app = KeyGate(upstream, KEY)
        async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url='http://127.0.0.1:8765') as client:
            for headers in ({}, {'x-nmbrs-worker-key': 'wrong'}, [('x-nmbrs-worker-key',KEY.decode()),('x-nmbrs-worker-key',KEY.decode())]):
                self.assertEqual((await client.post('/mcp', headers=headers)).status_code,401)
            self.assertEqual((await client.post('/mcp?x=1', headers=HEADERS)).status_code,404)
            self.assertEqual((await client.get('/mcp', headers=HEADERS)).status_code,405)
            self.assertEqual((await client.post('/login', headers=HEADERS)).status_code,404)
            self.assertEqual((await client.post('/mcp', headers={**HEADERS,'origin':'https://example.test'})).status_code,403)
            self.assertEqual((await client.post('/mcp', headers={**HEADERS,'cookie':'token=x'})).status_code,403)
            self.assertEqual(called,[])
            got = await client.post('/mcp', headers=HEADERS)
            self.assertEqual(got.status_code,200)
            self.assertEqual(got.headers['cache-control'],'no-store')
            self.assertFalse(any(n==b'x-nmbrs-worker-key' for n,_ in called[0]))

    async def test_real_mcp_transport_lists_only_read_tools(self):
        app = create_app(Path('/unused/profile'),Path('/unused/config'),KEY)
        async with app.app.router.lifespan_context(app.app):
            async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url='http://127.0.0.1:8765') as client:
                request = {'jsonrpc':'2.0','id':1,'method':'initialize','params':{'protocolVersion':'2025-06-18','capabilities':{},'clientInfo':{'name':'synthetic','version':'1'}}}
                result = await client.post('/mcp',headers=HEADERS,json=request)
                self.assertEqual(result.status_code,200,result.text)
                self.assertIn('result',result.json())
                result = await client.post('/mcp',headers=HEADERS,json={'jsonrpc':'2.0','id':2,'method':'tools/list'})
                self.assertEqual(result.status_code,200,result.text)
                tools = result.json()['result']['tools']
                self.assertEqual(len(tools),6)
                self.assertTrue(all(t['annotations']['readOnlyHint'] for t in tools))
                self.assertNotIn('nmbrs_verlof_aanvragen',[t['name'] for t in tools])
                result = await client.post('/mcp',headers=HEADERS,json={'jsonrpc':'2.0','id':3,'method':'tools/call','params':{'name':'nmbrs_verlofsaldo_ophalen','arguments':{}}})
                self.assertTrue(result.json()['result']['isError'])


if __name__=='__main__': unittest.main()
