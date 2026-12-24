#!/usr/bin/env bash
# Logins that come through a proxy (WaterdogPE extras), and what somebody who is not behind it may forge.
set -euo pipefail
cd "$(dirname "$0")/.."
BUILD=${CERES_BUILD:-target/release}; PORT=${CERES_PORT:-19246}; RUN=target/proxy-run; rm -rf "$RUN"; status=0
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-teste/Cargo.toml
for trusted in 127.0.0.1 ""; do
    rm -rf "$RUN"; mkdir -p "$RUN/plugins/Teste"; cp "$BUILD/occator" "$RUN/ceres-proxy"; cp -r data "$RUN/data"
    cp tools/plugin-teste/plugin.yml "$RUN/plugins/Teste/"; cp target/plugin-build/wasm32-unknown-unknown/release/plugin_teste.wasm "$RUN/plugins/Teste/plugin.wasm"
    printf 'server-port=%s\nlevel-name=world\nxbox-auth=%s\nallow-unverified-ops=on\nview-distance=3\nproxies=%s\n' "$PORT" "$([ -n "$trusted" ] && echo on || echo off)" "$trusted" > "$RUN/server.properties"
    echo Chefe > "$RUN/ops.txt"; printf '203.0.113.77|teste\n' > "$RUN/banned-ips.txt"
    (cd "$RUN" && exec ./ceres-proxy > server.out 2>&1) & SERVER=$!
    trap 'kill $SERVER 2>/dev/null || true' EXIT
    for _ in $(seq 100); do grep -q Done "$RUN/server.out" && break; sleep .1; done
    CERES_PORT=$PORT python -I tools/proxy_test.py "$trusted" "$RUN/server.out" || status=1
    kill $SERVER; wait $SERVER 2>/dev/null || true
    if grep -E "panicked|bad packet" "$RUN/server.out"; then status=1; fi
done
exit $status
