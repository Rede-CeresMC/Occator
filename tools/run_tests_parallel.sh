#!/usr/bin/env bash
# The whole test battery in parts that run side by side, each with its own server, port and world.
# tools/run_tests_parallel.sh [parts, default 5]; the output of each part is in target/test-part-N.txt
set -uo pipefail
cd "$(dirname "$0")/.."
N=${1:-5}
pids=()
for i in $(seq 1 "$N"); do
    CERES_TEST_PART=$i/$N bash tools/run_tests.sh > "target/test-part-$i.txt" 2>&1 &
    pids+=($!)
done
status=0
for i in $(seq 1 "$N"); do
    wait "${pids[$((i - 1))]}" || status=1
    echo "part $i: $(tail -1 "target/test-part-$i.txt")"
    grep -nE "FAIL|Traceback|bad packet|panicked" "target/test-part-$i.txt"
done
[ $status -eq 0 ] && echo "ALL PARTS PASSED" || echo "SOME PARTS FAILED"
exit $status
