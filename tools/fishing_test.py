"""The fishing rod (tools/run_tests.sh fishing_test.py): the bobber stops at walls, floors, slabs and
fences and falls when the block goes away, bobs on the water, catches who it touches, goes with them
and pulls them; every click casts or reels."""
import sys, os, struct, json, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, read_uvarint, string

ok = True
def check(cond, what, more=""):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what + ("" if cond else f"  {more}"))
    ok &= bool(cond)

a, b = Client("BotApi"), Client("BotFoe")
def pump(s, step=0.02):
    for _ in range(max(1, int(s / step / 2))):
        a.pump(step); b.pump(step)

def api(op, **f):
    n = len(a.received)
    a.send(uvarint(0x4d) + string("/api " + json.dumps({"op": op, **f})) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    for _ in range(100):
        pump(0.04)
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
    return {"error": "no answer"}

def click(c):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = svarint(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)

unzig = lambda v: (v >> 1) ^ -(v & 1)
def hooks(c, n):
    out = []
    for p, d in c.received[n:]:
        if p == 0x0d and b"minecraft:fishing_hook" in d:
            _, i = read_uvarint(d, 0); eid, i = read_uvarint(d, i); ln, i = read_uvarint(d, i); i += ln
            out.append((eid, struct.unpack("<6f", d[i:i + 24]), d[i + 24:]))
    return out
def path(c, n, eid):
    out = []
    for p, d in c.received[n:]:
        if p == 0x12:
            e, i = read_uvarint(d, 0)
            if e == eid: out.append((d[i], struct.unpack("<3f", d[i + 1:i + 13])))
    return out
def pushes(c, n, eid):
    out = []
    for p, d in c.received[n:]:
        if p == 0x28:
            e, i = read_uvarint(d, 0)
            if e == eid: out.append(struct.unpack("<3f", d[i:i + 12]))
    return out
def gone(c, n, eid): return any(p == 0x0e and unzig(read_uvarint(d, 0)[0]) == eid for p, d in c.received[n:])

X, Y, Z = 40, 130, 40
def fill(x1, y1, z1, x2, y2, z2, block):
    r = api("block.fill", world="world", **{"from": {"x": X + x1, "y": Y + y1, "z": Z + z1}, "to": {"x": X + x2, "y": Y + y2, "z": Z + z2}}, block=block)
    assert "error" not in r, r
def rules(**r):
    x = api("world.rules", world="world", rules=r); assert "error" not in x, x
def stand(c, x, y, z, pitch=0.0, yaw=0.0):
    api("player.teleport", player=c.name, x=X + x + 0.5, y=Y + y, z=Z + z + 0.5, pitch=pitch, yaw=yaw)
    c.move(X + x + 0.5, Y + y + 1.62, Z + z + 0.5, pitch, yaw); pump(0.15)
    c.move(X + x + 0.5, Y + y + 1.62, Z + z + 0.5, pitch, yaw); pump(0.1)
def rel(p): return (p[0] - X - 0.5, p[1] - Y, p[2] - Z - 0.5)

class Cast:
    """Casts and looks at where it goes for a while."""
    def __init__(self, seconds, pitch=None, yaw=0.0):
        if pitch is not None: stand(a, 0, 0, 0, pitch, yaw)
        self.n, self.m = len(a.received), len(b.received)
        click(a); pump(seconds)
        got = hooks(a, self.n)
        self.eid = got[0][0] if got else None
        self.meta = got[0][2] if got else b""
    def way(self): return [rel(p) for _, p in path(a, self.n, self.eid)]
    def end(self): w = self.way(); return w[-1] if w else (0, -99, 0)
    def gone(self): return gone(a, self.n, self.eid)
    def reel(self, seconds=0.15):
        n = len(a.received); click(a); pump(seconds); return gone(a, n, self.eid)

def near(p, q, by=0.03): return all(abs(p[k] - q[k]) <= by for k in range(3) if q[k] is not None)

a.join(); b.join(); pump(0.6)
fill(-8, -1, -8, 8, -1, 28, "stone"); fill(-8, 0, -8, 8, 9, 28, "air")
for c in (a, b): api("player.set", player=c.name, fields={"gamemode": 0})
stand(b, 6, 0, -5)
api("inv.set", player="BotApi", slots=[{"part": "main", "slot": 0, "item": {"id": "fishing_rod", "count": 1}}])

pump(0.3)

# the floor
c = Cast(0.9, 40.0)
check(c.eid is not None, "using the rod casts a bobber")
check(near(c.end(), (0, 0, None)) and c.end()[2] > 1.5 and not c.gone(), "it lies on the floor", c.way())
flags = uvarint(((1 << 48) | (1 << 49)) << 1)
check(flags in c.meta, "and the game knows that it collides and falls")
check(path(a, c.n, c.eid)[-1][0] & 1 == 1 and pushes(a, c.n, c.eid)[-1:] == [(0.0, 0.0, 0.0)], "it is told to stay there", pushes(a, c.n, c.eid))
low = min(p[1] for p in c.way()); check(low >= -0.001, "without ever going through", low)
x, _, z = c.end(); n = len(a.received)
fill(math.floor(x + 0.5), -1, math.floor(z + 0.5), math.floor(x + 0.5), -1, math.floor(z + 0.5), "air"); pump(0.5)
check(path(a, n, c.eid) and rel(path(a, n, c.eid)[-1][1])[1] < -1.0, "without the block under it, it falls", path(a, n, c.eid)[-1:])
check(c.reel(), "and comes back when reeled in"); fill(-8, -1, -8, 8, -1, 28, "stone")

# a wall
fill(-3, 0, 5, 3, 6, 5, "stone")
c = Cast(1.2, -10.0)
hit = [p for p in c.way() if p[2] > 4.35]
check(near(c.end(), (0, 0, 4.42)), "it slides down the wall to the floor", c.way())
check(len(hit) > 4 and all(abs(p[2] - hit[0][2]) < 0.02 for p in hit) and hit[0][1] > 1.0, "straight down", hit)
check(max(p[2] for p in c.way()) < 4.5, "and does not go in", max(p[2] for p in c.way()))
c.reel()
rules(rod_speed=9.0); c = Cast(1.0, -5.0); check(max(p[2] for p in c.way()) < 4.5 and near(c.end(), (0, 0, 4.42)), "nor when it is very fast", c.way()); c.reel(); rules(rod_speed=2.39)
fill(-3, 0, 5, 3, 6, 5, "air")
# a ceiling, a slab, a fence
fill(-3, 3, 1, 3, 3, 9, "stone"); c = Cast(1.0, -50.0)
check(max(p[1] for p in c.way()) < 2.9 and near(c.end(), (0, 0, None)), "under a ceiling it drops to the floor", c.way()); c.reel(); fill(-3, 3, 1, 3, 3, 9, "air")
fill(-1, 0, 1, 1, 0, 6, "smooth_stone_slab"); c = Cast(0.6, 60.0); check(near(c.end(), (0, 0.5, None)), "it lies on a slab", c.end()); c.reel()
fill(-1, 0, 1, 1, 0, 6, "air"); fill(-3, 0, 4, 3, 0, 4, "oak_fence"); c = Cast(0.8, 22.0); check(c.end()[2] < 3.6 and near(c.end(), (0, 0, None)), "a fence is as tall as for who walks", c.way()); c.reel()
fill(-3, 0, 4, 3, 0, 4, "air")

# the water
fill(-6, -4, 2, 6, -1, 26, "stone"); fill(-5, -3, 3, 5, -1, 25, "water")
c = Cast(3.0, 15.0); n = len(a.received); pump(3.2)
wave = [rel(p)[1] for _, p in path(a, n, c.eid)]
check(wave and -0.12 < min(wave) and max(wave) < 0.03 and max(wave) - min(wave) > 0.04, "it floats on the water, bobbing", (min(wave, default=None), max(wave, default=None), len(wave)))
turns = sum(1 for p, q, r in zip(wave, wave[1:], wave[2:]) if (q - p) * (r - q) < 0)
check(3 <= turns <= 8, "up and down, slowly", turns); check(20 < len(wave) < 50, "with few packets", len(wave))
check(any(p == 0x7b or b"splash" in d for p, d in a.received[c.n:]) , "with a splash"); c.reel()
fill(-6, -4, 2, 6, -1, 26, "stone")

# someone
def at(side, seconds=0.45, pitch=3.0, far=5):
    stand(b, side, 0, far); return Cast(seconds, pitch)
def held(c):
    w = c.way(); return bool(w) and abs(w[-1][1] - 1.44) < 0.02
c = at(0.55); check(held(c), "it catches who it passes close to", c.way()); c.reel(); pump(0.3)
c = at(0.75); check(not held(c), "and not who it does not touch", c.way()); c.reel()
c = at(0.0, far=1); check(held(c), "right in front too", c.way()); c.reel(); pump(0.3)
c = at(0.0); check(held(c) and near(c.end(), (0, 1.44, 5)), "it holds on to their chest", c.way())
beid = api("player.get", player="BotFoe")["entity"]
check(any(p == 0x27 and read_uvarint(d, 0)[0] == c.eid and uvarint(6) + uvarint(7) + bytes([7]) + svarint(beid) in d for p, d in a.received[c.n:]), "and the game knows whom it holds")
b.move(X + 1.5, Y + 1.62, Z + 6.5); pump(0.3); check(near(c.end(), (1, 1.44, 6)), "it goes with them", c.end())
n = len(b.received); check(c.reel(), "reeling in brings it back")
p = pushes(b, n, beid); check(len(p) == 1 and near(p[0], (-0.1, 0.16, -0.6), 0.02), "and pulls them", p)
c = at(0.0); stand(b, 6, 0, 20); pump(0.3); check(not held(c) and near(c.end(), (0, 0, None)), "who is teleported is off the hook", c.way()[-3:])
n = len(b.received); c.reel(); check(not pushes(b, n, beid), "and is not pulled")

# the push of old PvP
rules(knockback={"fishing_rod": [0.35, 0.36]}, rod_stays=False)
c = at(0.0); p = pushes(b, c.m, beid)
check(len(p) == 1 and near(p[0], (0, 0.36, 0.35), 0.01) and c.gone(), "with a push of its own it hits and goes", (p, c.gone()))
stand(b, 6, 0, -5); c = Cast(0.5, 40.0); check(c.eid and c.gone(), "and so it does at the floor")
rules(knockback={"fishing_rod": None}, rod_stays=True)

# the line
c = Cast(0.9, 40.0); stand(a, 0, 0, -7); pump(0.1); check(not c.gone(), "the line stretches")
rules(rod_length=5.0); pump(0.2); check(c.gone(), "as far as the rule says"); rules(rod_length=32.0)
n = len(a.received)
for _ in range(20): click(a); pump(0.06)
pump(0.3); made = hooks(a, n); check(len(made) == 10 and all(gone(a, n, e) for e, *_ in made), "each click casts or reels, however fast", len(made))
c = Cast(0.4, 40.0);
api("inv.set", player="BotApi", slots=[{"part": "main", "slot": 0, "item": None}]); pump(0.2); check(c.gone(), "without the rod in the hand, it is gone")
a.close(); b.close()
print("ALL OK" if ok else "FAILED")
sys.exit(0 if ok else 1)
