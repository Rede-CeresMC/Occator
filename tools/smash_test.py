"""Pearls, wind charges, the mace and blocks nobody aimed at (tools/run_tests.sh smash_test.py)."""
import sys, os, struct, json, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, read_uvarint, string, block_id

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

a, b, c = Client("BotApi"), Client("BotFoe"), Client("BotThird")
def pump(s, step=0.015):
    for _ in range(max(1, int(s / step / 3))):
        for bot in (a, b, c): bot.pump(step)

def command(bot, line, wait=0.1):
    bot.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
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

def info(bot): return api("player.get", player=bot.name)
def rules(**r): return api("world.rules", world=W, rules=r)

def look(bot, x, y, z, yaw=0.0, pitch=0.0):
    bot.move(x, y + 1.62, z, pitch=pitch, yaw=yaw)

def stand(bot, x, y, z, yaw=0.0, pitch=0.0):
    api("player.teleport", player=bot.name, x=x, y=y, z=z, yaw=yaw, pitch=pitch)
    look(bot, x, y, z, yaw, pitch); pump(0.15); look(bot, x, y, z, yaw, pitch); pump(0.1)

def click_air(bot):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = (uvarint if os.environ.get("CERES_PROTOCOL") == "2193" else svarint)(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *bot.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    bot.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)

def hit(bot, eid):
    bot.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
             + bytes(1) + bytes(8) + struct.pack("<fff", *bot.pos) + bytes(12))

def pushes(bot, n):
    """[x, y, z] of each push this bot got (its own entity) since n."""
    out = []
    for p, d in bot.received[n:]:
        if p == 0x28:
            eid, i = read_uvarint(d, 0)
            if eid == ids[bot.name]:
                out.append([round(v, 3) for v in struct.unpack("<fff", d[i:i + 12])])
    return out

def heard(bot, n, what): return any(what in d for p, d in bot.received[n:])
def hand(bot, item): api("inv.set", player=bot.name, slots=[{"part": "main", "slot": 0, "item": item}]); pump(0.08)
def heal(bot, **more): api("player.set", player=bot.name, fields={"max_health": 100, "health": 100, "fire_ticks": 0, **more})
def armor(bot, kind=None, enchants=None):
    parts = ("helmet", "chestplate", "leggings", "boots")
    api("inv.set", player=bot.name, slots=[{"part": "armor", "slot": i, "item": {"id": f"{kind}_{n}", "enchants": (enchants or {})} if kind else None} for i, n in enumerate(parts)])
def fill(x0, y0, z0, x1, y1, z1, block):
    api("block.fill", world=W, **{"from": {"x": x0, "y": y0, "z": z0}, "to": {"x": x1, "y": y1, "z": z1}}, block=block)
def near(v, want, by=0.02): return v is not None and abs(v - want) <= by

for bot in (a, b, c): bot.join()
pump(0.5)
W = info(a)["world"]
ids = {bot.name: info(bot)["entity"] for bot in (a, b, c)}
X, Y, Z = 660, 80, 620
stand(a, X + 0.5, Y + 1, Z + 0.5); pump(0.8)
fill(X - 10, Y, Z - 10, X + 10, Y, Z + 12, "stone")
fill(X - 10, Y + 1, Z - 10, X + 10, Y + 14, Z + 12, "air")
for bot in (a, b, c): command(a, f"/gamemode survival {bot.name}")
F = Y + 1  # the floor
rules(classic_combat=False, hit_delay=10, criticals=False, natural_regen=False, mob_spawning=False, kb_horizontal=0.4, kb_vertical=0.4)
stand(b, X - 8.5, F, Z - 8.5); stand(c, X - 8.5, F, Z - 6.5)

print("a pearl")
def pearl(pitch, yaw=0.0, at=(X + 0.5, F, Z + 0.5)):
    stand(a, *at, yaw, pitch); heal(a); hand(a, {"id": "ender_pearl", "count": 16}); pump(0.15)
    click_air(a); pump(1.3)
    i = info(a)
    look(a, i["x"], i["y"], i["z"], yaw, pitch); pump(0.1)
    return i
def inside(i):
    """A block the body of the player touches."""
    for x in {math.floor(i["x"] - 0.299), math.floor(i["x"] + 0.299)}:
        for y in range(math.floor(i["y"] + 0.001), math.floor(i["y"] + 1.799) + 1):
            for z in {math.floor(i["z"] - 0.299), math.floor(i["z"] + 0.299)}:
                n = api("block.get", world=W, x=x, y=y, z=z)
                if n.get("block", n.get("name", "minecraft:air")) != "minecraft:air": return (x, y, z, n)
fill(X - 3, F, Z + 6, X + 3, F + 4, Z + 6, "stone")
i = pearl(0)
check(near(i["z"], Z + 5.69, 0.02) and inside(i) is None, f"against a wall: the body stays beside it ({i['z'] - Z:.2f}, wall at 6)")
check(i["health"] == 95, f"and it hurts 5 ({i['health']})")
i = pearl(35)
check(near(i["y"], F, 0.05) and inside(i) is None, f"on the floor: the feet are on it ({i['y'] - F:.2f})")
fill(X, F + 3, Z, X, F + 3, Z, "stone")
i = pearl(-90)
check(near(i["y"], F + 1.19, 0.03) and inside(i) is None, f"under a ceiling 3 blocks up: the head stays below it ({i['y'] - F:.2f})")
fill(X, F + 3, Z, X, F + 3, Z, "air")
fill(X, F + 1, Z + 6, X, F + 1, Z + 6, "air"); fill(X, F + 1, Z + 7, X, F + 1, Z + 7, "stone")
i = pearl(0)
check(i["z"] < Z + 5.8 and i["z"] > Z + 3 and inside(i) is None, f"in a hole of one block: out of it, never inside a block ({i['z'] - Z:.2f})")
fill(X - 3, F, Z + 6, X + 3, F + 4, Z + 7, "air")
armor(a, "netherite", {"protection": 4}); hurt = 100 - pearl(35)["health"]
check(near(hurt, 5 * (1 - 0.64), 0.05), f"armor does nothing, Protection IV takes 64% ({hurt:.2f})")
armor(a, "netherite"); hurt = 100 - pearl(35)["health"]
check(near(hurt, 5), f"without enchantments, 5 ({hurt:.2f})")
armor(a)
rules(fall_damage=False)
check(pearl(35)["health"] == 100, "and nothing where falls do not hurt")
rules(fall_damage=True)

print("a wind charge")
def wind(pitch, at=(X + 0.5, F, Z + 0.5), yaw=0.0):
    stand(a, *at, yaw, pitch); heal(a); hand(a, {"id": "wind_charge", "count": 16}); pump(0.55)
    n = [len(x.received) for x in (a, b, c)]
    click_air(a); pump(0.35)
    return n
n = wind(90)
p = pushes(a, n[0])
check(len(p) == 1 and near(p[0][1], 1.22 * (1 - 0.25 / 2.4), 0.02) and near(math.hypot(p[0][0], p[0][2]), 0), f"at the feet it throws the thrower up like the original ({p})")
check(heard(b, n[1], b"wind_charge_projectile") and heard(b, n[1], b"wind_charge.burst"), "the others see it and hear it burst")
# the fall after it
look(a, X + 0.5, F + 6, Z + 0.5); pump(0.1); look(a, X + 0.5, F + 3, Z + 0.5); pump(0.1); look(a, X + 0.5, F, Z + 0.5); pump(0.2)
check(info(a)["health"] == 100, "and the fall back to where it burst does not hurt")
look(a, X + 0.5, F + 6, Z + 0.5); pump(0.1); look(a, X + 0.5, F + 3, Z + 0.5); pump(0.1); look(a, X + 0.5, F, Z + 0.5); pump(0.2)
check(info(a)["health"] < 100, "the next fall does")
stand(b, X + 1.5, F, Z + 0.5); heal(b); n = wind(90)
p, d = pushes(b, n[1]), math.hypot(1, 0.25)
want = 1.22 * (1 - d / 2.4)
check(len(p) == 1 and near(math.sqrt(sum(v * v for v in p[0])), want, 0.05) and p[0][0] > 0.3, f"who is a block away flies off, weaker ({p}, {want:.2f} in all)")
check(info(b)["health"] == 100, "without damage")
stand(b, X + 0.5, F, Z + 4.5); heal(b); n = wind(0)
p = pushes(b, n[1])
check(info(b)["health"] == 99 and len(p) == 1 and p[0][2] > 0.4 and p[0][1] > 0.4, f"a direct hit takes 1 and pushes ({info(b)['health']}, {p})")
rules(knockback={"wind_charge": [0.3, 0.9]}); stand(b, X - 8.5, F, Z - 8.5); n = wind(90)
check([v[1] for v in pushes(a, n[0])] == [0.9], f"the world may say how much ({pushes(a, n[0])})")
rules(knockback={"wind_charge": None})
api("block.set", world=W, x=X, y=F + 1, z=Z + 3, block="fence_gate"); pump(0.2)
def gate(): return json.dumps(api("block.get", world=W, x=X, y=F + 1, z=Z + 3))
was = gate(); wind(0); now = gate()
check(was != now and "fence_gate" in now, f"a gate it hits opens ({now[:160]})")
fill(X, F + 1, Z + 3, X, F + 1, Z + 3, "air")

print("the mace")
def smash(fall, mace, level=F):
    """`a` falls `fall` blocks beside `b` and hits; what `b` lost."""
    stand(b, X + 0.5, level, Z + 2.0); heal(b); hand(a, {"id": "mace", **mace})
    stand(a, X + 0.5, level, Z + 0.5); pump(0.55)
    look(a, X + 0.5, level + 0.8 + fall, Z + 0.5); pump(0.12); look(a, X + 0.5, level + 0.8, Z + 0.5); a.pump(0.03)
    n = [len(x.received) for x in (a, b, c)]
    hit(a, ids[b.name]); pump(0.2)
    lost = 100 - info(b)["health"]
    look(a, X + 0.5, level, Z + 0.5); pump(0.1)
    return round(lost, 2), n
stand(c, X - 8.5, F, Z - 6.5)
lost, n = smash(0, {})
check(near(lost, 6), f"6 of damage without a fall ({lost})")
lost, n = smash(4, {})
check(near(lost, 6 + 12 + 2, 0.1), f"4 blocks: 14 more ({lost})")
check(heard(c, n[2], b"mace.smash_ground") and heard(c, n[2], b"smash_ground_particle") and pushes(b, n[1]) and near(pushes(b, n[1])[0][2], 0.4), f"with its sound and dust; who takes it keeps the push of the hit ({pushes(b, n[1])})")
rules(criticals=True); lost, _ = smash(4, {}); rules(criticals=False)
check(near(lost, 30, 0.2), f"a critical hit counts the whole smash ({lost})")
lost, _ = smash(10, {})
check(near(lost, 6 + 22 + 2, 0.1), f"10 blocks, as in the game ({lost})")
rules(mace_far_damage=0.5); lost, _ = smash(10, {}); rules(mace_far_damage=1.0)
check(near(lost, 6 + 22 + 1, 0.1), f"with mace_far_damage 0.5 ({lost})")
lost, _ = smash(4, {"enchants": {"density": 5}})
check(near(lost, 20 + 10, 0.1), f"Density V: half a point more per level and block ({lost})")
armor(b, "netherite"); plain, _ = smash(0, {}); through, _ = smash(0, {"enchants": {"breach": 4}}); armor(b)
check(near(plain, 6 * 0.2, 0.05) and near(through, 6 * 0.8, 0.05), f"Breach IV goes through 60 points of the armor ({plain}, {through})")
stand(c, X + 2.0, F, Z + 2.0); lost, n = smash(4, {}); p = pushes(c, n[2])
check(len(p) == 1 and near(p[0][0], 0.4) and near(p[0][1], 0.4), f"who stands beside is pushed away ({p})")
lost, n = smash(6, {}); p = pushes(c, n[2])
check(len(p) == 1 and near(p[0][0], 0.6) and heard(c, n[2], b"mace.heavy_smash_ground"), f"harder above 5 blocks ({p})")
stand(c, X + 4.0, F, Z + 2.0); lost, n = smash(4, {})
check(pushes(c, n[2]) == [], "not from 3 blocks away")
lost, n = smash(4, {"enchants": {"wind_burst": 1}}); p = pushes(a, n[0])
v, y = (p or [[0, 0, 0]])[-1][1], 0
while v > 0: y += v; v = (v - 0.08) * 0.98
check(near(y, 8, 0.1), f"Wind Burst I throws the attacker 8 blocks up ({p}, {y:.2f})")

print("blocks nobody aimed at")
hand(a, {"id": "stone", "count": 64})
STONE = block_id("minecraft:stone")
def put(before, after, face=3, at=(X, F + 2, Z)):
    """Clicks a face of a block between two looks (pitch, yaw), as a real game sends it."""
    fill(X - 2, F, Z - 2, X + 2, F + 4, Z + 3, "air"); fill(*at, *at, "stone")
    stand(a, X + 0.5, F + 3, Z + 0.7, before[1], before[0])
    a.place_block(at, face, STONE); a.pump(0.08); pump(0.05)
    t = dict(x=at[0], y=at[1], z=at[2] + 1)
    first = api("player.aimed", player=a.name, **t).get("aimed", "?")
    look(a, X + 0.5, F + 3, Z + 0.7, after[1], after[0]); pump(0.15)
    return first, api("player.aimed", player=a.name, **t).get("aimed", "?")
check(put((78, 180), (78, 180)) == (True, True), "backwards, looking at the face: aimed")
r = put((60, 0), (60, 0))
check(r == (None, False), f"forwards, behind the block: not aimed, told after the next look {r}")
r = put((70, 60), (70, 120))
check(r == (None, True), f"in the middle of a turn: aimed {r}")
r = api("player.aimed", player=a.name, x=X + 50, y=F, z=Z)
check(r.get("aimed", "?") is None, f"where they put nothing: not known {r}")

for bot in (a, b, c): bot.close()
print("SMASH OK" if ok else "SMASH FAILED")
sys.exit(0 if ok else 1)
