#!/usr/bin/env bash
# The exact model exports and Android runtime used to validate this version.
set -euo pipefail
cd "$(dirname "$0")/.."
checks=scripts/assets.sha256
if [[ $# -gt 0 ]]; then
    awk -v name="$1" '$2 == name {print}' "$checks" | shasum -a 256 -c -
else
    shasum -a 256 -c "$checks"
fi
