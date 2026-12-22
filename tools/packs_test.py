"""Resource packs (python tools/packs_test.py): the server offers the pack in resource_packs/, the
client downloads it chunk by chunk, checks its SHA-256 and gets it in the pack stack."""
import sys, os, struct, hashlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import uvarint, string
from pack_client import PackClient, read_string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

c = PackClient("BotPacks")
c.join(timeout=60)
check(len(c.offered) == 1, f"the server offers the test pack ({[(u, v) for u, v, _, _ in c.offered]})")
if c.offered:
    uuid, version, size, must = c.offered[0]
    check(must, "the pack must be accepted (force-resource-packs)")
    check(version == "1.0.0", f"its version comes from manifest.json ({version})")
    count, info_size, sha, _ = c.info.get(uuid, (0, 0, b"", 0))
    check(count >= 2, f"it is sent in several chunks ({count})")
    data = b"".join(c.data.get(uuid, {}).get(i, b"") for i in range(count))
    check(len(data) == size == info_size, f"all of it arrives ({len(data)} of {size} bytes)")
    check(hashlib.sha256(data).digest() == sha, "the SHA-256 matches")
    check(c.chunk_offsets_ok, "each chunk says its offset")
    check(data[:4] == b"PK\x03\x04", "the folder pack is sent as a zip")
    check(c.stack is not None and (uuid, version) in c.stack, f"the pack is in the stack ({c.stack})")
check(c.spawned, "after the download the player joins")

# asking for a chunk twice is refused (the session is closed)
c2 = PackClient("BotPacks2")
orig = c2._handle
def twice(pid, d):
    if pid == 0x52:
        uuid, _ = read_string(d, 0)
        c2.send(uvarint(0x54) + string(uuid.decode()) + struct.pack("<I", 0))
        c2.send(uvarint(0x54) + string(uuid.decode()) + struct.pack("<I", 0))
        c2.received.append((pid, d))
        return
    orig(pid, d)
c2._handle = twice
try:
    c2.join(timeout=8)
    joined = True
except Exception:
    joined = False
check(not joined, "asking for the same chunk twice is refused")

print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
