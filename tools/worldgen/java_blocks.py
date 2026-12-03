"""Builds data/worldgen/java_blocks.json: Java block state ("minecraft:oak_log[axis=y]") -> Bedrock
block (name and typed states), each Java block's default properties, and each state's flags
(Pumpkin's state_flags: air 1, replaceable 16, liquid 32, solid 64, full cube 128, solid block 256;
side_flags: face n solid = 1 << n, faces down, up, north, south, west, east), for the world generator.

python -I tools/worldgen/java_blocks.py <Pumpkin assets dir> <Geyser blocks.nbt> <out.json>

Java state ids come from Pumpkin's assets/blocks.json and properties.json (Java 26.3; states of a
block are the cartesian product of its properties in name order, the last one changing fastest,
booleans true first); Geyser's blocks.nbt (MIT) lists the Bedrock block for each Java state id.
"""
import gzip, json, struct, sys

def read_nbt(data):
    p = [0]
    def u8():
        v = data[p[0]]; p[0] += 1; return v
    def i16():
        v = struct.unpack_from(">h", data, p[0]); p[0] += 2; return v[0]
    def i32():
        v = struct.unpack_from(">i", data, p[0]); p[0] += 4; return v[0]
    def string():
        n = struct.unpack_from(">H", data, p[0])[0]; p[0] += 2
        s = data[p[0]:p[0] + n].decode("utf-8"); p[0] += n; return s
    def payload(t):
        if t == 1: return ("byte", struct.unpack_from(">b", data, (p.__setitem__(0, p[0] + 1) or p[0]) - 1)[0])
        if t == 2: return ("short", i16())
        if t == 3: return ("int", i32())
        if t == 4: v = struct.unpack_from(">q", data, p[0]); p[0] += 8; return ("long", v[0])
        if t == 5: v = struct.unpack_from(">f", data, p[0]); p[0] += 4; return ("float", v[0])
        if t == 6: v = struct.unpack_from(">d", data, p[0]); p[0] += 8; return ("double", v[0])
        if t == 8: return ("string", string())
        if t == 9:
            et = u8(); n = i32(); return ("list", [payload(et) for _ in range(n)])
        if t == 10:
            out = {}
            while True:
                ct = u8()
                if ct == 0: return ("compound", out)
                name = string(); out[name] = payload(ct)
        if t == 7: n = i32(); v = data[p[0]:p[0] + n]; p[0] += n; return ("bytes", v)
        if t == 11: n = i32(); v = struct.unpack_from(">%di" % n, data, p[0]); p[0] += 4 * n; return ("ints", v)
        raise ValueError(t)
    t = u8(); string()
    return payload(t)

def main():
    assets, nbt_path, out = sys.argv[1], sys.argv[2], sys.argv[3]
    blocks = json.load(open(f"{assets}/blocks.json"))["blocks"]
    props = {p["hash_key"]: p for p in json.load(open(f"{assets}/properties.json"))}
    raw = open(nbt_path, "rb").read()
    try:
        raw = gzip.decompress(raw)
    except OSError:
        pass
    root = read_nbt(raw)[1]
    mappings = root["bedrock_mappings"][1]
    result = {}
    defaults = {}
    info = {}
    for b in blocks:
        plist = [props[h] for h in b["properties"]]
        values = []
        for pr in plist:
            if pr["type"] == "boolean":
                values.append(["true", "false"])
            elif pr["type"] == "int":
                values.append([str(i) for i in range(pr["min"], pr["max"] + 1)])
            else:
                values.append(pr["values"])
        combos = [[]]
        for vals in values:
            combos = [c + [v] for c in combos for v in vals]
        ids = sorted(s["id"] for s in b["states"])
        if len(combos) != len(ids):
            print("state count differs for", b["name"], len(combos), len(ids), file=sys.stderr)
            continue
        order = sorted(range(len(plist)), key=lambda i: plist[i]["serialized_name"])
        for combo, sid in zip(combos, ids):
            kv = sorted((plist[i]["serialized_name"], combo[i]) for i in range(len(plist)))
            key = "minecraft:" + b["name"] + ("[" + ",".join(f"{k}={v}" for k, v in kv) + "]" if kv else "")
            m = mappings[sid][1]
            # the Bedrock name is only given when it differs from the Java one
            name = m["bedrock_identifier"][1] if "bedrock_identifier" in m else b["name"]
            states = {}
            for k, (t, v) in (m.get("state", ("compound", {}))[1]).items():
                states[k] = [t, v]
            result[key] = [name if ":" in name else "minecraft:" + name, states]
            st = next(x for x in b["states"] if x["id"] == sid)
            info[key] = [st.get("state_flags", 0), st.get("side_flags", 0)]
            if sid == b["default_state_id"]:
                defaults["minecraft:" + b["name"]] = dict(kv)
    json.dump({"states": result, "defaults": defaults, "info": info}, open(out, "w"), separators=(",", ":"))
    print(len(result), "states written to", out)

if __name__ == "__main__":
    main()
