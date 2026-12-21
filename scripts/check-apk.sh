#!/usr/bin/env bash
# Fail the build if the installed payload would be missing speech assets.
set -euo pipefail
apk="${1:?APK path required}"
package="${2:-com.kotoba.ime.beta}"
bt="$ANDROID_HOME/build-tools/34.0.0"
"$bt/apksigner" verify --verbose "$apk"
"$bt/zipalign" -c 4 "$apk"
badging=$("$bt/aapt" dump badging "$apk")
grep -F "package: name='$package'" <<< "$badging"
if grep -q 'instrumentation' <<< "$("$bt/aapt" dump xmltree "$apk" AndroidManifest.xml)"; then
    echo "Test instrumentation in installable build" >&2; exit 1
fi
if grep -q 'application-debuggable' <<< "$badging"; then
    echo "Unexpected debuggable APK" >&2; exit 1
fi
permissions=$("$bt/aapt" dump permissions "$apk" | grep 'uses-permission')
[[ "$permissions" == "uses-permission: name='android.permission.RECORD_AUDIO'" ]] || {
    echo "Unexpected permissions: $permissions" >&2; exit 1
}
python3 - "$apk" "${ABI:-armeabi-v7a,arm64-v8a}" "$(dirname "$0")/assets.sha256" <<'PY'
import hashlib, struct, sys, zipfile
from pathlib import Path
with zipfile.ZipFile(sys.argv[1]) as apk:
    abis = set(sys.argv[2].split(','))
    expected = {f'lib/{abi}/lib{name}.so' for abi in abis for name in ('kotoba_core', 'onnxruntime')}
    actual = {p for p in apk.namelist() if p.startswith('lib/') and p.endswith('.so')}
    if expected != actual:
        sys.exit(f'Unexpected native library set: {expected ^ actual}')
    for name in expected:
        with apk.open(name) as f:
            header = f.read(64)
            machine = int.from_bytes(header[18:20], 'little')
            if header[:4] != b'\x7fELF' or machine != (183 if '/arm64-v8a/' in name else 40):
                sys.exit(f'Wrong native architecture: {name}')
            if machine == 183:
                # Validate every ELF64 PT_LOAD segment for 16 KiB devices.
                offset = struct.unpack_from('<Q', header, 32)[0]
                size, count = struct.unpack_from('<HH', header, 54)
                f.seek(offset)
                for _ in range(count):
                    entry = f.read(size)
                    kind = struct.unpack_from('<I', entry)[0]
                    alignment = struct.unpack_from('<Q', entry, 48)[0]
                    if kind == 1 and alignment < 16384:
                        sys.exit(f'Unaligned ARM64 segment: {name}')
    for line in Path(sys.argv[3]).read_text().splitlines():
        digest, path = line.split()
        if path.startswith('kotoba-core/tests/fixtures/'):
            if hashlib.sha256(apk.read('assets/' + Path(path).name)).hexdigest() != digest:
                sys.exit(f'Fixture mismatch: {path}')
            continue
        if not path.startswith('models/') or '.int8.' in path:
            continue
        name = 'assets/' + path.replace('/moonshine-tiny/', '/moonshine-tiny-fp32/')
        h = hashlib.sha256()
        with apk.open(name) as f:
            for part in iter(lambda: f.read(1024 * 1024), b''):
                h.update(part)
        if h.hexdigest() != digest:
            sys.exit(f'Model mismatch: {name}')
    for path in ('LICENSE', 'THIRD_PARTY.md', 'transcribe-rs-LICENSE'):
        if not apk.read('assets/notices/' + path):
            sys.exit(f'Empty notice: {path}')
    print('Native libraries, models, replay clips and notices verified.')
PY
shasum -a 256 "$apk"
