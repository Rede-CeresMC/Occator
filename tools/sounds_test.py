"""The sound of each thing (tools/run_tests.sh sounds_test.py): the right event, and with the type of
who makes it when the game only knows it by that (without it the player hears nothing)."""
import sys, os, struct, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import Client, uvarint, svarint, read_uvarint, string, block_id, place_block

ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + what)
    ok &= bool(cond)

VERSION = os.environ.get("CERES_PROTOCOL", "2225")
OLD = VERSION == "2193"
a, b = Client("BotApi"), Client("BotFoe")
def pump(s, step=0.02):
    for _ in range(max(1, int(s / step / 2))):
        for bot in (a, b): bot.pump(step)

def command(line, wait=0.1):
    a.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)

def api(op, **f):
    n = len(a.received)
    command("/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.04)
    return {"error": "no answer"}

def info(bot): return api("player.get", player=bot.name)
def rules(**r): return api("world.rules", world=W, rules=r)

# events the game has no sound for by themselves: only for a kind of entity
OF_SOMEONE = {"throw", "attack.strong", "attack.nodamage", "attack.critical", "fall.big", "fall.small", "land", "thunder", "fang", "shoot", "fuse", "hurt", "death"}
# names of files, not of events
NOT_EVENTS = {"random.enderchestopen", "random.enderchestclosed"}
def sounds(bot, n):
    """(event, entity type, data) and (number,) of the level events since n."""
    out = []
    for p, d in bot.received[n:]:
        if p == 0x7b:
            size, i = read_uvarint(d, 0)
            name, i = d[i:i + size].decode(), i + size + 12
            z, i = read_uvarint(d, i)
            size, i = read_uvarint(d, i)
            out.append((name, d[i:i + size].decode(), (z >> 1) ^ -(z & 1)))
        elif p == 0x19:
            z, _ = read_uvarint(d, 0)
            out.append(((z >> 1) ^ -(z & 1),))
    return out
def heard(bot, n, event, who=":"): return sum(1 for s in sounds(bot, n) if s[:2] == (event, who))
def number(bot, n, event): return any(s == (event,) for s in sounds(bot, n))

def stand(bot, x, y, z, yaw=0.0, pitch=0.0):
    api("player.teleport", player=bot.name, x=x, y=y, z=z, yaw=yaw, pitch=pitch)
    for _ in range(2): bot.move(x, y + 1.62, z, pitch=pitch, yaw=yaw); pump(0.12)
def click_air(bot):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = svarint(1) + bytes([1]) + svarint(0) * 3 + bytes([255]) + svarint(0) + bytes(1) + item
    data += struct.pack("<fff", *bot.pos) + struct.pack("<fff", 0, 0, 0) + uvarint(0) + bytes([1, 0])
    bot.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(2) + uvarint(0) + data)
def release(bot): bot.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(4) + uvarint(0))
def hit(bot, eid):
    bot.send(uvarint(0x1e) + svarint(0) + bytes(1) + uvarint(3) + uvarint(0) + uvarint(eid) + svarint(1) + svarint(0)
             + bytes(1) + bytes(8) + struct.pack("<fff", *bot.pos) + bytes(12))
def flags(bot, *on):
    body = struct.pack("<ff", 0, 0) + struct.pack("<fff", *bot.pos) + struct.pack("<fff", 0, 0, 0)
    body += uvarint(len(on)) + b"".join(svarint(f) for f in on) + uvarint(1) + uvarint(0) + svarint(0) + struct.pack("<ff", 0, 0)
    body += uvarint(1) + struct.pack("<fff", 0, 0, 0) + bytes(5) + struct.pack("<ff", 0, 0) + struct.pack("<fff", 0, 0, 0) + struct.pack("<ff", 0, 0)
    bot.send(uvarint(0x90) + body)
def hand(bot, item, **more):
    api("inv.set", player=bot.name, slots=[{"part": "main", "slot": 0, "item": item}, {"part": "main", "slot": 1, "item": more.get("ammo")}])
    api("player.set", player=bot.name, fields={"held_slot": 0, "health": 20, "hunger": 10}); pump(0.08)
def fill(x0, y0, z0, x1, y1, z1, block):
    return api("block.fill", world=W, **{"from": {"x": x0, "y": y0, "z": z0}, "to": {"x": x1, "y": y1, "z": z1}}, block=block)

for bot in (a, b): bot.join()
pump(0.5)
W = info(a)["world"]
X, Y, Z = 700, 80, 700
F = Y + 1
stand(a, X + 0.5, F, Z + 0.5); pump(0.8)
fill(X - 8, Y, Z - 8, X + 8, Y, Z + 8, "stone")
fill(X - 8, F, Z - 8, X + 8, F + 14, Z + 8, "air")
for bot in (a, b): command(f"/gamemode survival {bot.name}")
B = info(b)["entity"]
rules(natural_regen=False, mob_spawning=False, hit_delay=10, hunger=False)
stand(b, X + 0.5, F, Z + 2.5)

print("things thrown")
stand(a, X + 0.5, F, Z + 0.5, yaw=180.0, pitch=-20.0)
OWN = {"snowball": "snowball", "egg": "egg", "ender_pearl": "ender_pearl", "splash_potion": "splash_potion", "experience_bottle": "xp_bottle", "wind_charge": "wind_charge_projectile"}
for item, kind in OWN.items():
    if item == "ender_pearl": stand(a, X + 0.5, F, Z + 0.5, yaw=180.0, pitch=30.0)
    hand(a, {"id": item, "count": 1}); n, m = len(a.received), len(b.received)
    click_air(a); pump(0.25)
    # 1.26.50 only has the throw of players, and the wind charge got its own in 1.26.70
    who = "minecraft:player" if OLD else "minecraft:snowball" if item == "wind_charge" and VERSION == "2225" else f"minecraft:{kind}"
    check(heard(a, n, "throw", who) == 1 and heard(b, m, "throw", who) == 1, f"{item}: its own throw")
    if item == "ender_pearl":
        pump(1.6)
        check(heard(b, m, "teleport", "minecraft:player") == 2, "the pearl lands: where they were and where they are")
        stand(a, X + 0.5, F, Z + 0.5, yaw=180.0, pitch=-20.0)
pump(0.6)
hand(a, {"id": "bow"}, ammo={"id": "arrow", "count": 5}); stand(a, X + 0.5, F, Z - 1.5); n = len(b.received)
click_air(a); pump(1.1); release(a); pump(0.5)
check(heard(b, n, "bow") == 1 and heard(b, n, "bow.hit") == 1, f"the bow, and the arrow that hits someone ({[s for s in sounds(b, n) if len(s) == 3]})")

for item, name in (({"id": "crossbow"}, "loading"), ({"id": "crossbow", "enchants": {"quick_charge": 3}}, "quick_charge")):
    hand(a, item, ammo={"id": "arrow", "count": 4}); n = len(b.received)
    click_air(a); pump(1.5); release(a); pump(0.2)
    check([s[0] for s in sounds(b, n) if s[0].startswith("crossbow")] == [f"crossbow.{name}.start", f"crossbow.{name}.end"], f"a crossbow with the sounds of {name}")

print("hits")
pump(0.6); hand(a, None); hand(b, None)
n = len(b.received)
hit(a, B); pump(0.15)
check(heard(b, n, "attack.strong", "minecraft:player") == 1 and not heard(b, n, "attack.nodamage", "minecraft:player"), "one that counts: strong")
n = len(b.received)
hit(a, B); pump(0.15)
check(heard(b, n, "attack.nodamage", "minecraft:player") == 1 and not heard(b, n, "attack.strong", "minecraft:player"), "too soon: weak")
rules(pvp=False); pump(0.6); n = len(b.received)
hit(a, B); pump(0.15)
check(heard(b, n, "attack.nodamage", "minecraft:player") == 1, "where nobody may hit: weak")
rules(pvp=True)
n, m = len(a.received), len(b.received)
flags(a, 39); pump(0.15)
check(heard(a, n, "attack.nodamage", "minecraft:player") == 1 and heard(b, m, "attack.nodamage", "minecraft:player") == 1, "in the air: weak, for both")
eid = api("entity.spawn", world=W, x=X + 0.5, y=F, z=Z - 3.5, look="person", skin_of=a.name, name="Rival").get("entity", 0); pump(0.2)
n = len(a.received)
hit(a, eid); pump(0.15)
check(heard(a, n, "attack.nodamage", "minecraft:player") == 1, "on an entity nobody hurts: weak")
stand(b, X + 0.5, F, Z + 28.5); n = len(b.received)
flags(a, 39); pump(0.15)
check(not heard(b, n, "attack.nodamage", "minecraft:player"), "28 blocks away nothing is heard, and nothing is sent")
stand(b, X + 3.5, F, Z + 0.5)

print("coming down")
def fall(height):
    hand(a, None); stand(a, X + 0.5, F, Z + 0.5); pump(0.1)
    n = len(b.received)
    for y in (height, height, height * 0.6, height * 0.3, 0, 0): a.move(X + 0.5, F + y + 1.62, Z + 0.5); pump(0.1)
    return n
n = fall(1.2)
check([s for s in sounds(b, n) if s[0] == "land"] == [("land", "minecraft:player", block_id("minecraft:stone"))], f"a jump: the block under them ({sounds(b, n)})")
n = fall(6)
check(heard(b, n, "fall.small", "minecraft:player") == 1 and not heard(b, n, "land", "minecraft:player"), f"6 blocks: a small fall ({sounds(b, n)})")
n = fall(12)
check(heard(b, n, "fall.big", "minecraft:player") == 1, f"12 blocks: a big one ({sounds(b, n)})")

print("blocks")
stand(a, X + 0.5, F, Z + 0.5); hand(a, None)
at = (X + 2, F, Z + 2)
def used(block, times=1):
    check(not fill(*at, *at, block).get("error"), f"({block} is there)"); pump(0.1); n = len(b.received)
    for _ in range(times): place_block(a, at, 1, 0); pump(0.3)
    a.send(uvarint(0x2f) + bytes([0, 0, 0])); pump(0.2)
    return [s for s in sounds(b, n) if len(s) == 3 and s[0] not in ("land", "place", "hit")]
s = used("ender_chest")
check([x[:2] for x in s][:1] == [("enderchest.open", ":")], f"ender chest ({s})")
for block, opens, closes in (("fence_gate", "fence_gate.open", "fence_gate.close"), ("trapdoor", "trapdoor.open", "trapdoor.close"), ("lever", "power.on", "power.off")):
    s = used(block, 2)
    check([x[0] for x in s] == [opens, closes] and all(x[2] not in (-1, 0) for x in s), f"{block}: {opens} and {closes}, with the block ({s})")
s = used("wooden_button")
check(s and s[0][0] == "button.click_on" and s[0][2] not in (-1, 0), f"button ({s})")
print("eating and drinking")
def consume(item):
    hand(a, item); n = len(b.received)
    click_air(a); pump(2.3); release(a); pump(0.1)
    return n
n = consume({"id": "golden_apple", "count": 1})
check(heard(b, n, "burp") == 1, "food: a burp")
n = consume({"id": "potion", "meta": 14})
check(heard(b, n, "bottle.empty") == 1 and not heard(b, n, "burp"), f"a potion: the empty bottle ({[s for s in sounds(b, n) if len(s) == 3]})")

print("what plugins play")
n = len(b.received)
api("world.lightning", world=W, x=X + 6, y=F, z=Z + 6); pump(0.2)
check(heard(b, n, "thunder", "minecraft:lightning_bolt") == 1 and heard(b, n, "explode", "minecraft:lightning_bolt") == 1, "lightning: the thunder and the strike")
n = len(b.received)
api("world.sound", world=W, x=X, y=F, z=Z, event="levelup", data=0x10000000)
api("world.sound", world=W, x=X, y=F, z=Z, event="attack.strong", entity="player")
api("world.sound", world=W, x=X, y=F, z=Z, event="place", block="slime")
api("world.sound", world=W, x=X, y=F, z=Z, effect="anvil_land"); pump(0.1)
s = sounds(b, n)
check(("levelup", ":", 0x10000000) in s and ("attack.strong", "minecraft:player", -1) in s and ("place", ":", block_id("minecraft:slime")) in s and (1022,) in s, f"events of the game, of an entity, of a block, and by number ({s})")
n, m = len(a.received), len(b.received)
api("player.sound", player=b.name, event="note", data=15 << 8 | 12); pump(0.1)
check(("note", ":", 15 << 8 | 12) in sounds(b, m) and not heard(a, n, "note"), "a note for one player only")
check("anvil_land" in api("player.sound", player=b.name, effect="bigorna").get("error", ""), "an unknown effect is an error that names the known ones")

print("a TNT")
fill(*at, *at, "tnt"); hand(a, {"id": "flint_and_steel"}); n = len(b.received)
place_block(a, at, 1, 0); pump(0.3)
check(number(b, n, 1005), "a TNT lit: its fuse")

print("everything heard")
wrong = {s for bot in (a, b) for s in sounds(bot, 0) if len(s) == 3 and (s[0] in NOT_EVENTS or s[0] in OF_SOMEONE and s[1] in ("", ":"))}
check(not wrong, f"no event without the type of who makes it ({wrong or 'none'})")

for bot in (a, b): bot.close()
print("ALL OK" if ok else "FAILURES")
sys.exit(0 if ok else 1)
