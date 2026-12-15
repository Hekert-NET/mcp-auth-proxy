#!/bin/bash
set -euo pipefail
# Hash tracked source, Compose, tests and pipeline definitions. Only the explicit
# deployment request marker is excluded: changing it must not rebuild the app.
git ls-tree -r -z HEAD -- . ':!.hnet-deploy-request' | sha256sum | cut -d' ' -f1
