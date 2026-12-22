#!/usr/bin/env bash
# The example mod (mods-exemplo/Rubi) tried by a bot, on its own server (port 19270).
# CERES_PROTOCOL=2193|2225|2259 picks the client version.
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19270}
RUN=target/mods-run-$PORT
BUILD=${CERES_BUILD:-target/release}
rm -rf "$RUN"
mkdir -p "$RUN"/plugins/Teste "$RUN/mods"
cp "$BUILD/occator" "$RUN/ceres-mods"
cp -r data "$RUN/data"
cp -r mods-exemplo/Rubi "$RUN/mods/"
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-teste/Cargo.toml
cp tools/plugin-teste/plugin.yml "$RUN/plugins/Teste/"
cp target/plugin-build/wasm32-unknown-unknown/release/plugin_teste.wasm "$RUN/plugins/Teste/plugin.wasm"
echo BotMods > "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=Mods Test
server-port=$PORT
level-name=world
allow-unverified-ops=on
xbox-auth=off
view-distance=4
survival=on
spawn-animals=off
spawn-monsters=off
EOF
start() {
    (cd "$RUN" && exec ./ceres-mods > "$1" 2>&1) &
    SERVER=$!
    for _ in $(seq 1 100); do grep -q "Done" "$RUN/$1" 2>/dev/null && break; sleep 0.1; done
}
trap 'kill $SERVER 2>/dev/null || true' EXIT
status=0
start server.out
CERES_PORT=$PORT python -I tools/mods_test.py || status=1
# what the mod added must still be there after a restart
kill $SERVER; wait $SERVER 2>/dev/null || true
start server2.out
CERES_PORT=$PORT python -I tools/mods_test.py check || status=1
if grep -E "bad packet|panicked|unknown item|\[Mods\] Rubi: " "$RUN"/server*.out | grep -v "items,"; then status=1; fi
[ $status -eq 0 ] && echo "MODS PASSED" || echo "MODS FAILED"
exit $status
