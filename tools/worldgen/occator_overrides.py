#!/usr/bin/env python3
"""Writes Occator's vegetation overrides: copies of Terralith placed features with fewer tries,
into data/worldgen/occator (loaded after every pack, so the copies win).

Terralith makes very closed forests and carpets of flowers on purpose; here they get thinner,
biome by biome. Run again after updating Terralith:

    python3 tools/worldgen/occator_overrides.py [path to terralith zip]

Only the first count-like placement modifier is scaled (the number of patches or of tree tries),
so each patch still looks the same: there are just fewer of them.
"""

import json
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "data/worldgen/occator/data/terralith/worldgen/placed_feature"

TREES = 0.3
GRASS = 0.5
FLOWERS = 0.5

# placed feature (under terralith:) -> factor
SCALE = {
    # forests
    # 155 tries fill every free spot: halving them changes almost nothing, so near vanilla's 16
    "dark/trees": 0.15,
    "yellowstone/birch_trees": TREES,
    "yellowstone/birch_trees_alt": TREES,
    "yellowstone/spruce_trees_big": TREES,
    "yellowstone/spruce_trees_big_alt": TREES,
    "birch/tree_log": TREES,
    "birch/tree_log_extra": TREES,
    # grass
    "plains/patch_grass": GRASS,
    "dark/grass": GRASS,
    "highlands/grass": GRASS,
    "highlands/alpine/grass": GRASS,
    "highlands/alpine/grass_extra": GRASS,
    "brushland/grass": GRASS,
    "brushland/grass_extra": GRASS,
    "brushland/patch_tall_grass": GRASS,
    "forest/pale/patch_grass": GRASS,
    "spires/grass": GRASS,
    "spires/patch_grass": GRASS,
    "desert/lush/grass": GRASS,
    "desert/lush/grass_sand": GRASS,
    # flowers
    "flower/blue/flowers": FLOWERS,
    "flower/white/flowers": FLOWERS,
    "sakura/flowers": FLOWERS,
    "canyon/blooming/flowers": FLOWERS,
    "swamp/orchid/flowers": FLOWERS,
    "skylands/spring/flowers": FLOWERS,
    "taiga/lush/flowers": FLOWERS,
}


def scale_int(v: int, f: float) -> int:
    return max(1, round(v * f)) if v > 0 else 0


def scale_count(count, f):
    """An IntProvider scaled by f; None when its form is unknown."""
    if isinstance(count, int):
        return scale_int(count, f)
    if not isinstance(count, dict):
        return None
    t = count.get("type", "").removeprefix("minecraft:")
    if t == "constant":
        return {**count, "value": scale_int(count["value"], f)}
    if t in ("uniform", "biased_to_bottom", "clamped"):
        out = dict(count)
        for k in ("min_inclusive", "max_inclusive"):
            if isinstance(out.get(k), int):
                out[k] = scale_int(out[k], f) if out[k] > 0 else 0
        return out
    if t == "weighted_list":
        dist = []
        for e in count["distribution"]:
            d = scale_count(e["data"], f)
            if d is None:
                return None
            dist.append({**e, "data": d})
        return {**count, "distribution": dist}
    return None


def scale_placement(placed: dict, f: float) -> bool:
    for m in placed.get("placement", []):
        t = m.get("type", "").removeprefix("minecraft:")
        if t == "count":
            c = scale_count(m["count"], f)
            if c is None:
                return False
            m["count"] = c
            return True
        if t == "noise_threshold_count":
            m["above_noise"] = scale_int(m.get("above_noise", 0), f)
            m["below_noise"] = scale_int(m.get("below_noise", 0), f)
            return True
        if t == "noise_based_count":
            m["noise_to_count_ratio"] = m.get("noise_to_count_ratio", 1) * f
            return True
        if t == "rarity_filter":
            m["chance"] = max(1, round(m["chance"] / f))
            return True
    return False


def main():
    pack = Path(sys.argv[1]) if len(sys.argv) > 1 else next((ROOT / "data/worldgen/packs").glob("*terralith*.zip"))
    with zipfile.ZipFile(pack) as z:
        for name, f in sorted(SCALE.items()):
            path = f"data/terralith/worldgen/placed_feature/{name}.json"
            try:
                placed = json.loads(z.read(path))
            except KeyError:
                print(f"  missing in the pack: {name}")
                continue
            if not scale_placement(placed, f):
                print(f"  no count to scale: {name}")
                continue
            out = OUT / f"{name}.json"
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(json.dumps(placed, indent=2) + "\n")
            print(f"  {name}: x{f}")


if __name__ == "__main__":
    main()
