"""Knockback of each thing on its own (tools/run_tests.sh knockback_test.py): the rule `knockback`,
the fishing rod that hits, and `classic_combat`. Changing a rule counts from the next hit on."""
import sys, os, struct, json, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, read_uvarint, string

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

a, b = Client("BotApi"), Client("BotFoe")
def pump(s, step=0.02):
    for _ in range(max(1, int(s / step / 2))):
        a.pump(step); b.pump(step)

def command(c, line, wait=0.1):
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
def rules(**r): return api("world.rules", world=W, rules=r)

def stand(c, x, y, z, yaw=0.0, pitch=0.0):
    api("player.teleport", player=c.name, x=x, y=y, z=z, yaw=yaw, pitch=pitch)
    c.move(x, y + 1.62, z, pitch=pitch, yaw=yaw); c.pos = [x, y + 1.62, z]
    pump(0.15)

def click_air(c):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = (uvarint if os.environ.get("CERES_PROTOCOL") == "2193" else svarint)(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *c.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)

def release(c): c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(4) + uvarint(0))

def hit(c, eid):
    c.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
           + bytes(1) + bytes(8) + struct.pack("<fff", *c.pos) + bytes(12))

def pushes(n):
    """(sideways, up) of each push `b` got since n."""
    out = []
    for p, d in b.received[n:]:
        if p == 0x28:
            _, i = read_uvarint(d, 0)
            x, y, z = struct.unpack("<fff", d[i:i + 12])
            out.append((round(math.hypot(x, z), 3), round(y, 3)))
    return out

def flashes(n): return sum(1 for p, d in b.received[n:] if p == 0x1b and d[read_uvarint(d, 0)[1]] == 2)

def slot(c, i, item): api("inv.set", player=c.name, slots=[{"part": "main", "slot": i, "item": item}])
def hand(c, item): slot(c, 0, item); pump(0.1)

def shot(item, draw=0.0):
    hand(a, item)
    n = len(b.received)
    click_air(a)
    if draw:
        pump(draw); release(a)
    pump(0.6)
    return n

a.join(); b.join(); pump(0.5)
W = info(a)["world"]
X, Y, Z = 620, 80, 620
stand(a, X + 0.5, Y + 1, Z + 0.5); pump(0.8)
api("block.fill", world=W, **{"from": {"x": X - 8, "y": Y, "z": Z - 8}, "to": {"x": X + 8, "y": Y, "z": Z + 8}}, block="stone")
for c in (a, b): command(a, f"/gamemode survival {c.name}")
stand(a, X + 0.5, Y + 1, Z + 0.5); stand(b, X + 0.5, Y + 1, Z + 4.5)
bid = info(b)["entity"]

print("each thing has its own push")
r = rules(knockback={"arrow": [0.31, 0.52], "snowball": [0.22, 0.33], "shoe": [1, 1]}, kb_horizontal=0.38, kb_vertical=0.37)
check(r.get("unknown") == ["knockback.shoe"], f"a name that does not exist is told ({r})")
check(pushes(shot({"id": "snowball", "count": 16})) == [(0.22, 0.33)], "snowball")
rules(knockback={"snowball": [0.6, 0.1]})
check(pushes(shot({"id": "snowball", "count": 16})) == [(0.6, 0.1)], "changed: the next one already pushes as it says now")
slot(a, 5, {"id": "arrow", "count": 16})
check(pushes(shot({"id": "bow", "enchants": {"punch": 2}}, 1.2)) == [(0.31, 0.52)], "arrow, exactly as set even with Punch")
pump(0.5)
n = len(b.received); stand(b, X + 0.5, Y + 1, Z + 2.5); hand(a, None); hit(a, bid); pump(0.3)
check(pushes(n) == [(0.38, 0.37)], f"the hand keeps the one of the hits ({pushes(n)})")

print("fishing rod")
stand(b, X + 0.5, Y + 1, Z + 4.5); pump(0.6)
hp = info(b)["health"]
n = shot({"id": "fishing_rod"})
check(pushes(n) == [] and flashes(n) == 0, "with nothing set, it only hooks")
click_air(a); pump(0.3)
rules(knockback={"fishing_rod": [0.35, 0.4]}, rod_speed=1.6)
n = shot({"id": "fishing_rod"})
check(pushes(n) == [(0.35, 0.4)] and flashes(n) == 1, f"with a push of its own it hits ({pushes(n)}, {flashes(n)} flashes)")
check(info(b)["health"] >= hp, "and takes no health")

print("explosion")
rules(knockback={"explosion": [2.0, 1.0]})
n = len(b.received); api("world.explode", world=W, x=X + 0.5, y=Y + 1.9, z=Z + 2.5, power=3.0, breaks=False, damage=0.0); pump(0.3)
p = (pushes(n) or [(0, 1)])[-1]
check(abs(p[0] / p[1] - 2.0) < 0.02, f"sideways and up in the measure asked for ({p})")

print("classic combat")
stand(b, X + 0.5, Y + 1, Z + 2.5)
api("player.set", player=b.name, fields={"health": 20}); hand(a, {"id": "snowball", "count": 16}); pump(0.6)
def both():
    n = len(b.received); hp = info(b)["health"]
    click_air(a); pump(0.12)
    hand(a, {"id": "iron_sword"}); hit(a, bid); pump(0.1)
    return pushes(n), flashes(n), hp - info(b)["health"]
rules(hit_delay=20)
p, f, lost = both()
check(len(p) == 2 and lost >= 6, f"without it, a snowball does not count for the delay ({p}, {f} flashes, {lost} of health)")
pump(1.1); api("player.set", player=b.name, fields={"health": 20}); hand(a, {"id": "snowball", "count": 16})
rules(classic_combat=True)
p, f, lost = both()
check(len(p) == 1 and f == 1 and lost >= 6, f"with it, the sword right after hurts but does not push ({p}, {f} flash, {lost} of health)")
hp = info(b)["health"]; hit(a, bid); pump(0.1)
check(info(b)["health"] >= hp, "the same sword again inside the delay does nothing")

print("loose hits")
rules(loose_hits=True, knockback={"snowball": [0.3, 0.35]}); api("player.set", player=b.name, fields={"health": 20}); pump(1.1)
hand(a, {"id": "iron_sword"}); n = len(b.received); hit(a, bid); pump(0.1)
hand(a, {"id": "stick", "enchants": {"knockback": 2}}); hp = info(b)["health"]; hit(a, bid); pump(0.1)
hand(a, {"id": "snowball", "count": 16}); click_air(a); pump(0.15)
p = pushes(n)
check(len(p) == 3 and p[1:] == [(1.0, 0.37), (0.3, 0.35)] and info(b)["health"] >= hp, f"inside the delay Knockback and a snowball still push, without damage ({p})")
n = len(b.received); hand(a, {"id": "iron_sword"}); hit(a, bid); pump(0.1)
check(pushes(n) == [], f"and a plain hit does not ({pushes(n)})")
rules(loose_hits=False)

print("a pearl, fire and the special protections")
rules(classic_combat=False, hit_delay=10, knockback={"ender_pearl": [0.44, 0.22]}, fall_damage=False)
api("player.set", player=b.name, fields={"health": 20}); stand(a, X + 0.5, Y + 1, Z + 0.5); stand(b, X + 0.5, Y + 1, Z + 4.5); pump(0.6)
p = pushes(shot({"id": "ender_pearl", "count": 16}))
check(p[:1] == [(0.44, 0.22)], f"a pearl pushes who it hits when the world says so ({p})")
stand(a, X + 0.5, Y + 1, Z + 0.5); stand(b, X + 0.5, Y + 1, Z + 2.5); pump(0.6)
hand(a, {"id": "wooden_sword", "enchants": {"fire_aspect": 2}}); hit(a, bid); pump(0.2)
burning = info(b)["fire_ticks"]
check(120 < burning <= 160, f"Fire Aspect 2 burns for 8 seconds ({burning} ticks left)")
api("player.set", player=b.name, fields={"health": 20, "fire_ticks": 0}); stand(b, X + 0.5, Y + 1, Z + 4.5); pump(0.6)
slot(a, 5, {"id": "arrow", "count": 16}); shot({"id": "bow", "enchants": {"flame": 1}}, 1.2)
check(info(b)["fire_ticks"] > 50, "an arrow of Flame sets on fire")
def lost(enchant):
    api("player.set", player=b.name, fields={"health": 20, "fire_ticks": 0})
    api("inv.set", player=b.name, slots=[{"part": "armor", "slot": i, "item": {"id": f"leather_{n}", "enchants": enchant} if enchant else None}
                                         for i, n in enumerate(("helmet", "chestplate", "leggings", "boots"))])
    pump(0.6); hp = info(b)["health"]
    api("world.explode", world=W, x=X + 0.5, y=Y + 1.9, z=Z + 2.5, power=2.0, breaks=False); pump(0.2)
    left = info(b)["health"]
    stand(b, X + 0.5, Y + 1, Z + 4.5)
    return hp - left
common, special = lost({"protection": 2}), lost({"blast_protection": 2})
check(0 < special < common, f"Blast Protection takes more of an explosion away than Protection ({special} < {common})")

a.close(); b.close()
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
