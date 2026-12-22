#!/usr/bin/env bash
# Fair bots and cheaters against the anti-cheat, on their own server (port 19280).
# CERES_PROTOCOL=2193|2225|2259 picks the client version.
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19280}
RUN=target/ac-run-$PORT
BUILD=${CERES_BUILD:-target/release}
rm -rf "$RUN"
mkdir -p "$RUN"/plugins/Teste 
cp "$BUILD/occator" "$RUN/ceres-ac"
cp -r data "$RUN/data"
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-teste/Cargo.toml
cp tools/plugin-teste/plugin.yml "$RUN/plugins/Teste/"
cp target/plugin-build/wasm32-unknown-unknown/release/plugin_teste.wasm "$RUN/plugins/Teste/plugin.wasm"
echo BotAdmin > "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=Anti-cheat Test
server-port=$PORT
level-name=world
allow-unverified-ops=on
xbox-auth=off
view-distance=6
survival=off
gamemode=survival
anticheat=alert
spawn-animals=off
spawn-monsters=off
EOF
start() {
    (cd "$RUN" && exec ./ceres-ac > "$1" 2>&1) &
    SERVER=$!
    for _ in $(seq 1 100); do grep -q "Done" "$RUN/$1" 2>/dev/null && break; sleep 0.1; done
}
trap 'kill $SERVER 2>/dev/null || true' EXIT
status=0
start server.out
CERES_LOG=$RUN/server.out CERES_PORT=$PORT python -I tools/anticheat_test.py || status=1
if grep -E "bad packet|panicked" "$RUN/server.out"; then status=1; fi
[ $status -eq 0 ] && echo "ANTICHEAT PASSED" || echo "ANTICHEAT FAILED"
exit $status
