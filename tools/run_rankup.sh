#!/usr/bin/env bash
# The Rankup example plugin played by bots, on its own server (port 19260, target/rankup-run).
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19260}
RUN=target/rankup-run-$PORT
BUILD=${CERES_BUILD:-target/release}
rm -rf "$RUN"
mkdir -p "$RUN"/plugins/{Rankup,Teste} "$RUN/plugin_data" "$RUN/worlds"
cp "$BUILD/occator" "$RUN/ceres-rankup"
cp -r data "$RUN/data"
for p in "plugins-exemplo/Rankup rankup Rankup" "tools/plugin-teste plugin_teste Teste"; do
    read -r dir lib name <<<"$p"
    CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml"
    cp "$dir/plugin.yml" "$RUN/plugins/$name/"
    cp "target/plugin-build/wasm32-unknown-unknown/release/$lib.wasm" "$RUN/plugins/$name/plugin.wasm"
done
echo BotRk1 > "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=Rankup Test
server-port=$PORT
level-name=world
load-worlds=world
allow-unverified-ops=on
xbox-auth=off
view-distance=4
EOF
(cd "$RUN" && exec ./ceres-rankup > server.out 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done
status=0
CERES_PORT=$PORT python -I tools/rankup_test.py || status=1
if grep -E "bad packet|panicked|unknown item|\[Rankup\].*:" "$RUN/server.out"; then status=1; fi
# a plain kill (systemd, docker stop) must save everything too
kill $SERVER; wait $SERVER 2>/dev/null || true
grep -q '"plot": 0' "$RUN/plugin_data/Rankup/contas.json" || { echo "  FAIL accounts lost on SIGTERM"; status=1; }
exit $status
