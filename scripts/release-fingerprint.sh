#!/bin/bash
set -euo pipefail
# Hash tracked source and release/test definitions; exclude only the explicit
# deployment marker. Use NUL-delimited tree entries (ls-tree does not support
# exclusion pathspec magic).
git ls-tree -r -z HEAD | python3 -c 'import sys; entries=sys.stdin.buffer.read().split(b"\0"); sys.stdout.buffer.write(b"".join(e+b"\0" for e in entries if e and e.split(b"\t",1)[1]!=b".hnet-deploy-request"))' | sha256sum | cut -d' ' -f1
