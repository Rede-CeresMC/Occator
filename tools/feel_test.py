"""Small things players notice (tools/run_tests.sh feel_test.py): one form at a time, cracks that do
not stay behind, worlds without crafting, a player who is in nobody's way, fireballs hit back."""
import sys, os, struct, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, _auth_input, block_id, uvarint, svarint, read_uvarint, string, place_block

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

a, b = Client("BotApi"), Client("BotFoe")
def pump(s, step=0.02):
    for _ in range(max(1, int(s / step / 2))):
        a.pump(step); b.pump(step)

def command(c, line, wait=0.3):
    c.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)

def api(op, **f):
    n = len(a.received)
    command(a, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.04)
    return {"error": "no answer"}

def info(c): return api("player.get", player=c.name)
def got(c, n, pid): return [d for p, d in c.received[n:] if p == pid]
def stand(c, x, y, z, yaw=0.0, pitch=0.0):
    api("player.teleport", player=c.name, x=x, y=y, z=z, yaw=yaw, pitch=pitch)
    c.move(x, y + 1.62, z, pitch=pitch, yaw=yaw); c.pos = [x, y + 1.62, z]
    pump(0.2)

def cracks(c, n):
    """Blocks with cracks after everything the server sent since n."""
    left = set()
    for d in got(c, n, 0x19):
        z, i = read_uvarint(d, 0)
        ev, at = (z >> 1) ^ -(z & 1), struct.unpack("<fff", d[i:i + 12])
        if ev == 3600: left.add(at)
        if ev == 3601: left.discard(at)
    return left

def touch(c, eid):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
           + bytes(1) + bytes(8) + struct.pack("<fff", *c.pos) + bytes(12))
    pump(0.15)

a.join(); b.join(); pump(0.5)
W = info(a)["world"]
X, Y, Z = 520, 80, 520
stand(a, X + 0.5, Y + 1, Z + 0.5); pump(1.0)
api("block.fill", world=W, **{"from": {"x": X - 8, "y": Y, "z": Z - 8}, "to": {"x": X + 8, "y": Y, "z": Z + 8}}, block="stone")
stand(a, X + 0.5, Y + 1, Z + 0.5); stand(b, X + 4.5, Y + 1, Z + 0.5)
for c in (a, b): command(a, f"/gamemode survival {c.name}")
print("  ", [(info(c)["gamemode"], info(c)["health"]) for c in (a, b)])

print("forms")
n = len(a.received)
command(a, "/formteste", 0.02); command(a, "/formteste", 0.6)
forms = got(a, n, 0x64)
check(len(forms) == 1, f"the same form twice in a row opens once ({len(forms)})")
fid, _ = read_uvarint(forms[-1], 0)
a.send(uvarint(0x65) + uvarint(fid) + b"\x00" + b"\x01\x00"); pump(0.3)
n = len(a.received)
command(a, "/formteste", 0.4)
check(len(got(a, n, 0x64)) == 1, "closed, it can be opened again")

print("cracks")
n = len(b.received)
for i in range(4):  # the button held while the aim runs over the blocks
    a.send(_auth_input(a, [(0 if i == 0 else 27, (X + i - 1, Y, Z + 1), 1)])); pump(0.12)
seen = {struct.unpack("<fff", d[2:14]) for d in got(b, n, 0x19)}
check(len(seen) >= 2 and len(cracks(b, n)) <= 1, f"cracks in one block only while mining along ({len(seen)} blocks, {cracks(b, n)})")
a.send(_auth_input(a, [(1, (X + 2, Y, Z + 1), 1)])); pump(0.3)
check(not cracks(b, n), "and in none after letting go")

print("no crafting")
n = len(a.received)
print("  ", api("world.rules", world=W, rules={"crafting": False}))
pump(0.5)
none = got(a, n, 0x34)
check(none and len(none[-1]) < 200, f"the recipes go away ({[len(d) for d in none]} bytes)")
api("block.set", world=W, x=X + 1, y=Y + 1, z=Z + 2, block="crafting_table")
n = len(a.received)
place_block(a, (X + 1, Y + 1, Z + 2), 1, 0); pump(0.4)
check(not got(a, n, 0x2e), "a crafting table does not open")
n = len(a.received)
api("world.rules", world=W, rules={"crafting": True}); pump(0.6)
back = got(a, n, 0x34)
check(back and len(back[-1]) > 10000, "and they come back with the rule")
n = len(a.received)
place_block(a, (X + 1, Y + 1, Z + 2), 1, 0); pump(0.4)
check(got(a, n, 0x2e), "with the table")
a.send(uvarint(0x2f) + bytes([1, 1]) + b"\x00"); pump(0.2)
api("block.set", world=W, x=X + 1, y=Y + 1, z=Z + 2, block="air")

print("ghost")
api("player.set", player=b.name, fields={"ghost": True, "health": 20})
stand(a, X + 2.5, Y + 1, Z + 0.5)
eid = info(b)["entity"]
touch(a, eid)
check(info(b)["health"] == 20 and info(b)["ghost"], "nobody hits a ghost")
api("inv.set", player=a.name, slots=[{"part": "main", "slot": 0, "item": {"id": "stone", "count": 8}}])
api("player.set", player=a.name, fields={"held_slot": 0})
place_block(a, (X + 4, Y, Z), 1, block_id("minecraft:stone")); pump(0.4)
p = info(b)
check(api("block.get", world=W, x=X + 4, y=Y + 1, z=Z)["block"] == "minecraft:stone", "a block goes where the ghost is")
check(not (X + 3.7 < p["x"] < X + 5.3 and Z - 0.3 < p["z"] < Z + 1.3 and p["y"] < Y + 2), f"who is moved aside ({p['x']}, {p['y']}, {p['z']})")
api("player.set", player=b.name, fields={"ghost": False})
api("block.set", world=W, x=X + 4, y=Y + 1, z=Z, block="air")
stand(b, X + 4.5, Y + 1, Z + 0.5); pump(0.6)
touch(a, eid)
check(info(b)["health"] < 20, f"and can be hit again after ({info(b)['health']}, {api('world.get', world=W)['rules']})")

print("fireball")
api("block.set", world=W, x=X + 4, y=Y + 1, z=Z, block="air")
stand(a, X - 6.5, Y + 1, Z + 0.5, yaw=-90.0); stand(b, X + 6.5, Y + 1, Z + 0.5, yaw=90.0)
ball = api("entity.shoot", player=a.name, projectile="fireball", speed=0.4, gravity=0)["entity"]
hit = False
for _ in range(40):
    at = api("entity.get", entity=ball)
    if at.get("x", 0) > X + 2:
        touch(b, ball); hit = True; break
x1 = api("entity.get", entity=ball).get("x"); pump(0.3)
x2 = api("entity.get", entity=ball).get("x")
check(hit and x1 and x2 and x2 < x1, f"a fireball goes back when hit ({x1} -> {x2})")
api("entity.remove", entity=ball)
a.close(); b.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
