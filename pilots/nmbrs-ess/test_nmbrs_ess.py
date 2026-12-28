import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import AsyncMock, MagicMock
from playwright.async_api import async_playwright
import os
import shutil
from nmbrs_ess import AccessError, build_mcp, config, own_dir, read_verified_page, trusted_origin

CHROME = '/usr/bin/chromium' if os.path.isfile('/usr/lib/chromium/chromium') else shutil.which('google-chrome')
ORIGIN = 'https://fixture.nmbrsapp.com'
CONF = {'origin': ORIGIN, 'identity_selector': '#identity', 'identity_text': 'Own employee',
        'pages': {'verlofsaldo': {'path': '/leave', 'ready': 'h1', 'rows': 'tr.data'}}}

class Tests(unittest.IsolatedAsyncioTestCase):
    def test_origins(self):
        self.assertEqual(trusted_origin(ORIGIN+'/leave'), ORIGIN)
        for bad in ['http://fixture.nmbrsapp.com', 'https://nmbrsapp.com.evil.example', 'https://evil.example', 'https://x@nmbrsapp.com', 'https://nmbrsapp.com:8080']:
            with self.assertRaises(AccessError): trusted_origin(bad)

    def test_profile_and_config(self):
        with tempfile.TemporaryDirectory() as temp:
            p = Path(temp)/'profile'
            own_dir(p)
            self.assertEqual(p.stat().st_mode & 0o777, 0o700)
            p.chmod(0o755)
            with self.assertRaises(AccessError): own_dir(p)
            f = Path(temp)/'config.json'
            f.write_text(json.dumps(CONF)); f.chmod(0o600)
            self.assertEqual(config(f), CONF)
            f.chmod(0o644)
            with self.assertRaises(AccessError): config(f)

    async def test_only_read_tools(self):
        app = build_mcp(Path('/unused/profile'), Path('/unused/config'))
        tools = await app.list_tools()
        self.assertEqual(len(tools), 6)
        self.assertTrue(all(t.annotations.readOnlyHint and not t.annotations.destructiveHint for t in tools))
        self.assertNotIn('nmbrs_verlof_aanvragen', [t.name for t in tools])

    async def test_mock_reads_own_visible_rows(self):
        def item(value, visible=True):
            x = MagicMock()
            x.count = AsyncMock(return_value=1)
            x.is_visible = AsyncMock(return_value=visible)
            x.inner_text = AsyncMock(return_value=value)
            x.wait_for = AsyncMock()
            return x
        identity = item('Own employee')
        rows = MagicMock()
        rows.count = AsyncMock(return_value=2)
        rows.nth.side_effect = [item('0.70 hours'), item('hidden', False)]
        page = MagicMock(url=ORIGIN+'/leave')
        page.goto = AsyncMock()
        page.locator.side_effect = lambda name: {'#identity': identity, 'h1': item('Leave'), 'tr.data': rows}[name]
        got = await read_verified_page(page, CONF, 'verlofsaldo')
        self.assertEqual(got['zichtbare_rijen'], ['0.70 hours'])
        self.assertFalse(got['volledig'])
        wrong = dict(CONF, identity_text='Someone else')
        with self.assertRaises(AccessError): await read_verified_page(page, wrong, 'verlofsaldo')
        with self.assertRaises(AccessError): await read_verified_page(page, CONF, 'jaaropgaven')
        page.goto.assert_awaited_with(ORIGIN+'/leave', wait_until='domcontentloaded', timeout=20000)

    @unittest.skipUnless(CHROME, 'Chromium binary not installed')
    async def test_browser_reads_own_visible_rows(self):
        async with async_playwright() as p:
            b = await p.chromium.launch(executable_path=CHROME, args=['--no-sandbox'])
            try:
                page = await b.new_page()
                seen = []
                async def fake(route):
                    seen.append((route.request.method, route.request.url))
                    await route.fulfill(status=200, content_type='text/html', body='''<span id="identity">Own employee</span><h1>Leave</h1><table><tr class="data"><td>0.70 hours</td></tr><tr class="data" hidden><td>Hidden</td></tr></table>''')
                await page.route('**/*', fake)
                data = await read_verified_page(page, CONF, 'verlofsaldo')
                self.assertEqual(data['zichtbare_rijen'], ['0.70 hours'])
                self.assertFalse(data['volledig'])
                wrong = dict(CONF, identity_text='Other employee')
                with self.assertRaises(AccessError): await read_verified_page(page, wrong, 'verlofsaldo')
                self.assertTrue(all(method == 'GET' and url.startswith(ORIGIN+'/') for method,url in seen))
                with self.assertRaises(AccessError): await read_verified_page(page, CONF, 'loonstroken')
            finally:
                await b.close()

if __name__ == '__main__': unittest.main()
