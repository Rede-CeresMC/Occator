"""What a cheating client may try in a BedWars match (tools/run_bedwars.sh cheats)."""
import os, sys
HERE_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "bedwars_test.py")
SOURCE = open(HERE_FILE).read().split("n = len(a.received)\nvisit(a, shop)")[0]
sys.argv = sys.argv[:1]
__file__ = HERE_FILE
exec(compile(SOURCE, HERE_FILE, "exec"))  # two players in a match that started, with the shopkeepers found

slot = lambda k, i: bytes([k, 0, i]) + struct.pack("<i", 0)
def request(actions):
    counter[0] -= 2
    return uvarint(0x93) + uvarint(1) + svarint(counter[0]) + uvarint(len(actions)) + b"".join(actions) + uvarint(0) + struct.pack("<i", 0)
def take(src, dst, n=1): return uvarint(0) + bytes(1) + bytes([n]) + src + dst
def put(src, dst, n=1): return uvarint(1) + bytes(1) + bytes([n]) + src + dst
def swap(src, dst): return uvarint(2) + bytes(1) + src + dst
def drop(src, n=1): return uvarint(3) + bytes(1) + bytes([n]) + src + bytes(1)
def close(c):
    ids = got(c, 0, 0x2e)
    if ids: c.send(uvarint(0x2f) + ids[-1][:1] + bytes([0, 0]))
    pump(0.2)
def clear(c):
    for i in ("iron_ingot", "gold_ingot", "diamond", "emerald", wool, "fire_charge"):
        n = count(c, i)
        if n > 0: api("inv.remove", player=c.name, id=i, count=n)
def dropped(text): return [e for e in api("world.entities", world=W).get("entities", []) if text in json.dumps(e)]
wool = f"{ta['color']}_wool"

print("shop")
clear(a); visit(a, shop); click_menu(a, 2); clear(a); give(a, "iron_ingot", 4)
counter[0] -= 2
a.send(*[request([take(slot(7, 19), slot(59, 0))]) for _ in range(12)]); pump(0.8)
check(count(a, wool) == 16 and count(a, "iron_ingot") == 0, f"twelve clicks at once with money for one sell one ({count(a, wool)}, {count(a, 'iron_ingot')} left)")
clear(a)
for what, act in (("to the hotbar", take(slot(7, 19), slot(28, 5), 16)), ("into the inventory", put(slot(7, 19), slot(29, 12), 16)), ("by a swap", swap(slot(7, 19), slot(28, 5))), ("by the cursor", take(slot(7, 19), slot(59, 0), 64)), ("to the ground", drop(slot(7, 19), 16))):
    a.send(request([act])); pump(0.3)
    check(count(a, wool) == 0, f"nothing for free {what}")
a.send(request([take(slot(7, 19), slot(59, 0), 16), put(slot(59, 0), slot(28, 5), 16)])); pump(0.3)
check(count(a, wool) == 0 and not dropped(wool), "nor in two steps of one request")
give(a, "gold_ingot", 6); at = next(i for i, x in enumerate(inv(a)["main"]) if x and x["id"] == "minecraft:gold_ingot")
a.send(request([put(slot(28, at) if at < 9 else slot(29, at), slot(7, 40), 6)])); pump(0.3)
check(count(a, "gold_ingot") == 6, f"what is put in the shop stays with its owner ({count(a, 'gold_ingot')})")
clear(a); give(a, "iron_ingot", 40); tp(a, 30, 90, 0); n = count(a, "iron_ingot")
a.send(request([take(slot(7, 19), slot(59, 0))])); pump(0.4)
check(count(a, wool) == 0 and count(a, "iron_ingot") >= n, f"the shop does not sell from thirty blocks away ({count(a, wool)})")
close(a); tp(a, 0.5, 64, 0.5); clear(a)
a.send(request([take(slot(7, 19), slot(59, 0))])); pump(0.3)
check(count(a, wool) == 0, "nor after it was closed")

print("reach")
api("inv.set", player=a.name, slots=[{"part": "main", "slot": 3, "item": {"id": wool, "count": 16}}]); hold(a, 3); tp(a, 0.5, 64, 0.5)
place(a, (30, 63, 10), 1, wool); check(block([30, 64, 10]) == "minecraft:air", "no block thirty blocks away")
mine(a, tuple(int(v) for v in tb["bed"]), 1.5); check("bed" in block([int(v) for v in tb["bed"]]), "no bed broken across the map")
tp(a, ta["bed"][0] + 0.5, 64, ta["bed"][2] + 2.5); mine(a, tuple(int(v) for v in ta["bed"]), 1.5); check("bed" in block([int(v) for v in ta["bed"]]), "nor one's own bed")
hp = info(b)["health"]; touch(a, info(b)["entity"]); check(info(b)["health"] >= hp, "no hit across the map")
n = len(a.received); clear(a); hold(a, 6); click_air(a); check(not any(b"fireball" in d for d in got(a, n, 0x0d)), "no fireball from an empty hand")

print("the same chest")
clear(a); clear(b); api("block.set", world=W, x=2, y=64, z=-6, block="chest"); tp(a, 2.5, 64, -4.5); tp(b, 3.5, 64, -4.5)
def open_chest(c):
    item = struct.pack("<hH", 0, 0) + uvarint(0) + bytes(1) + uvarint(0) + uvarint(0)
    data = svarint(0) + b"\x01" + b"".join(svarint(v) for v in real(c, (2, 64, -6))) + bytes([3]) + svarint(6) + b"\x00" + item
    c.send(uvarint(0x1e) + svarint(0) + b"\x00" + uvarint(2) + uvarint(0) + data + struct.pack("<fff", *real(c, c.pos)) + struct.pack("<fff", 0.5, 0.5, 1.0) + uvarint(0) + b"\x01\x00"); pump(0.4)
put_in_hand(a, "emerald", n=5); punch = lambda c, p: (c.send(_auth_input(c, [(0, p, 1)])), pump(0.15), c.send(_auth_input(c, [(1, p, 1)])), pump(0.3))
punch(a, (2, 64, -6)); left = count(a, "emerald")
for c in (a, b): hold(c, 6); open_chest(c)
where = 0
for c in (a, b): c.send(*[request([take(slot(7, i), slot(28, 5), 5)]) for i in range(3)])
pump(0.8); total = count(a, "emerald") + count(b, "emerald")
check(left == 0 and total <= 5, f"two hands in one chest do not make two ({left} kept, {total} taken)"); close(a); close(b)
tag = f"{total} of 5"

print("leaving")
clear(a); clear(b); give(a, "emerald", 7); tp(a, 0.5, 64, 0.5)
a.send(request([drop(slot(28, next(i for i, x in enumerate(inv(a)["main"]) if x and x["id"] == "minecraft:emerald")), 7)])); command(a, "/bw sair", 0.6)
i = inv(a); check(info(a)["world"] == "world" and not any(x and "emerald" in x["id"] for x in i["main"]), "nothing of the match goes to the lobby")
n = len(b.received); command(a, f"/bw jogar solo {MAP}", 0.6)
check(info(a)["world"] == "world" or count(a, "emerald") == 0, "and coming back brings nothing twice")
print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
