"""Private, single-profile loopback MCP worker. No web login or public listener."""
from __future__ import annotations

import argparse
import hmac
import os
import re
import secrets
import stat
from pathlib import Path

import uvicorn
from starlette.responses import Response

from nmbrs_ess import AccessError, build_mcp, config, own_dir

KEY_HEADER = b'x-nmbrs-worker-key'
KEY_PATTERN = re.compile(rb'[A-Za-z0-9_-]{43}')


def read_key(path: Path) -> bytes:
    """Use a dedicated local credential, never a portal password or cookies."""
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o600:
            raise AccessError('Worker-sleutel moet een privébestand zijn (chmod 600).')
        key = stream.read(80).rstrip(b'\n')
    if not KEY_PATTERN.fullmatch(key):
        raise AccessError('Ongeldige worker-sleutel.')
    return key


def initialize_key(path: Path) -> None:
    """Generate once, no printed secret, no overwrite and no symlink following."""
    own_dir(path.parent)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, 'wb') as stream:
        stream.write(secrets.token_urlsafe(32).encode('ascii') + b'\n')


class KeyGate:
    """Authenticate before MCP parsing; reject browser clients and all other routes."""
    def __init__(self, app, key: bytes):
        if not KEY_PATTERN.fullmatch(key):
            raise ValueError('Invalid worker key')
        self.app, self.key = app, key

    async def __call__(self, scope, receive, send):
        if scope['type'] == 'lifespan':
            return await self.app(scope, receive, send)
        if scope['type'] != 'http':
            if scope['type'] == 'websocket':
                await send({'type': 'websocket.close', 'code': 1008})
            return
        pairs = scope.get('headers', [])
        values = [value for name, value in pairs if name.lower() == KEY_HEADER]
        if len(values) != 1 or not hmac.compare_digest(values[0], self.key):
            return await Response(status_code=401, headers={'Cache-Control': 'no-store'})(scope, receive, send)
        if any(name.lower() in (b'origin', b'cookie', b'authorization') for name, _ in pairs):
            return await Response(status_code=403, headers={'Cache-Control': 'no-store'})(scope, receive, send)
        if scope.get('path') != '/mcp' or scope.get('query_string'):
            return await Response(status_code=404, headers={'Cache-Control': 'no-store'})(scope, receive, send)
        if scope.get('method') != 'POST':
            return await Response(status_code=405, headers={'Allow': 'POST', 'Cache-Control': 'no-store'})(scope, receive, send)
        async def no_store(message):
            if message['type'] == 'http.response.start':
                headers = [(n,v) for n,v in message.get('headers', []) if n.lower() != b'cache-control']
                message = dict(message, headers=headers + [(b'cache-control', b'no-store')])
            await send(message)
        # Do not expose the worker token to the underlying MCP app.
        scope = dict(scope, headers=[(n,v) for n,v in pairs if n.lower() != KEY_HEADER])
        return await self.app(scope, receive, no_store)


def create_app(profile: Path, config_path: Path, key: bytes):
    return KeyGate(build_mcp(profile, config_path, private_http=True).streamable_http_app(), key)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('command', choices=['init-key', 'serve'])
    p.add_argument('--key-file', type=Path, required=True)
    p.add_argument('--profile', type=Path, required=True)
    p.add_argument('--config', type=Path, required=True)
    p.add_argument('--port', type=int, default=8765)
    args = p.parse_args()
    if args.command == 'init-key':
        initialize_key(args.key_file)
        return
    # Fail closed if no live-verified private configuration is present.
    config(args.config)
    own_dir(args.profile)
    app = create_app(args.profile, args.config, read_key(args.key_file))
    uvicorn.run(app, host='127.0.0.1', port=args.port, access_log=False,
                proxy_headers=False, log_level='warning', ws='none', server_header=False)


if __name__ == '__main__':
    main()
