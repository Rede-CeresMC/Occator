#!/usr/bin/env bash
# Downloads the packet schemas Mojang publishes for each version Occator accepts, to
# target/schemas/<protocol>, for tools/protocol_check.py. Needs curl, unzip and python3.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO=https://github.com/Mojang/bedrock-protocol-docs/releases/download
for v in "${@:-v1.26.50 v1.26.60 v1.26.70}"; do for tag in $v; do
    tmp=$(mktemp -d)
    curl -fsSL -o "$tmp/metadata.zip" "$REPO/$tag/metadata.zip"
    unzip -q "$tmp/metadata.zip" -d "$tmp/json"
    protocol=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["x-protocol-version"])' "$tmp/json/LoginPacket.json")
    mkdir -p target/schemas
    rm -rf "target/schemas/$protocol"
    mv "$tmp/json" "target/schemas/$protocol"
    rm -rf "$tmp"
    echo "$tag: protocol $protocol, $(ls "target/schemas/$protocol" | wc -l) schemas"
done; done
