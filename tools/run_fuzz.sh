#!/usr/bin/env bash
# Spoiled packets against a test server: tools/run_fuzz.sh [seconds] [seed]
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
export CERES_TEST_PART=${CERES_TEST_PART:-8/9}
export CERES_RECORD=$PWD/target/fuzz-packets-${CERES_TEST_PART%/*}.txt FUZZ_SECONDS=${1:-60} FUZZ_SEED=${2:-$RANDOM}
rm -f "$CERES_RECORD"
bash tools/run_tests.sh smoke_client.py inventory_test.py containers_test.py crafting_test.py links_test.py commands_test.py \
    projectiles_test.py plugin_api_test.py redstone_test.py trade_test.py enchanting_test.py api_test.py food_test.py gameplay_test.py blocks_test.py fuzz_test.py
