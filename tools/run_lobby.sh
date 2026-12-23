#!/usr/bin/env bash
# The Lobby plugin with BedWars, played by two bots on a copy of a server folder (port 19241, target/lobby-run).
# tools/run_lobby.sh <server folder> (made with plugins/Lobby, plugins/BedWars and their plugin_data)
set -euo pipefail
FROM=$(realpath "$1"); cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19241}; RUN=target/lobby-run
rm -rf "$RUN"; mkdir -p "$RUN/worlds" "$RUN/plugins/Teste"
cp -r "$FROM"/{plugins,mods,plugin_data,resource_packs,data} "$RUN/"
cp "${CERES_BUILD:-$FROM}/occator" "$RUN/"
if [ -n "${CERES_BUILD:-}" ]; then cp target/plugin-build/wasm32-unknown-unknown/release/lobby.wasm "$RUN/plugins/Lobby/plugin.wasm"; cp target/plugin-build/wasm32-unknown-unknown/release/bedwars.wasm "$RUN/plugins/BedWars/plugin.wasm"; fi
# only the two example plugins, on their own: no `core` plugin behind them
for p in "$RUN"/plugins/*/; do case $(basename "$p") in Lobby|BedWars|Teste) ;; *) rm -r "$p" ;; esac; done
python3 -I - "$RUN" <<'EOF'
import json, sys
for name in ("Lobby", "BedWars"):
    path = f"{sys.argv[1]}/plugin_data/{name}/config.json"; c = json.load(open(path)); c.pop("core", None)
    for t in c.get("tops", []):
        if t["stat"].startswith("bedwars:"): t.update(mode="BedWars", stat=t["stat"][8:])
        elif ":" in t["stat"]: t.update(mode="HG", stat=t["stat"].split(":")[1])
    json.dump(c, open(path, "w"))
EOF
rm -f "$RUN/plugin_data/BedWars/stats.json"
for w in Lobby Cubes; do cp -r "$FROM/worlds/$w" "$RUN/worlds/"; done
CARGO_TARGET_DIR=target/plugin-build cargo build -q --release --target wasm32-unknown-unknown --manifest-path tools/plugin-teste/Cargo.toml
cp tools/plugin-teste/plugin.yml "$RUN/plugins/Teste/"; cp target/plugin-build/wasm32-unknown-unknown/release/plugin_teste.wasm "$RUN/plugins/Teste/plugin.wasm"
printf 'BotLb1\nBotLb2\n' > "$RUN/ops.txt"
printf 'motd=Lobby Test\nserver-port=%s\nlevel-name=Lobby\nload-worlds=Lobby\ngamemode=adventure\nsurvival=off\nallow-unverified-ops=on\nxbox-auth=off\nview-distance=10\nmax-players=50\n' "$PORT" > "$RUN/server.properties"
(cd "$RUN" && exec ./occator > server.out 2>&1) &
SERVER=$!; trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 150); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done
status=0; SERVER_PID=$SERVER CERES_PORT=$PORT python -I tools/lobby_test.py "$RUN" || status=1
if grep -E "bad packet|panicked|failed during|unknown item|\[(BedWars|Lobby)\].*:" "$RUN/server.out"; then status=1; fi
exit $status
