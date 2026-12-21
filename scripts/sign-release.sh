#!/usr/bin/env bash
# Run after building, in the owner's signing environment. Never invoked by CI.
set -euo pipefail
: "${ANDROID_HOME:?Set ANDROID_HOME}"
: "${KOTOBA_KEYSTORE:?Absolute path to the owner keystore}"
: "${KOTOBA_ALIAS:?Set the signing alias}"
: "${KOTOBA_STORE_PASS:?Provide the keystore password through the environment}"
: "${KOTOBA_KEY_PASS:?Provide the key password through the environment}"
: "${KOTOBA_CERT_SHA256:?Set the expected release certificate SHA-256 fingerprint}"
cd "$(dirname "$0")/.."
[[ $KOTOBA_KEYSTORE = /* && -f $KOTOBA_KEYSTORE ]] || { echo "Missing absolute keystore path" >&2; exit 1; }
expected=$(printf '%s' "$KOTOBA_CERT_SHA256" | tr -d ':' | tr 'A-F' 'a-f')
[[ $expected =~ ^[a-f0-9]{64}$ ]] || { echo "Invalid release fingerprint" >&2; exit 1; }
apkdir=android/app/build/outputs/apk/release
unsigned=$apkdir/app-release-unsigned.apk
test -s "$unsigned" || { echo "Build the unsigned release first" >&2; exit 1; }
bt="$ANDROID_HOME/build-tools/34.0.0"
temp=$(mktemp -d "$apkdir/.sign.XXXXXX")
trap 'rm -rf "$temp"' EXIT
signed=$temp/kotoba.apk
"$bt/apksigner" sign --ks "$KOTOBA_KEYSTORE" --ks-key-alias "$KOTOBA_ALIAS" \
    --ks-pass env:KOTOBA_STORE_PASS --key-pass env:KOTOBA_KEY_PASS \
    --v4-signing-enabled false --out "$signed" "$unsigned"
unset KOTOBA_KEY_PASS KOTOBA_STORE_PASS
certs=$("$bt/apksigner" verify --print-certs "$signed")
if grep -qi 'Android Debug' <<< "$certs"; then
    echo "Refusing a debug signing certificate" >&2; exit 1
fi
actual=$(awk '/^Signer #[0-9]+ certificate SHA-256 digest:/ {print $NF}' <<< "$certs")
[[ $actual == "$expected" ]] || { echo "Unexpected signing certificate" >&2; exit 1; }
ABI=armeabi-v7a,arm64-v8a scripts/check-apk.sh "$signed" com.kotoba.ime
# Never silently replace a previously verified artifact.
out="$apkdir/kotoba-$(shasum -a 256 "$signed" | cut -c1-16).apk"
ln "$signed" "$out"
echo "Verified owner-signed APK at $out"
