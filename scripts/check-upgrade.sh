#!/usr/bin/env bash
# Guard beta updates intended to retain the original recognizer and models.
set -euo pipefail
test "$#" -eq 2 || { echo "Usage: scripts/check-upgrade.sh OLD.apk NEW.apk" >&2; exit 2; }
bt="$ANDROID_HOME/build-tools/34.0.0"
fingerprints() {
    "$bt/apksigner" verify --print-certs "$1" | awk '/certificate SHA-256 digest:/ {print $NF}' | sort
}
old=$(fingerprints "$1")
new=$(fingerprints "$2")
[[ -n "$old" && "$old" == "$new" ]] || { echo "Signing certificate changed" >&2; exit 1; }
python3 - "$bt/aapt" "$1" "$2" <<'PY'
from hashlib import sha256
import re
import subprocess
import sys
from zipfile import ZipFile

_, aapt, old, new = sys.argv

def identity(path):
    info = subprocess.check_output([aapt, "dump", "badging", path], text=True)
    match = re.search(r"package: name='([^']+)' versionCode='([0-9]+)'", info)
    if not match:
        raise SystemExit(f"Package details unavailable for {path}")
    return match[1], int(match[2])

def payload(path):
    result = {}
    with ZipFile(path) as apk:
        for name in apk.namelist():
            if name.startswith(("lib/", "assets/models/")) and not name.endswith("/"):
                digest = sha256()
                with apk.open(name) as f:
                    for data in iter(lambda: f.read(1024 * 1024), b""):
                        digest.update(data)
                result[name] = digest.digest()
    return result

a, b = identity(old), identity(new)
if a[0] != b[0] or b[1] <= a[1]:
    raise SystemExit(f"Not a newer version of the same package: {a} to {b}")
before, after = payload(old), payload(new)
if before != after or not all(any(k.startswith(prefix) for k in before) for prefix in ("lib/", "assets/models/")):
    raise SystemExit("Different or empty speech payload")
print(f"{a[0]} {a[1]} -> {b[1]}: matching signer and {len(before)} identical native/model files.")
PY
