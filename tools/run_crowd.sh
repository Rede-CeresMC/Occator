#!/usr/bin/env bash
# How many players the server takes: tools/run_crowd.sh [bots] [seconds] [option=value...] (port 19265).
# Bots in Rust (crates/ceres-net/examples/crowd, where the options are) that play as people do, on this
# same computer: they use processor too. Everything that costs is on: survival, anti-cheat, encryption.
#
#     tools/run_crowd.sh 1000 30                                a server with people of every kind
#     tools/run_crowd.sh 300 30 mix=fight:1 fight-group=300     all in the same fight
#     CERES_ANTICHEAT=alert tools/run_crowd.sh 600 45 cheats=2  two of each kind of cheater among them
#     CERES_ANTICHEAT=off CERES_PLUGINS=plugins-exemplo/... tools/run_crowd.sh 500
set -euo pipefail
cd "$(dirname "$0")/.."
PORT=${CERES_PORT:-19265}
RUN=target/crowd-run-$PORT
BUILD=${CERES_BUILD:-target/release}
BOTS=${1:-500}
SECONDS_=${2:-30}
shift $(($# < 2 ? $# : 2))
rm -rf "$RUN"
mkdir -p "$RUN/worlds"
cp "$BUILD/occator" "$RUN/ceres-crowd"
cp -r data "$RUN/data"
[ -n "${CERES_PLUGINS:-}" ] && cp -r "$CERES_PLUGINS" "$RUN/plugins"
cat > "$RUN/server.properties" <<EOP
motd=Crowd
server-port=$PORT
nethernet=off
level-name=world
xbox-auth=off
encryption=${CERES_ENCRYPTION:-on}
view-distance=${CERES_VIEW:-8}
max-players=$((BOTS + 10))
survival=${CERES_SURVIVAL:-on}
keep-inventory=on
anticheat=${CERES_ANTICHEAT:-on}
spawn-animals=${CERES_MOBS:-off}
spawn-monsters=${CERES_MOBS:-off}
metrics=metrics.jsonl
${CERES_PROPERTIES:-}
EOP
mkfifo "$RUN/console"
# somebody must keep it open, or the server sees the end of its console
(cd "$RUN" && exec ./ceres-crowd <> console > server.out 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 300); do grep -q "Done" "$RUN/server.out" 2>/dev/null && break; sleep 0.1; done
status=0
"$BUILD/examples/crowd" "127.0.0.1:$PORT" "bots=$BOTS" "seconds=$SECONDS_" "pid=$SERVER" "console=$RUN/console" \
    "metrics=$RUN/metrics.jsonl" "out=$RUN/result.json" "log=$RUN/server.log" "$@" || status=1
if grep -E "panicked|bad packet" "$RUN/server.out"; then status=1; fi
echo
echo "slow ticks (over 100 ms): $(grep -c "tick lento" "$RUN/server.log" || true); anti-cheat: $(grep -c "AntiCheat" "$RUN/server.out" || true) lines"
grep "tick lento" "$RUN/server.log" | tail -3 || true
grep -oE "\[AntiCheat\] [^:]+: [a-z_]+" "$RUN/server.out" | awk '{print $NF}' | sort | uniq -c || true
exit $status
