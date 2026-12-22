#!/usr/bin/env bash
# A crowd of bots fighting in the Practice example: tools/run_load.sh [bots] [seconds] (port 19255).
# tools/run_load.sh churn [seconds]: players coming and going, looking for leaks.
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19255}
RUN=target/load-run-$PORT
BUILD=${CERES_BUILD:-target/release}
rm -rf "$RUN"
mkdir -p "$RUN"/plugins/{Practice,Teste} "$RUN/plugin_data" "$RUN/worlds"
cp "$BUILD/occator" "$RUN/ceres-practice"
cp -r data "$RUN/data"
for p in "plugins-exemplo/Practice practice Practice" "tools/plugin-teste plugin_teste Teste"; do
    read -r dir lib name <<<"$p"
    CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml"
    cp "$dir/plugin.yml" "$RUN/plugins/$name/"
    cp "target/plugin-build/wasm32-unknown-unknown/release/$lib.wasm" "$RUN/plugins/$name/plugin.wasm"
done
echo BotPr1 > "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=Practice Test
server-port=$PORT
level-name=world
load-worlds=world
allow-unverified-ops=on
xbox-auth=off
view-distance=8
max-players=500
EOF
(cd "$RUN" && CERES_PROFILE=1 exec ./ceres-practice > server.out 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done
status=0
TEST=load
if [ "${1:-}" = churn ]; then TEST=churn; shift; set -- 24 "${1:-120}"; fi
CERES_PORT=$PORT python -I tools/${TEST}_test.py "${1:-50}" "${2:-20}" $SERVER || status=1
if grep -E "bad packet|panicked|unknown item|\[Practice\].*:" "$RUN/server.out"; then status=1; fi
grep "\[Prof" "$RUN/server.out" | tail -3 || true
exit $status
