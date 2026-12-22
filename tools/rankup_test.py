"""The Rankup example plugin played by two bots (tools/run_rankup.sh)."""
import sys, os, struct, json, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bedrock_client import PROTOCOL, _auth_input, place_block, Client, uvarint, svarint, string, read_uvarint

OLD = PROTOCOL == 2193
RUN = f"target/rankup-run-{os.environ['CERES_PORT']}"
T0 = time.time()
ok = True
def check(cond, what):
    global ok
    print(("  ok   " if cond else "  FAIL ") + f"[{time.time() - T0:5.1f}s] " + what, flush=True)
    ok &= bool(cond)

a, b = Client("BotRk1"), Client("BotRk2")
bots = [a, b]
def pump(s):
    end = time.time() + s
    while time.time() < end:
        for x in bots:
            x.pump(0.01)

def command(x, line, wait=0.3):
    x.send(uvarint(0x4d) + string(line) + string("player") + bytes(16) + string("") + struct.pack("<q", 0) + bytes(1) + string(""))
    pump(wait)

def api(op, **f):
    n = len(a.received)
    command(a, "/api " + json.dumps({"op": op, **f}), 0.04)
    for _ in range(100):
        for p, d in a.received[n:]:
            i = d.find(b"api {")
            if p == 0x09 and i >= 0:
                return json.JSONDecoder().raw_decode(d[i + 4:].decode("utf-8", "replace"))[0]
        pump(0.02)
    return {"error": "no answer"}

def info(x): return api("player.get", player=x.name)
def main(x): return api("inv.get", player=x.name)["main"]
def said(x, n, text): return any(text.encode() in d for p, d in x.received[n:] if p in (0x09, 0x58))
def got(x, n, pid): return [d for p, d in x.received[n:] if p == pid]
def tp(x, X, Y, Z):
    api("player.teleport", player=x.name, x=X, y=Y, z=Z, yaw=0.0, pitch=0.0)
    x.move(X, Y + 1.62, Z); x.pos = [X, Y + 1.62, Z]
    pump(0.15)
def hold(x, slot): api("player.set", player=x.name, fields={"held_slot": slot})
def answer(x, data):
    form = got(x, 0, 0x64)[-1]
    x.send(uvarint(0x65) + uvarint(read_uvarint(form, 0)[0]) + b"\x01" + string(json.dumps(data)) + b"\x00"); pump(0.4)
def mine(x, pos, seconds=1.2):
    x.send(_auth_input(x, [(0, pos, 1)])); pump(seconds)
    x.send(_auth_input(x, [(26, pos, 1)])); pump(0.3)
def money():
    n = len(a.received); command(a, "/moedas", 0.3)
    for p, d in a.received[n:]:
        i = d.find("tem §e".encode())
        if p == 0x09 and i >= 0:
            return int(d[i + len("tem §e".encode()):].split(b" ")[0].replace(b".", b""))
    return -1

MENU, INV, CURSOR = 7, 12, 59  # container ids in item stack requests
req = [-3]
def move(x, count, src, dst):
    """Places `count` items from one slot on another: (container, slot, stack id)."""
    ref = lambda s: bytes([s[0], 0, s[1]]) + struct.pack("<i", s[2])
    req[0] -= 2
    n = len(x.received)
    x.send(uvarint(0x93) + uvarint(1) + svarint(req[0]) + uvarint(1) + uvarint(1) + bytes(1) + bytes([count]) + ref(src) + ref(dst) + uvarint(0) + struct.pack("<i", 0))
    pump(0.35)
    r = got(x, n, 0x94)
    return bool(r) and r[0][1] == 0
def act(x, kind, body):
    req[0] -= 2
    n = len(x.received)
    x.send(uvarint(0x93) + uvarint(1) + svarint(req[0]) + uvarint(1) + uvarint(kind) + bytes(1) + body + uvarint(0) + struct.pack("<i", 0))
    pump(0.35)
    r = got(x, n, 0x94)
    return bool(r) and r[0][1] == 0
def ref(s): return bytes([s[0], 0, s[1]]) + struct.pack("<i", s[2])
def everywhere(item):
    """How many of an item: inventory, vault file, ground."""
    inv = api("inv.get", player=a.name)
    path = f"{RUN}/plugin_data/Rankup/cofres/{a.name}.json"
    slots = inv["main"] + [inv["cursor"]] + (json.load(open(path)) if os.path.exists(path) else [])
    return sum(i["count"] for i in slots if i and i["id"] == "minecraft:" + item)
def close(x):
    w = got(x, 0, 0x2e)[-1]
    x.send(uvarint(0x2f) + w[:2] + bytes(1)); pump(0.4)

for x in bots: x.join()
pump(1.0)
print("mine")
command(a, "/mina 1", 0.8)
i = info(a)
check(i["world"] == "rankup_minas" and i["gamemode"] == 0, f"in the first mine ({i['world']})")
tp(a, 10.5, 81, -1.5)
names = [api("block.get", world="rankup_minas", x=x, y=80, z=z)["block"] for x in range(4, 9) for z in range(0, 5)]
check(set(names) <= {"minecraft:stone", "minecraft:coal_ore"} and len(set(names)) >= 1, f"filled with its blocks ({set(names)})")
check(main(a)[0]["id"] == "minecraft:iron_pickaxe" and main(a)[0]["lock"] == "inventory", "the pickaxe")
hold(a, 0)
api("block.set", world="rankup_minas", x=10, y=80, z=0, block="stone")
mine(a, (10, 80, 0))
check(api("block.get", world="rankup_minas", x=10, y=80, z=0)["block"] == "minecraft:air" and api("inv.count", player=a.name, id="cobblestone")["count"] == 1,
      "what is mined goes straight to the inventory")
mine(a, (10, 80, -2))
check(api("block.get", world="rankup_minas", x=10, y=80, z=-2)["block"] == "minecraft:stone_bricks", "the path does not break")
n = len(a.received); command(a, "/mina 3")
check(info(a)["x"] < 60, "a mine above the rank stays shut")

print("money")
command(a, "/vender")
check(money() == 1 and api("inv.count", player=a.name, id="cobblestone")["count"] == 0, "sold for its price")
r = api("plugin.call", plugin="Rankup", name="moedas", data={"player": a.name, "add": 5000})
check(money() == 5001, f"another plugin pays in ({r})")
command(a, "/picareta"); answer(a, 0)
check(main(a)[0]["enchants"]["efficiency"] == 2 and money() == 5001 - 800, f"a better pickaxe ({main(a)[0]['enchants']})")
answer(a, 2)
api("block.set", world="rankup_minas", x=10, y=80, z=1, block="coal_ore")
before = money(); mine(a, (10, 80, 1))
check(money() == before + 5 and api("inv.count", player=a.name, id="coal")["count"] == 0, "sold at once with the automatic sale")
command(a, "/rankup"); answer(a, True)
check(money() == before + 5 - 2000 and any("subiu para o rank" in d.decode("utf-8", "replace") for p, d in b.received if p == 0x09), "rank up, told to everyone")
command(a, f"/pagar {b.name} 100"); check(money() == before + 5 - 2100, "money sent")

print("vault")
api("inv.set", player=a.name, slots=[{"part": "main", "slot": 5, "item": {"id": "diamond", "count": 10, "name": "Raro"}}, {"part": "main", "slot": 6, "item": {"id": "dirt", "count": 3}}])
command(a, "/cofre", 0.6)
check(got(a, 0, 0x2e), "it opens")
check(move(a, 4, (INV, 5, 0), (MENU, 13, 0)), "part of a stack goes in")
check(move(a, 3, (INV, 6, 0), (MENU, 14, 0)), "and another item")
check(not move(a, 1, (INV, 0, 0), (MENU, 15, 0)), "the locked pickaxe does not")
check(not move(a, 1, (INV, 5, 0), (MENU, 27, 0)) and not move(a, 60, (MENU, 13, 0), (INV, 20, 0)), "nor a slot that is not there or more than there is")
check(main(a)[5]["count"] == 6 and main(a)[6] is None, f"the inventory gave them ({main(a)[5]})")
close(a)
command(a, "/cofre", 0.6)
check(move(a, 4, (MENU, 13, 0), (INV, 20, 0)), "open again: the items are there")
i = main(a)[20]
check(i and i["count"] == 4 and i["name"] == "Raro", f"as they were ({i})")
check(not move(a, 1, (MENU, 13, 0), (INV, 21, 0)), "and only once")
close(a)
command(a, "/vender bau", 0.6)
before = 0
check(move(a, 4, (INV, 20, 0), (MENU, 0, 0)), "a box to sell what is put in it")
api("inv.set", player=a.name, slots=[{"part": "main", "slot": 7, "item": {"id": "dirt", "count": 2}}])
move(a, 2, (INV, 7, 0), (MENU, 1, 0)); close(a)
m = money()
check(m > 0 and api("inv.count", player=a.name, id="dirt")["count"] == 2, f"sold on closing, and what has no price comes back ({m})")

print("nothing is made twice")
api("inv.set", player=a.name, slots=[{"part": "main", "slot": 8, "item": {"id": "emerald", "count": 20}}, {"part": "main", "slot": 9, "item": {"id": "gold_ingot", "count": 5}}])
command(a, "/cofre", 0.6)
SWAP, DROP = 2, 3
check(move(a, 20, (INV, 8, 0), (MENU, 2, 0)) and act(a, SWAP, ref((INV, 9, 0)) + ref((MENU, 2, 0))), "swapping with the vault")
check(everywhere("emerald") == 20 and everywhere("gold_ingot") == 5 and main(a)[9]["id"] == "minecraft:emerald", "each where it should be")
move(a, 20, (INV, 9, 0), (MENU, 3, 0))
check(act(a, DROP, bytes([5]) + ref((MENU, 3, 0)) + bytes(1)), "thrown on the ground out of the vault")
check(everywhere("emerald") == 15, f"and gone from it ({everywhere('emerald')})")
command(a, "/lobby", 0.5)
check(not move(a, 1, (MENU, 3, 0), (INV, 9, 0)) and everywhere("emerald") == 15, "changing world closes it: nothing more comes out")
command(a, "/cofre", 0.4); move(a, 5, (MENU, 3, 0), (INV, 9, 0))
command(a, "/cofre", 0.4)
check(everywhere("emerald") == 15 and main(a)[9]["count"] == 5, "opening it over itself")
close(a)

print("plots")
n = len(a.received); command(a, "/terreno", 1.6)
i = info(a)
check(i["world"] == "rankup_terrenos", f"on a plot ({i['world']}, {i['x']}, {i['y']}, {i['z']})")
check(len(got(a, n, 0x15)) >= 100 and api("block.get", world="rankup_terrenos", x=-1, y=3, z=5)["block"] != "minecraft:gold_block", "a golden border only this player sees")
tp(a, 2.5, 4, 2.5); mine(a, (3, 3, 3), 3)
check(api("block.get", world="rankup_terrenos", x=3, y=3, z=3)["block"] == "minecraft:air", "the owner digs")
command(b, f"/terreno visitar {a.name}", 0.8)
tp(b, 4.5, 4, 4.5)
mine(b, (5, 3, 5), 3)
check(api("block.get", world="rankup_terrenos", x=5, y=3, z=5)["block"] != "minecraft:air", "a visitor does not")
api("block.set", world="rankup_terrenos", x=7, y=4, z=5, block="minecraft:chest")
api("inv.set", player=b.name, slots=[{"part": "main", "slot": 0, "item": {"id": "minecraft:water_bucket", "count": 1}}])
hold(b, 0); n = len(b.received)
place_block(b, (7, 4, 5), 1, 0); pump(0.4)
place_block(b, (4, 3, 5), 1, 0); pump(0.4)
check(not got(b, n, 0x2e) and api("block.get", world="rankup_terrenos", x=4, y=4, z=5)["block"] == "minecraft:air", "nor opens its chests or pours water on it")
command(a, f"/terreno amigo {b.name}")
n = len(b.received)
place_block(b, (4, 3, 5), 1, 0); pump(0.4)
wet = api("block.get", world="rankup_terrenos", x=4, y=4, z=5)["block"]
place_block(b, (7, 4, 5), 1, 0); pump(0.4)
check(wet == "minecraft:water" and got(b, n, 0x2e), f"a friend does both ({wet})")
pump(3)
road = api("block.get", world="rankup_terrenos", x=-1, y=4, z=5)["block"]
check(api("block.get", world="rankup_terrenos", x=0, y=4, z=5)["block"] == "minecraft:flowing_water" and road == "minecraft:air", f"the water stops at the edge of the plot ({road})")
tp(b, 4.5, 4, 4.5); mine(b, (5, 3, 5), 3)
check(api("block.get", world="rankup_terrenos", x=5, y=3, z=5)["block"] in ("minecraft:air", "minecraft:flowing_water"), "a friend does")
command(b, "/terreno", 0.6)
check(info(b)["x"] > 36, f"the next plot is another one ({info(b)['x']})")
n = len(a.received); command(a, "/ricos")
check(b"BotRk2" in b"".join(got(a, n, 0x64)), "the richest")
command(a, "/lobby", 0.5); i = info(a)
check(i["world"] == "world" and i["gamemode"] == 2, "back to the lobby")
print("PASS" if ok else "FAILED")
sys.exit(0 if ok else 1)
