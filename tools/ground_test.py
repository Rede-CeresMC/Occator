"""The ground under a player (tools/run_tests.sh ground_test.py): the feet on the top of a block, an edge
of it, a slab, a fence or a carpet are on the ground, and a touch that lasts one movement counts; a
wall on the side, a ceiling and a game that says it stands on nothing are not."""
import sys, os, struct, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, string

ok = True
def check(cond, what, more=""):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what + ("" if cond else f"  {more}"))
    ok &= bool(cond)

a = Client("BotApi")
def api(op, **f):
    n = len(a.received)
    a.send(uvarint(0x4d) + string("/api " + json.dumps({"op": op, **f})) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    for _ in range(100):
        a.pump(0.02)
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
    return {"error": "no answer"}

SIDE, UP_OR_DOWN = 49, 50
def step(x, y, z, *flags):
    """A movement with what the game of a player says: what stopped the body. (48 always comes.)"""
    flags = (48, *flags)
    body = struct.pack("<ff", 0, 0) + struct.pack("<fff", x, y + 1.62, z) + struct.pack("<fff", 0, 0, 0)
    body += uvarint(len(flags)) + b"".join(svarint(f) for f in flags) + uvarint(1) + uvarint(0) + svarint(0) + struct.pack("<ff", 0, 0)
    body += uvarint(1) + struct.pack("<fff", 0, 0, 0) + bytes(5) + struct.pack("<ff", 0, 0) + struct.pack("<fff", 0, 0, 0) + struct.pack("<ff", 0, 0)
    a.send(uvarint(0x90) + body); a.pump(0.05)

a.join(); a.pump(1.0)
me = api("player.get", player="BotApi"); W = me["world"]
X, Y, Z = int(me["x"]) + 4, 120, int(me["z"]) + 4
def fill(p, q, block): return api("block.fill", world=W, **{"from": dict(zip("xyz", p)), "to": dict(zip("xyz", q))}, block=block)
def put(block, x=X, y=Y, z=Z): return api("block.set", world=W, x=x, y=y, z=z, block=block)
def now(): i = api("player.get", player="BotApi"); return i["on_ground"], i["landings"]
api("player.set", player="BotApi", fields={"gamemode": 0})
r = fill((X - 5, Y - 1, Z - 5), (X + 5, Y - 1, Z + 5), "stone"); check("error" not in r, "a platform", r)
cx, cz = X + 0.5, Z + 0.5
api("player.teleport", player="BotApi", x=cx, y=Y, z=cz); a.pump(0.3)
step(cx, Y, cz, UP_OR_DOWN); step(cx + 0.1, Y, cz, UP_OR_DOWN); check(now()[0], "standing on a block", now())

def air(x=cx, h=3.0): step(x, Y + h - 0.4, cz); step(x, Y + h, cz)
def not_ground(what, *path):
    air(); n = now()[1]
    for p in path: step(*p)
    s = now(); check(s == (False, n), what, (s, n))
def ground(what, h, x=cx, block=None):
    if block: put(block)
    air(x); n = now()[1]
    for y in (h + 0.9, h + 0.4): step(x, Y + y, cz)
    step(x, Y + h, cz, UP_OR_DOWN); step(x, Y + h + 0.42, cz); s = now()
    check(s == (False, n + 1), what, (s, n))
    if block: put("air")

fill((X + 3, Y, Z - 3), (X + 3, Y + 8, Z + 3), "stone")
not_ground("sliding down a wall", *[(X + 2.7, Y + 3 - i * 0.4, cz, SIDE) for i in range(6)])
not_ground("held against it at the height of its blocks", *[(X + 2.7, Y + 2.0, cz, SIDE)] * 3)
fill((X + 3, Y, Z - 3), (X + 3, Y + 8, Z + 3), "air"); fill((X - 1, Y + 6, Z - 1), (X + 1, Y + 6, Z + 1), "stone")
not_ground("the head against a ceiling", (cx, Y + 4.0, cz), (cx, Y + 4.2, cz, UP_OR_DOWN), (cx, Y + 4.1, cz))
fill((X - 1, Y + 6, Z - 1), (X + 1, Y + 6, Z + 1), "air")
not_ground("a game that says it stands on the air", (cx, Y + 2.0, cz, UP_OR_DOWN), (cx, Y + 1.6, cz, UP_OR_DOWN))
not_ground("close to the ground and up again", (cx, Y + 0.5, cz), (cx, Y + 0.07, cz), (cx, Y + 0.5, cz))
ground("one touch between two jumps", 0.0)
for block, h in (("oak_slab", 0.5), ("oak_stairs", 0.5), ("oak_stairs", 1.0), ("oak_fence", 1.5), ("white_carpet", 0.0625), ("chest", 0.95), ("soul_sand", 0.875), ("glass", 1.0)):
    ground(f"{block} at {h}", h, block=block)
ground("the edge of a block, with a bit of the foot", 1.0, X + 1.28, "stone")

# a fall counts from its highest point to the block it ended on, even on the edge and for one movement
def drop(h, x, floor):
    api("player.set", player="BotApi", fields={"health": 20}); a.pump(0.6)
    y, v = h, 0.0; step(x, Y + floor, cz, UP_OR_DOWN); step(x, Y + h, cz)
    while y - v > floor + 0.01: y -= v; step(x, Y + y, cz); v = (v + 0.08) * 0.98
    step(x, Y + floor, cz, UP_OR_DOWN); step(x, Y + floor + 0.42, cz); a.pump(0.1); return 20 - api("player.get", player="BotApi")["health"]
put("stone"); d = drop(8.0, X + 1.28, 1.0); check(d == 4, "a fall of 7 blocks onto an edge takes 4", d)
put("air"); d = drop(3.0, cx, 0.0); check(d == 0, "one of 3 takes nothing", d)
print("PASSED" if ok else "FAILED"); sys.exit(0 if ok else 1)
