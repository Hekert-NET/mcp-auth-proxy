#!/bin/bash
set -euo pipefail
id=$1; dest=$2
[[ "$id" =~ ^[0-9]+$ && ! -e "$dest" ]]
mkdir "$dest"
archive=$(mktemp)
trap 'rm -f "$archive"' EXIT
gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$id/zip" > "$archive"
# Extract only the fixed expected names. No path traversal or arbitrary scripts.
python3 - "$archive" "$dest" <<'PY'
import pathlib, sys, zipfile
expected = {"images.tar.gz", "bundle.tar.gz", "SHA256SUMS", "release.json", "tested.json"}
with zipfile.ZipFile(sys.argv[1]) as z:
    names = z.namelist()
    assert len(names) == len(set(names)) and set(names) <= expected
    for name in names:
        with z.open(name) as src, open(pathlib.Path(sys.argv[2]) / name, "wb") as out:
            import shutil
            shutil.copyfileobj(src, out)
PY
