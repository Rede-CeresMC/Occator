#!/usr/bin/env bash
# Runs the bot tests against a separate server instance (port 19140, its own fresh flat world in
# target/test-run) so a server people are playing on is never touched.
set -euo pipefail
cd "$(dirname "$0")/.."

# CERES_TEST_PART=2/4: only that part of the tests, on its own port and folder (see run_tests_parallel.sh)
PART=${CERES_TEST_PART:-1/1}
PART_N=${PART%/*}
PARTS=${PART#*/}
PORT=19140
RUN=target/test-run
if [ "$PARTS" -gt 1 ]; then
    PORT=$((19140 + PART_N * 10))
    RUN=target/test-run-$PART_N
fi
stop_server() {
    # kill only the test copy; on Windows `kill` does not reach the native process
    if command -v taskkill >/dev/null 2>&1; then taskkill //IM ceres-test.exe //F >/dev/null 2>&1 || true
    else kill "${SERVER:-}" 2>/dev/null || true; fi
    sleep 0.5
}
stop_server
rm -rf "$RUN"
mkdir -p "$RUN"
# CERES_BUILD=<folder> forces a build folder (e.g. target/work while target/release is locked by a running server)
if [ -n "${CERES_BUILD:-}" ]; then
    if [ -f "$CERES_BUILD/occator.exe" ]; then cp "$CERES_BUILD/occator.exe" "$RUN/ceres-test.exe"; EXE=./ceres-test.exe
    else cp "$CERES_BUILD/occator" "$RUN/ceres-test"; EXE=./ceres-test; fi
elif [ -f target/debug/occator.exe ] && { [ ! -f target/release/occator.exe ] || [ target/debug/occator.exe -nt target/release/occator.exe ]; }; then cp target/debug/occator.exe "$RUN/ceres-test.exe"; EXE=./ceres-test.exe
elif [ -f target/release/occator.exe ]; then cp target/release/occator.exe "$RUN/ceres-test.exe"; EXE=./ceres-test.exe
elif [ -f target/debug/occator ] && { [ ! -f target/release/occator ] || [ target/debug/occator -nt target/release/occator ]; }; then cp target/debug/occator "$RUN/ceres-test"; EXE=./ceres-test
else cp target/release/occator "$RUN/ceres-test"; EXE=./ceres-test; fi
cp -r data "$RUN/data"
# a resource pack (a folder, zipped by the server) big enough to need several chunks
mkdir -p "$RUN/resource_packs/TestPack/textures"
cat > "$RUN/resource_packs/TestPack/manifest.json" <<'EOF2'
{
  // comments are allowed in manifests
  "format_version": 2,
  "header": {"name": "Ceres Test Pack", "uuid": "5d7f8a3c-1b2e-4c6d-9e8f-0a1b2c3d4e5f", "version": [1, 0, 0], "min_engine_version": [1, 21, 0]},
  "modules": [{"type": "resources", "uuid": "6e8f9b4d-2c3f-4d7e-8f9a-1b2c3d4e5f60", "version": [1, 0, 0]}]
}
EOF2
head -c 600000 /dev/urandom > "$RUN/resource_packs/TestPack/textures/noise.bin"
# the example plugin, built to WebAssembly (ready-made plugin.wasm, as on a production server)
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown     --manifest-path plugins-exemplo/MenuExemplo/Cargo.toml
mkdir -p "$RUN/plugins/MenuExemplo"
cp plugins-exemplo/MenuExemplo/plugin.yml "$RUN/plugins/MenuExemplo/"
cp target/plugin-build/wasm32-unknown-unknown/release/menu_exemplo.wasm "$RUN/plugins/MenuExemplo/plugin.wasm"
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-teste/Cargo.toml
mkdir -p "$RUN/plugins/Teste"
cp tools/plugin-teste/plugin.yml "$RUN/plugins/Teste/"
cp target/plugin-build/wasm32-unknown-unknown/release/plugin_teste.wasm "$RUN/plugins/Teste/plugin.wasm"
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-amigo/Cargo.toml
mkdir -p "$RUN/plugins/Amigo" "$RUN/plugins/Orfao"
cp tools/plugin-amigo/plugin.yml "$RUN/plugins/Amigo/"
cp target/plugin-build/wasm32-unknown-unknown/release/plugin_amigo.wasm "$RUN/plugins/Amigo/plugin.wasm"
# the same one, needing a plugin that does not exist: it must not load
printf 'name: Orfao\nversion: 1.0.0\ndepend: Fantasma\n' > "$RUN/plugins/Orfao/plugin.yml"
cp "$RUN/plugins/Amigo/plugin.wasm" "$RUN/plugins/Orfao/plugin.wasm"
# only the default world: the tests create the others they use
if [ -d worlds/world ]; then tar --exclude=LOCK -cf - worlds/world | tar -C "$RUN" -xf -; fi
# the mobs of the real server would get in the way of the mob tests
rm -f "$RUN"/worlds/*/mobs.json
printf "BotOp
BotCraft
BotMiner
BotFood
BotEffect
BotFurnace
BotWater
BotXp
BotLava
BotFarm
BotArcher
BotTarget
BotSleep
BotPotion
BotNoclip
BotGuard
BotFoe
BotBrew
BotMusic
BotEnchant
BotCauldron
BotMenu
BotApi
BotMobs
BotMobs2
BotRed
BotEnder
BotEnder2
BotSmith
BotBeacon
BotTrade
BotPiston
" > "$RUN/ops.txt"
cat > "$RUN/server.properties" <<EOF
motd=CeresMC Test
server-port=$PORT
gamemode=creative
level-name=world
allow-unverified-ops=on
xbox-auth=off
view-distance=4
survival=on
spawn-animals=off
spawn-monsters=off
plugin-http=on
plugin-mysql=mysql://root@127.0.0.1:$((PORT + 5000))/teste
EOF

(cd "$RUN" && exec "$EXE" > server.out 2>&1) &
SERVER=$!
trap stop_server EXIT
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done

export CERES_PORT=$PORT
status=0
# tools/run_tests.sh a_test.py b_test.py: only those tests, on one fresh server
if [ $# -gt 0 ]; then
    for t in "$@"; do python -I "tools/$t" || status=1; done
    if grep -E "bad packet|panicked" "$RUN"/server*.out; then status=1; fi
    [ $status -eq 0 ] && echo "ALL TESTS PASSED" || echo "SOME TESTS FAILED"
    exit $status
fi
# these leave things behind that are checked after a restart; the slow one (mobs) goes to the last part
RESTART_TESTS=()
if [ "$PART_N" -eq 1 ]; then RESTART_TESTS+=(blocks_test.py containers_test.py); fi
if [ "$PART_N" -eq "$PARTS" ]; then RESTART_TESTS+=(mobs_test.py); fi
TESTS=(
    "smoke_client.py"
    "events_test.py"
    "links_test.py"
    "world_events_test.py"
    "rejoin_test.py"
    "inventory_test.py"
    "commands_test.py"
    "enderchest_test.py"
    "crafting_test.py"
    "mining_test.py"
    "food_test.py"
    "effects_test.py"
    "furnace_test.py"
    "twopart_test.py"
    "doublechest_test.py"
    "falling_test.py"
    "liquids_test.py"
    "xp_test.py"
    "environment_test.py"
    "farming_test.py"
    "projectiles_test.py"
    "knockback_test.py"
    "weapons_test.py"
    "smash_test.py"
    "sounds_test.py"
    "sleep_test.py"
    "hopper_test.py"
    "potions_test.py"
    "noclip_test.py"
    "defense_test.py"
    "brewing_test.py"
    "music_test.py"
    "enchanting_test.py"
    "smithing_test.py"
    "beacon_test.py"
    "admin_test.py $RUN"
    "perms_test.py"
    "worldgen_test.py"
    "javagen_test.py"
    "trade_test.py"
    "piston_test.py"
    "cauldron_test.py"
    "redstone_test.py"
    "gameplay_test.py"
    "packs_test.py"
    "plugins_test.py"
    "plugin_api_test.py"
    "api_test.py"
    "feel_test.py"
    "animations_test.py"
)
i=0
# with several parts, the last one only has the mobs
SHARE=$((PARTS > 1 ? PARTS - 1 : 1))
for t in "${TESTS[@]}"; do
    if [ $((i % SHARE + 1)) -eq "$PART_N" ]; then echo "== $t"; python -I tools/$t || { status=1; echo "FAILED: $t"; }; fi
    i=$((i + 1))
done
if [ ${#RESTART_TESTS[@]} -gt 0 ]; then
for t in "${RESTART_TESTS[@]}"; do echo "== $t"; python -I "tools/$t" || { status=1; echo "FAILED: $t"; }; done

stop_server
(cd "$RUN" && exec "$EXE" > server2.out 2>&1) &
SERVER=$!
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server2.out" 2>/dev/null && break; sleep 0.1; done
# mobs first: left alone, the warden and the dragon of that test kill the pig it looks for
if [ "$PART_N" -eq "$PARTS" ]; then python -I tools/mobs_test.py check || status=1; fi
if [ "$PART_N" -eq 1 ]; then
python -I tools/blocks_test.py check || status=1
python -I tools/containers_test.py check || status=1

# third run: Xbox Live verification on, fake logins must be refused
stop_server
sed -i 's/^xbox-auth=off$/xbox-auth=on/' "$RUN/server.properties"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj /CN=localhost \
    -keyout "$RUN/key.pem" -out "$RUN/cert.pem" 2> /dev/null
printf 'nethernet-tls-cert=cert.pem\nnethernet-tls-key=key.pem\n' >> "$RUN/server.properties"
(cd "$RUN" && exec "$EXE" > server3.out 2>&1) &
SERVER=$!
for _ in $(seq 1 100); do grep -q "Done" "$RUN/server3.out" 2>/dev/null && break; sleep 0.1; done
# give the server time to download the keys so the signature check itself is tested
for _ in $(seq 1 150); do grep -q "Xbox Live keys loaded" "$RUN/server3.out" 2>/dev/null && break; sleep 0.1; done
python -I tools/auth_test.py || status=1
python -I tools/nethernet_identity_test.py "$RUN/server3.out" || status=1
python -I tools/nethernet_tls_test.py || status=1
fi
fi

if grep -E "bad packet|panicked" "$RUN"/server*.out; then status=1; fi
[ $status -eq 0 ] && echo "ALL TESTS PASSED" || echo "SOME TESTS FAILED"
exit $status
