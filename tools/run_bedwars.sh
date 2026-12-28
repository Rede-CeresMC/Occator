#!/usr/bin/env bash
# The BedWars example plugin played by bots, on its own server (port 19240, target/bedwars-run).
# tools/run_bedwars.sh            a small arena the test builds itself
# tools/run_bedwars.sh teams      four bots, two teams
# tools/run_bedwars.sh cheats       what a cheating client may try
# tools/run_bedwars.sh many [rounds] all the solo maps of this folder at once, 8 bots in each
# tools/run_bedwars.sh full [rounds] the same with every map in its biggest mode (144 bots)
# tools/run_bedwars.sh real [map] the arenas and maps of this folder (plugin_data/BedWars, worlds/)
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19240}
RUN=target/bedwars-run-$PORT
if [ "${1:-}" = full ]; then export BW_FULL=1; set -- many "${@:2}"; fi
BUILD=${CERES_BUILD:-target/release}
rm -rf "$RUN"
mkdir -p "$RUN"/plugins/{BedWars,Teste} "$RUN/plugin_data/BedWars" "$RUN/worlds"
cp "$BUILD/occator" "$RUN/ceres-bw"
cp -r data "$RUN/data"
for p in "plugins-exemplo/BedWars bedwars BedWars" "tools/plugin-teste plugin_teste Teste"; do
    read -r dir lib name <<<"$p"
    CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml"
    cp "$dir/plugin.yml" "$RUN/plugins/$name/"
    cp "target/plugin-build/wasm32-unknown-unknown/release/$lib.wasm" "$RUN/plugins/$name/plugin.wasm"
    if [ -d "$dir/mod" ]; then cp -r "$dir/mod" "$RUN/plugins/$name/"; fi
done
if [ "${1:-}" = real ]; then
    cp plugin_data/BedWars/arenas.json "$RUN/plugin_data/BedWars/"
    for w in "${2:-Bowser}"; do cp -r "worlds/$w" "$RUN/worlds/"; done
elif [ "${1:-}" = many ]; then
    cp plugin_data/BedWars/arenas.json "$RUN/plugin_data/BedWars/"
    python3 -I -c "import json; [print(a['world']) for a in json.load(open('plugin_data/BedWars/arenas.json'))['arenas'] if a['mode'] == 'solo' or '${BW_FULL:-}']" | sort -u | while read -r w; do cp -r "worlds/$w" "$RUN/worlds/"; done
else
    cp tools/bedwars_arena.json "$RUN/plugin_data/BedWars/arenas.json"
fi
echo '{"min_players": 2, "countdown": 20, "lobby_items": true, "rules": {}}' > "$RUN/plugin_data/BedWars/config.json"
echo BotBw1 > "$RUN/ops.txt"
for n in $(seq -w 0 199); do echo "Jog$n"; done >> "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=BedWars Test
server-port=$PORT
level-name=world
load-worlds=world
allow-unverified-ops=on
xbox-auth=off
view-distance=${BW_VIEW:-4}
max-players=300
spread-worlds=${CERES_SPREAD:-on}
EOF
(cd "$RUN" && exec ./ceres-bw > server.out 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done
status=0
TEST=tools/bedwars_test.py
if [ "${1:-}" = teams ]; then TEST=tools/bedwars_teams_test.py; fi
if [ "${1:-}" = many ]; then TEST=tools/bedwars_many_test.py; fi
if [ "${1:-}" = cheats ]; then TEST=tools/bedwars_cheats_test.py; fi
export SERVER_PID=$SERVER
CERES_PORT=$PORT python -I "$TEST" "$@" || status=1
if grep -E "bad packet|panicked|failed during|unknown item|\[BedWars\].*:" "$RUN/server.out"; then status=1; fi
exit $status
