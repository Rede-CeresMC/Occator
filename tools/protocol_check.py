"""Checks packets of Occator against the protocol documentation Mojang publishes.

    bash tools/protocol_schemas.sh                 # downloads the schemas (target/schemas/<protocol>)
    CERES_CAPTURE=/tmp/packets.txt CERES_PROTOCOL=2259 bash tools/run_tests.sh
    python3 -I tools/protocol_check.py /tmp/packets.txt [packet name or id: show what is in it]

Every packet the bots got from the server (and what they sent) is read again with the schema of its
version (https://github.com/Mojang/bedrock-protocol-docs, folder `json`): each field in its order and
type, enums only with values that exist, limits of size and range, and not one byte left at the end.
"""
import json, os, struct, sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
SCHEMAS = os.environ.get("CERES_SCHEMAS", os.path.join(ROOT, "target", "schemas"))
SIZES = {"int8": "b", "uint8": "B", "int16": "h", "uint16": "H", "int32": "i", "uint32": "I",
         "int64": "q", "uint64": "Q", "float": "f", "double": "d"}


class Bad(Exception):
    pass


class Reader:
    def __init__(self, b):
        self.b, self.p = b, 0

    def take(self, n):
        if n < 0 or self.p + n > len(self.b):
            raise Bad(f"needs {n} bytes, {len(self.b) - self.p} left")
        self.p += n
        return self.b[self.p - n:self.p]

    def uvarint(self, bits=32):
        v = shift = 0
        while True:
            c = self.take(1)[0]
            v |= (c & 0x7f) << shift
            shift += 7
            if not c & 0x80:
                return v
            if shift >= (35 if bits <= 32 else 70):
                raise Bad("varint too long")

    def varint(self, bits=32):
        v = self.uvarint(bits)
        return (v >> 1) ^ -(v & 1)


def nbt(r):
    """A network NBT tag (varints), skipped and checked."""
    def name():
        return r.take(r.uvarint())

    def body(t, depth=0):
        if depth > 64:
            raise Bad("NBT too deep")
        if t == 1: r.take(1)
        elif t == 2: r.take(2)
        elif t == 3: r.varint()
        elif t == 4: r.varint(64)
        elif t == 5: r.take(4)
        elif t == 6: r.take(8)
        elif t == 7: r.take(r.varint())
        elif t == 8: name()
        elif t == 9:
            inner = r.take(1)[0]
            for _ in range(r.varint()):
                body(inner, depth + 1)
        elif t == 10:
            while (k := r.take(1)[0]) != 0:
                name()
                body(k, depth + 1)
        elif t == 11:
            for _ in range(r.varint()):
                r.varint()
        else:
            raise Bad(f"NBT tag {t}")
    start = r.p
    t = r.take(1)[0]
    if t == 0:
        return "<nbt: empty>"
    name()
    body(t)
    return f"<nbt: {r.p - start} bytes>"


def recipe_ingredient(r):
    """An ingredient of CraftingData. The documentation gives it the layout of ItemStackRequest; the game
    (and gophertunnel, Altay, Cloudburst) has the kind as text and the numbers as varints."""
    out = None
    if r.uvarint():
        kind = r.take(r.uvarint()).decode()
        if kind not in ("name", "tags", "item_tag"):
            raise Bad(f"ingredient {kind!r}")
        out = {"kind": kind, "value": r.take(r.uvarint()).decode()}
    aux, count = r.varint(), r.varint()
    if not 0 <= count <= 65535:
        raise Bad(f"{count} of an ingredient")
    return {"item": out, "aux": aux, "count": count}


# in the documentation of 1.26.50 the one event of ClientboundUpdateSoundData appears as seven fields;
# other implementations write it like 1.26.60 for that version too
SOUND_DATA = {"ClientboundUpdateSoundDataPacketPayload", "SoundDataEventType", "Stop", "SetVolume", "SetPitch", "Fade",
              "SeekTo", "Pause", "Resume"}


def borrow(old, new):
    """The documentation of 1.26.50 shows every field as required, optional ones too: which are
    optional comes from the next version, for the fields both have."""
    if isinstance(old, dict) and isinstance(new, dict):
        if "properties" in old and "properties" in new:
            theirs, needed = new["properties"], set(new.get("required", []))
            old["required"] = [f for f in old.get("required", []) if f not in theirs or f in needed]
            for f, prop in old["properties"].items():
                if "default" in theirs.get(f, {}):
                    prop.setdefault("default", theirs[f]["default"])
        for k in old.keys() & new.keys():
            borrow(old[k], new[k])
    elif isinstance(old, list) and isinstance(new, list):
        for a, b in zip(old, new):
            borrow(a, b)


class Schemas:
    """The schemas of one protocol version."""

    def __init__(self, folder):
        self.folder, self.cache, self.packets = folder, {}, {}
        self.next = os.path.join(os.path.dirname(folder), "2225") if os.path.basename(folder) == "2193" else None
        for f in os.listdir(folder):
            if f.endswith("Packet.json"):
                d = self.load(f[:-5])
                pid = d.get("$metaProperties", {}).get("[cereal:packet]")
                if pid is not None:
                    self.packets[pid] = f[:-5]

    def load(self, name):
        if name not in self.cache:
            folder = self.folder
            if self.next and name in SOUND_DATA:
                folder = self.next
            with open(os.path.join(folder, name + ".json"), encoding="utf-8") as f:
                d = self.cache[name] = json.load(f)
            if self.next and os.path.exists(newer := os.path.join(self.next, name + ".json")):
                with open(newer, encoding="utf-8") as f:
                    borrow(d, json.load(f))
            if name == "CameraPresetsPacketPayload" and d["properties"]["Camera Presets"].get("type") != "array":
                # a list in the game, in gophertunnel and in Cloudburst; the documentation shows one
                d["properties"]["Camera Presets"] = {"type": "array", "items": {"$ref": "./CameraPresets.json"}, "x-ordinal-index": 0}
        return self.cache[name]

    def resolve(self, node):
        """Follows `$ref`: what is written next to the reference wins over what it points to."""
        seen = 0
        while "$ref" in node:
            target = self.load(node["$ref"].removeprefix("./").removesuffix(".json"))
            node = {**target, **{k: v for k, v in node.items() if k != "$ref"},
                    **({"$ref": target["$ref"]} if "$ref" in target else {})}
            seen += 1
            if seen > 20:
                raise Bad("endless reference")
        return node

    def read(self, r, node, path):
        ref = node.get("$ref", "")
        node = self.resolve(node)
        try:
            if ref == "./RecipeIngredient.json" and path.startswith("CraftingDataPacket."):
                return recipe_ingredient(r)
            if ref == "./ItemStackNetIdVariant.json" and path.startswith("ItemStackRequestPacket."):
                return struct.unpack("<i", r.take(4))[0]  # clients write this one whole
            return self.value(r, node, path, ref)
        except Bad as e:
            if not getattr(e, "path", None):
                e.path, e.at = path, r.p
            raise

    def value(self, r, node, path, ref):
        title = node.get("title", "")
        if title in ("CompoundTag", "CompoundTagWrapper", "ListTag") or "CompoundTag" in ref and "Payload" not in ref:
            return nbt(r)
        options = node.get("x-serialization-options", [])
        kind = node.get("x-underlying-type")
        packed = "Compression" in options
        if "oneOf" in node or "anyOf" in node:
            choices = node.get("oneOf") or node["anyOf"]
            i = r.uvarint()
            if i >= len(choices):
                raise Bad(f"variant {i} of {len(choices)}")
            return {"variant": i, "value": self.read(r, choices[i], f"{path}<{i}>")}
        if "enum" in node or "x-enum-binary-value" in node:
            if "Enum-as-Value" not in options:
                v = r.take(r.uvarint()).decode("utf-8", "replace")
                # the names in the documentation are those of the C++ enum: only the letters count
                if v.replace("_", "").lower() not in [e.replace("_", "").lower() for e in node["enum"]] and "Allow unknown enum values" not in options:
                    raise Bad(f"enum name {v!r} does not exist")
                return v
            v = self.number(r, kind, packed, "Big Endian" in options)
            values = node.get("x-enum-binary-value", [])
            if values and v not in values and "Allow unknown enum values" not in options:
                raise Bad(f"enum value {v} does not exist")
            return f"{v} ({node['enum'][values.index(v)]})" if v in values else v
        t = node.get("type")
        if t == "object":
            if "additionalProperties" in node and isinstance(node["additionalProperties"], dict) and "properties" not in node:
                inner = node["additionalProperties"]
                n = r.uvarint()
                if set(inner.get("properties", {})) == {"key", "value"}:
                    return [self.read(r, inner, f"{path}[{i}]") for i in range(n)]
                # a map with text keys
                return {r.take(r.uvarint()).decode("utf-8", "replace"): self.read(r, inner, f"{path}[{i}]") for i in range(n)}
            return self.fields(r, node, path)
        if t == "array":
            if "minItems" in node and node.get("minItems") == node.get("maxItems"):
                n = node["minItems"]
            elif "No size compression" in options:
                n = struct.unpack("<I", r.take(4))[0]
            else:
                n = r.uvarint()
            if n > node.get("maxItems", 1 << 32) or n < node.get("minItems", 0):
                raise Bad(f"{n} items, allowed {node.get('minItems', 0)} to {node.get('maxItems')}")
            item = dict(node["items"])
            if "Enum-as-Value" in options:
                item["x-serialization-options"] = options
            if n > len(r.b):
                raise Bad(f"{n} items in {len(r.b)} bytes")
            return [self.read(r, item, f"{path}[{i}]") for i in range(n)]
        if t == "string":
            n = r.uvarint()
            v = r.take(n)
            if n > node.get("maxLength", 1 << 32) or n < node.get("minLength", 0):
                raise Bad(f"text of {n} bytes, allowed {node.get('minLength', 0)} to {node.get('maxLength')}")
            return v.decode("utf-8", "backslashreplace")
        if t == "boolean":
            v = r.take(1)[0]
            if v > 1:
                raise Bad(f"bool with {v}")
            return bool(v)
        if t in ("integer", "number"):
            # an ItemStackNetIdVariant comes with no type: one signed varint (note us1404359)
            v = self.number(r, kind or "int32", packed or kind is None, "Big Endian" in options)
            if v == v and not node.get("minimum", v) <= v <= node.get("maximum", v):
                raise Bad(f"{v} out of {node.get('minimum')} to {node.get('maximum')}")
            return v
        if not {k for k in node if not k.startswith(("$", "x-")) and k not in ("title", "description")}:
            return nbt(r)  # NBT comes as a type with nothing in it
        raise Bad(f"schema not understood: {str(node)[:200]}")

    def number(self, r, kind, packed, big):
        if packed and kind not in ("uint8", "int8", "float", "double"):
            bits = 64 if "64" in kind else 32
            return r.uvarint(bits) if kind.startswith("u") else r.varint(bits)
        f = SIZES[kind]
        return struct.unpack((">" if big else "<") + f, r.take(struct.calcsize(f)))[0]

    def fields(self, r, node, path):
        out = {}
        required = set(node.get("required", []))
        props = node.get("properties", {})
        # `key`/`value` of a map have no order or `required`
        ordered = sorted(props.items(), key=lambda kv: kv[1].get("x-ordinal-index", 0))
        plain = all("x-ordinal-index" not in v for v in props.values())
        for name, prop in ordered:
            here = f"{path}.{name}"
            # not required and with a default: always written
            if name not in required and not plain and "default" not in prop:
                flag = r.take(1)[0]
                if flag > 1:
                    e = Bad(f"presence byte with {flag}")
                    e.path, e.at = here, r.p
                    raise e
                if not flag:
                    out[name] = None
                    continue
            out[name] = self.read(r, prop, here)
        return out

    def packet(self, pid, data):
        """The fields of a packet; Bad when it does not follow the schema."""
        name = self.packets.get(pid)
        if name is None:
            raise Bad("this packet does not exist in this version")
        r = Reader(data)
        out = self.read(r, self.load(name), name)
        if r.p != len(data):
            e = Bad(f"{len(data) - r.p} bytes left over: {data[r.p:r.p + 24].hex()}")
            e.path, e.at = name, r.p
            raise e
        return out


def main():
    files, show = [a for a in sys.argv[1:] if os.path.exists(a)], [a for a in sys.argv[1:] if not os.path.exists(a)]
    schemas, total, bad, seen = {}, {}, {}, set()
    for path in files:
        for line in open(path):
            protocol, way, pid, *data = line.split()
            data = data[0] if data else ""
            if (key := (protocol, way, pid, data)) in seen:
                continue
            seen.add(key)
            folder = os.path.join(SCHEMAS, protocol)
            if protocol not in schemas:
                schemas[protocol] = Schemas(folder)
            s, pid = schemas[protocol], int(pid)
            name = s.packets.get(pid, hex(pid))
            k = (protocol, way, name)
            total[k] = total.get(k, 0) + 1
            try:
                fields = s.packet(pid, bytes.fromhex(data))
                if name in show or str(pid) in show:
                    print(protocol, way, name, json.dumps(fields, indent=1, ensure_ascii=False)[:6000])
            except Bad as e:
                bad.setdefault(k, {}).setdefault(f"{getattr(e, 'path', '')}: {e}", []).append((getattr(e, "at", 0), data))
    server = sorted(k for k in total if k[1] == ">")
    print(f"{sum(total[k] for k in server)} packets of {len({k[2] for k in server})} kinds from the server")
    status = 0
    for k, problems in sorted(bad.items()):
        protocol, way, name = k
        n = sum(len(v) for v in problems.values())
        print(f"  WRONG  {protocol} {way} {name}: {n} of {total[k]}")
        for text, cases in list(problems.items())[:4]:
            at, data = min(cases, key=lambda c: len(c[1]))
            print(f"           {text}  (byte {at}, {len(cases)}x)  {data[:160]}")
        status |= way == ">"
    print("PROTOCOL OK" if not status else "PROTOCOL: SOME PACKETS ARE WRONG")
    return int(status)


if __name__ == "__main__":
    sys.exit(main())
